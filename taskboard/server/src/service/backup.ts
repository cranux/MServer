import { randomBytes } from 'node:crypto';
import { createBackupRemote } from '../integrations/backup.js';
import { backupFilename, backupsToRemove, canonicalProjectIds, isScheduleDue, nextScheduledAt, publicBackupConfig, recordRemoteList, scheduleKey, type BackupConfig, type BackupConfigInput, type BackupRemote, type DropboxCredentials, type BackupRun, type BackupSettingsRepository, type BackupStatus } from '../logic/backup.js';
import type { BackupKdfParams } from '../logic/backup-crypto.js';
import { createBackupArchive, type BackupArchive } from '../storage/backup-archive.js';
import { encryptBackupFile } from '../storage/backup-crypto.js';
import type { BlobStore } from '../storage/blobs.js';
import type { Db } from '../store/db.js';
import { ProjectStore } from '../store/projects.js';
import { AppError } from './errors.js';

/** One backup at a time; remote failures never expose provider messages or credentials. */
export class BackupService {
  private running = false;

  constructor(
    private db: Db,
    private blobs: BlobStore | undefined,
    private settings: BackupSettingsRepository,
    private remoteFactory: (config: BackupConfig) => BackupRemote = createBackupRemote,
    /** 备份密码来自 config.json 的 backupPassword；kdf 只在测试里调低。 */
    private encryption: { password?: string; kdf?: BackupKdfParams } = {},
  ) {}

  status(): BackupStatus {
    const loaded = this.settings.load();
    const config = loaded ? { ...loaded, projectIds: canonicalProjectIds(loaded.projectIds) } : null;
    return {
      config: config ? publicBackupConfig(config) : null,
      running: this.running,
      lastRun: this.settings.loadState().lastRun ?? null,
      nextRun: config ? nextScheduledAt(config, new Date())?.toISOString() ?? null : null,
      timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    };
  }

  /** 保存前的同一套校验，也供 Dropbox 授权在跳转前检查设置。返回规范化的项目组合。 */
  validateConfiguration(input: BackupConfigInput): string[] {
    this.assertIdle();
    // 关闭每日备份时可以不选项目，只保存云盘连接（新电脑先连云盘再恢复）。
    if (!input || !Array.isArray(input.projectIds) || (input.enabled && input.projectIds.length === 0)) throw AppError.validation('请选择备份项目');
    const projectIds = canonicalProjectIds(input.projectIds);
    const previous = this.settings.load();
    const previousIds = previous ? canonicalProjectIds(previous.projectIds) : [];
    const sameExisting = projectIds.length === previousIds.length && projectIds.every((id, i) => id === previousIds[i]);
    const stoppingExisting = !input.enabled && sameExisting;
    if (!stoppingExisting && projectIds.some(id => !new ProjectStore(this.db).getById(id))) throw AppError.notFound('project');
    return projectIds;
  }

  /** credentials 只来自 Dropbox 授权回调；浏览器保存设置时省略，沿用已保存的长期凭据。 */
  configure(input: BackupConfigInput, credentials?: DropboxCredentials): BackupStatus {
    const projectIds = this.validateConfiguration(input);
    this.settings.save({ ...input, projectIds }, credentials);
    return this.status();
  }

  private assertIdle(): void {
    if (this.running) throw new AppError('BACKUP_BUSY', '备份正在进行，请稍后再试', 409);
  }

  async run(): Promise<BackupRun> {
    this.assertIdle();
    const loaded = this.settings.load();
    const config = loaded ? { ...loaded, projectIds: canonicalProjectIds(loaded.projectIds) } : null;
    if (!config) throw AppError.validation('请先配置云盘备份');
    if (!config.projectIds.length) throw AppError.validation('请选择备份项目');
    const password = this.encryption.password;
    if (!password) throw AppError.validation('未配置备份密码：检查 data/config.json 的 backupPassword');
    this.running = true;
    const started = new Date();
    const filename = backupFilename(config, started, randomBytes(4).toString('hex'));
    let archive: BackupArchive | undefined;
    // Only controlled, stage-specific messages are returned or persisted. A provider
    // exception can contain authentication headers, signed URLs or filesystem paths.
    let message = '创建项目备份失败，请检查附件文件和本机存储';
    try {
      archive = await createBackupArchive(this.db, this.blobs, config.projectIds, { createdAt: started });
      message = '加密备份失败，请检查本机临时目录';
      // 密文与 ZIP 同在快照临时目录，cleanup 一并删除。云盘只收到密文。
      const encrypted = `${archive.path}.tbbak`;
      await encryptBackupFile(archive.path, encrypted, password, this.encryption.kdf);
      message = '上传云盘备份失败，请检查连接和认证配置';
      const remote = this.remoteFactory(config);
      await remote.upload(filename, encrypted);
      message = '备份已上传，但无法确认云盘文件，请检查云盘后重试';
      const listedAt = new Date();
      const names = await remote.list();
      if (!names.includes(filename)) throw new Error('Uploaded backup is not listed');
      message = '备份已上传，但清理旧备份失败，请检查云盘权限';
      const removed = backupsToRemove(names, config);
      for (const name of removed) await remote.remove(name);
      message = '备份已上传，但清理本机临时文件失败';
      archive.cleanup(); archive = undefined;
      message = '备份已上传，但保存运行状态失败';
      const result: BackupRun = { startedAt: started.toISOString(), finishedAt: new Date().toISOString(), projectIds: config.projectIds, filename, status: 'success' };
      // 顺手记住这次列到的目录（去掉刚删的），恢复页不用再读一次云盘
      const remaining = names.filter(name => !removed.includes(name));
      this.settings.saveState(recordRemoteList({ ...this.settings.loadState(), lastRun: result }, config, remaining, listedAt));
      return result;
    } catch {
      // Do not let a secondary cleanup/state-write error reveal raw filesystem paths.
      try { archive?.cleanup(); } catch {}
      const result: BackupRun = { startedAt: started.toISOString(), finishedAt: new Date().toISOString(), projectIds: config.projectIds, filename, status: 'error', message };
      try { this.settings.saveState({ ...this.settings.loadState(), lastRun: result }); } catch {}
      throw new AppError('BACKUP_FAILED', message, 502);
    } finally {
      this.running = false;
    }
  }

  async tick(now: Date = new Date()): Promise<void> {
    // A manual run must not consume a due schedule. The next tick may still claim it.
    if (this.running) return;
    const loaded = this.settings.load();
    const config = loaded ? { ...loaded, projectIds: canonicalProjectIds(loaded.projectIds) } : null;
    if (!config) return;
    const state = this.settings.loadState();
    if (!isScheduleDue(config, state, now)) return;
    // Claim before the first asynchronous step so concurrent ticks and restarts
    // cannot retry a failed automatic backup endlessly on the same day.
    this.settings.saveState({ ...state, lastScheduledKey: scheduleKey(config, now) });
    try { await this.run(); } catch { /* run persists a safe failure for the UI */ }
  }
}
