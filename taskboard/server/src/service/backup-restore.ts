import { randomBytes } from 'node:crypto';
import { createWriteStream, mkdirSync, mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { open } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Readable, Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import type { ReadableStream as WebReadableStream } from 'node:stream/web';
import { createBackupRemote, DownloadTooLargeError } from '../integrations/backup.js';
import { recordRemoteList, rememberedRemoteBackups, remoteBackups, type BackupConfig, type BackupRemote, type BackupSettingsRepository, type RemoteBackupList } from '../logic/backup.js';
import { backupFormat } from '../logic/backup-crypto.js';
import { MAX_RESTORE_BYTES, parseRestoreManifest, planRestore, type RestoreConflicts, type RestoreManifest, type RestorePlanItem } from '../logic/backup-restore.js';
import { ownerKey } from '../logic/files.js';
import { BackupDecryptError, decryptBackupFile } from '../storage/backup-crypto.js';
import { openBackupZip } from '../storage/backup-reader.js';
import type { BlobStore } from '../storage/blobs.js';
import type { Db } from '../store/db.js';
import type { StoredFile } from '../store/files.js';
import { RestoreStore } from '../store/restore.js';
import { AppError } from './errors.js';
import type { EventBus } from './events.js';
import type { FileService } from './files.js';

const SESSION_TTL = 30 * 60_000;
const MAX_SESSIONS = 3;

export interface RestorePreview { session: string; createdAt: string; encrypted: boolean; expiresAt: string; projects: RestorePlanItem[] }
export interface RestoreResult { projects: Array<{ id: string; name: string; action: RestorePlanItem['action'] }> }
export interface RestoreDeps {
  db: Db;
  blobs?: BlobStore;
  settings: BackupSettingsRepository;
  files: FileService;
  events: EventBus;
  remoteFactory?: (config: BackupConfig) => BackupRemote;
  /** config.json 的 backupPassword */
  password?: string;
  now?: () => number;
  /** 上传或下载的备份文件大小上限，默认 4 GiB */
  maxBackupBytes?: number;
  /** 专用临时目录（data/tmp/restore）：解密出的内容只放这里，启动时清掉上次遗留的 */
  tempDirectory?: string;
}
interface Session { id: string; dir: string; zipPath: string; manifest: RestoreManifest; encrypted: boolean; expiresAt: number }

/** 文件层报的「备份内容…」「不是有效的…」是给用户看的固定文案，其余一律换成通用说明。 */
function userFacing(error: unknown, fallback: string): AppError {
  if (error instanceof AppError) return error;
  if (error instanceof BackupDecryptError) return AppError.validation('无法解密：密码不对或文件已损坏。请确认 data/config.json 的 backupPassword 是生成这份备份时的密码，修改后重启 TaskBoard');
  if (error instanceof Error && /^(备份内容|不是有效的 TaskBoard 备份文件)/.test(error.message)) return AppError.validation(error.message);
  return AppError.validation(fallback);
}

/**
 * 恢复：下载或接收备份 → 解密 → 校验 manifest → 预览计划；确认后按计划整体替换所选项目。
 * 预览会话放在临时目录，30 分钟过期；同一时间只执行一个恢复。
 */
export class BackupRestoreService {
  private sessions = new Map<string, Session>();
  private applying: string | null = null;
  private preparing = false;
  private store: RestoreStore;
  private now: () => number;

  constructor(private deps: RestoreDeps) {
    this.store = new RestoreStore(deps.db);
    this.now = deps.now ?? Date.now;
    // 会话只在内存里：上次进程留下的解密文件已无人引用，启动时清掉。
    if (deps.tempDirectory) {
      mkdirSync(deps.tempDirectory, { recursive: true });
      for (const name of readdirSync(deps.tempDirectory)) {
        if (name.startsWith('taskboard-restore-')) rmSync(join(deps.tempDirectory, name), { recursive: true, force: true });
      }
    }
  }

  private get limit(): number { return this.deps.maxBackupBytes ?? MAX_RESTORE_BYTES; }
  private tooLarge(): AppError { return new AppError('PAYLOAD_TOO_LARGE', `备份文件超过 ${Math.floor(this.limit / 1024 / 1024)} MB 上限`, 413); }

  /** 同一时间只准备一份：解密的密钥派生很耗内存，不能被并发请求叠加。 */
  private async exclusive<T>(fn: () => Promise<T>): Promise<T> {
    if (this.preparing) throw new AppError('BACKUP_BUSY', '正在读取另一份备份，请稍候', 409);
    this.preparing = true;
    try { return await fn(); } finally { this.preparing = false; }
  }

  private config(): BackupConfig {
    const config = this.deps.settings.load();
    if (!config) throw AppError.validation('请先在「备份」里配置云盘');
    return config;
  }

  private remote(): { config: BackupConfig; remote: BackupRemote } {
    const config = this.config();
    return { config, remote: (this.deps.remoteFactory ?? createBackupRemote)(config) };
  }

  /** 上次读到的列表（手动刷新或备份时列过目录），不访问云盘。 */
  listRemote(): RemoteBackupList {
    return rememberedRemoteBackups(this.deps.settings.loadState(), this.config());
  }

  /** 只在用户点刷新时调用：重新列云盘目录并记住结果；失败时保留上次的列表。 */
  async refreshRemote(): Promise<RemoteBackupList> {
    const { config, remote } = this.remote();
    const listedAt = new Date(this.now());
    let names: string[];
    try { names = await remote.list(); }
    catch { throw new AppError('BACKUP_FAILED', '读取云盘备份列表失败，请检查连接和认证配置', 502); }
    const state = recordRemoteList(this.deps.settings.loadState(), config, names, listedAt);
    this.deps.settings.saveState(state);
    return rememberedRemoteBackups(state, config);
  }

  prepareRemote(name: string): Promise<RestorePreview> {
    return this.exclusive(async () => {
      const { config, remote } = this.remote();
      if (remoteBackups([name], config.instanceId).length !== 1) throw AppError.validation('不是 TaskBoard 加密备份文件');
      const dir = this.newDirectory();
      try {
        try { await remote.download(name, join(dir, 'source'), this.limit); }
        catch (error) {
          if (error instanceof DownloadTooLargeError) throw this.tooLarge();
          throw new AppError('BACKUP_FAILED', '下载云盘备份失败，请检查连接和认证配置', 502);
        }
        return await this.prepare(dir, true);
      } catch (error) { rmSync(dir, { recursive: true, force: true }); throw error; }
    });
  }

  prepareUpload(body: ReadableStream<Uint8Array> | null): Promise<RestorePreview> {
    return this.exclusive(async () => {
      if (!body) throw AppError.validation('请选择备份文件');
      const limit = this.limit;
      const tooLarge = () => this.tooLarge();
      const dir = this.newDirectory();
      try {
        let seen = 0;
        const counter = new Transform({ transform(chunk: Buffer, _encoding, done) { seen += chunk.length; done(seen > limit ? tooLarge() : null, chunk); } });
        try { await pipeline(Readable.fromWeb(body as WebReadableStream<Uint8Array>), counter, createWriteStream(join(dir, 'source'), { flags: 'wx', mode: 0o600 })); }
        catch (error) { throw error instanceof AppError ? error : AppError.validation('上传备份文件失败'); }
        return await this.prepare(dir, false);
      } catch (error) { rmSync(dir, { recursive: true, force: true }); throw error; }
    });
  }

  async apply(sessionId: string, projectIds: readonly string[]): Promise<RestoreResult> {
    this.prune();
    const session = this.sessions.get(sessionId);
    if (!session) throw new AppError('NOT_FOUND', '预览已过期，请重新选择备份', 404);
    if (this.applying) throw new AppError('BACKUP_BUSY', '正在恢复，请稍候', 409);
    this.applying = sessionId;
    // 每次尝试用新的解压目录：上次失败留下的文件不会挡住重试。
    let extractDir: string | undefined;
    try {
      const { manifest } = session;
      const selected = [...new Set(projectIds)];
      if (!selected.length || selected.some(id => !manifest.projects.some(p => p.id === id))) throw AppError.validation('请选择备份中的项目');
      const plan = this.plan(manifest, selected).filter(item => selected.includes(item.id));
      const blocked = plan.find(item => item.blocked);
      if (blocked) throw AppError.validation(`「${blocked.name}」${blocked.blocked}`);

      const items = plan.map(item => {
        const project = manifest.projects.find(p => p.id === item.id)!;
        const tasks = manifest.tasks.filter(t => t.project_id === item.id);
        const owners = new Set(tasks.map(ownerKey));
        const files = manifest.files.filter(f => owners.has(f.owner));
        return { item, project: { ...project, name: item.finalName }, tasks, files };
      });
      const restoredFiles = items.flatMap(i => i.files);
      const blobs = this.deps.blobs;
      if (restoredFiles.length && !blobs) throw AppError.validation('未配置本机文件存储，无法恢复附件');

      const dir = extractDir = mkdtempSync(join(session.dir, 'files-'));
      const target = (f: { id: string }) => join(dir, f.id);
      const reader = await openBackupZip(session.zipPath).catch(error => { throw userFacing(error, '备份内容无法读取'); });
      try { await reader.extract(restoredFiles.map(f => ({ path: f.path, target: target(f) }))); }
      catch (error) { throw userFacing(error, '备份内容无法读取'); }
      finally { reader.close(); }

      // 附件先落盘：文件 ID 对应的内容不可变，已存在的直接沿用；新写入的记下来，失败时收回。
      const created: StoredFile[] = [];
      let removed: StoredFile[];
      try {
        for (const f of restoredFiles) {
          if (blobs!.exists(f.id, f.suffix)) continue;
          blobs!.adopt(f.id, f.suffix, target(f));
          created.push(f);
        }
        removed = this.store.replace(items.map(({ project, tasks, files }) => ({ project, tasks, files: files.map(({ path: _path, ...row }) => row) })));
      } catch {
        for (const f of created) blobs!.delete(f.id, f.suffix);
        throw new AppError('RESTORE_FAILED', '恢复失败，原有数据保持不变', 409);
      }
      const restoredIds = new Set(restoredFiles.map(f => f.id));
      this.deps.files.purge(removed.filter(f => !restoredIds.has(f.id)));
      for (const { item } of items) this.deps.events.emit(item.id);
      this.discard(sessionId);
      return { projects: items.map(({ item }) => ({ id: item.id, name: item.finalName, action: item.action })) };
    } finally {
      if (extractDir) rmSync(extractDir, { recursive: true, force: true });
      this.applying = null;
    }
  }

  discard(sessionId: string): void {
    const session = this.sessions.get(sessionId);
    if (!session) return;
    this.sessions.delete(sessionId);
    rmSync(session.dir, { recursive: true, force: true });
  }

  private newDirectory(): string {
    this.prune();
    return mkdtempSync(join(this.deps.tempDirectory ?? tmpdir(), 'taskboard-restore-'));
  }

  private prune(): void {
    const now = this.now();
    for (const [id, session] of this.sessions) if (session.expiresAt <= now) this.discard(id);
  }

  /**
   * 识别格式 → 解密（如需）→ 读 manifest → 生成计划，登记会话。
   * 云盘来的必须是密文：按内容判断而不是文件名，防止有人把明文 ZIP 换成 .tbbak 的名字绕过认证。
   */
  private async prepare(dir: string, requireEncrypted: boolean): Promise<RestorePreview> {
    const source = join(dir, 'source');
    const head = Buffer.alloc(8);
    const file = await open(source, 'r');
    try { await file.read(head, 0, head.length, 0); } finally { await file.close(); }
    const format = backupFormat(head);
    if (!format) throw AppError.validation('不是有效的 TaskBoard 备份文件');
    if (requireEncrypted && format !== 'encrypted') throw AppError.validation('云盘里的备份必须是加密文件；明文 ZIP 请下载到本机后用「上传备份文件」恢复');
    let zipPath = source;
    if (format === 'encrypted') {
      if (!this.deps.password) throw AppError.validation('未配置备份密码：检查 data/config.json 的 backupPassword');
      zipPath = join(dir, 'backup.zip');
      try { await decryptBackupFile(source, zipPath, this.deps.password); }
      catch (error) { throw userFacing(error, '无法解密备份文件'); }
      rmSync(source, { force: true });
    }
    let manifest: RestoreManifest;
    try {
      const reader = await openBackupZip(zipPath);
      try { manifest = parseRestoreManifest(reader.manifest); } finally { reader.close(); }
    } catch (error) { throw userFacing(error, '备份内容无法读取'); }

    // 腾位置时跳过正在恢复的那份。
    for (const id of [...this.sessions.keys()]) {
      if (this.sessions.size < MAX_SESSIONS) break;
      if (id !== this.applying) this.discard(id);
    }
    const session: Session = { id: randomBytes(16).toString('base64url'), dir, zipPath, manifest, encrypted: format === 'encrypted', expiresAt: this.now() + SESSION_TTL };
    this.sessions.set(session.id, session);
    return {
      session: session.id, createdAt: manifest.createdAt, encrypted: session.encrypted,
      expiresAt: new Date(session.expiresAt).toISOString(), projects: this.plan(manifest),
    };
  }

  private plan(manifest: RestoreManifest, selected?: readonly string[]): RestorePlanItem[] {
    const conflicts = new Map<string, RestoreConflicts>();
    for (const project of manifest.projects) {
      const tasks = manifest.tasks.filter(t => t.project_id === project.id);
      const owners = new Set(tasks.map(ownerKey));
      conflicts.set(project.id, this.store.conflicts(project.id, tasks, manifest.files.filter(f => owners.has(f.owner))));
    }
    return planRestore(manifest, this.store.existingProjects(), conflicts, selected);
  }
}
