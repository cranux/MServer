import { z } from 'zod';
import { createHash } from 'node:crypto';

export type BackupProvider = 'jianguoyun' | 'webdav' | 'dropbox';
export interface BackupConfig {
  provider: BackupProvider;
  url: string;
  username: string;
  password: string;
  /** Dropbox 长期凭据，只由授权回调写入；短期 Access token 只在内存里换取。 */
  refreshToken: string;
  appKey: string;
  /** 旧版手动授权遗留，仅在重新连接前继续用于续期；新连接不再写入。 */
  appSecret: string;
  directory: string;
  projectIds: string[];
  enabled: boolean;
  time: string;
  instanceId: string;
}
/** 浏览器提交的设置：WebDAV 密码可填，Dropbox 凭据只能经授权回调取得。 */
export type BackupConfigInput = Omit<BackupConfig, 'instanceId' | 'password' | 'refreshToken' | 'appSecret'> & { password?: string };
export interface DropboxCredentials { refreshToken: string }
export type BackupPublicConfig = Omit<BackupConfig, 'password' | 'refreshToken' | 'appSecret'> & {
  hasPassword: boolean; hasRefreshToken: boolean;
};
export interface BackupRun {
  startedAt: string;
  finishedAt: string;
  projectIds: string[];
  filename?: string;
  status: 'success' | 'error';
  message?: string;
}
/** 上次读到的云盘备份列表：属于哪个云盘目录（摘要）、可恢复的备份文件名、开始读取的时间。 */
export interface RemoteListSnapshot { location: string; names: string[]; listedAt: string }
export interface BackupState { lastScheduledKey?: string; lastRun?: BackupRun; remoteList?: RemoteListSnapshot }
export interface BackupStatus {
  config: BackupPublicConfig | null;
  running: boolean;
  lastRun: BackupRun | null;
  nextRun: string | null;
  timeZone: string;
}
export interface BackupSettingsRepository {
  load(): BackupConfig | null;
  /** 省略 credentials 表示沿用同一 Dropbox 应用已保存的长期凭据。 */
  save(input: BackupConfigInput, credentials?: DropboxCredentials): BackupConfig;
  loadState(): BackupState;
  saveState(state: BackupState): void;
}
export interface BackupRemote {
  upload(name: string, filePath: string): Promise<void>;
  list(): Promise<string[]>;
  /** 下载到新建的本地文件；只接受本地严格命名的文件名。超过 maxBytes 时中止并删除半成品。 */
  download(name: string, filePath: string, maxBytes?: number): Promise<void>;
  remove(name: string): Promise<void>;
}

export const JIANGUOYUN_URL = 'https://dav.jianguoyun.com/dav/';
const secret = z.string().max(4096).optional();
const backupFields = z.object({
  provider: z.enum(['jianguoyun', 'webdav', 'dropbox']),
  url: z.string().trim().max(2048).default(''),
  username: z.string().trim().max(500).default(''),
  password: secret,
  appKey: z.string().trim().max(500).default(''),
  directory: z.string().trim().min(1).max(500).refine(s => !/[\\\x00-\x1f\x7f]/.test(s) && s.split('/').every(p => p !== '..' && p !== '.'), '远端目录不能包含 ..、. 或控制字符'),
  projectIds: z.array(z.string().regex(/^[A-Za-z0-9_-]{1,100}$/)).optional(),
  projectId: z.string().regex(/^[A-Za-z0-9_-]{1,100}$/).optional(),
  enabled: z.boolean(),
  time: z.string().regex(/^(?:[01]\d|2[0-3]):[0-5]\d$/, '时间格式为 HH:mm'),
});
type BackupFields = z.infer<typeof backupFields>;

function refineBackup(value: BackupFields, ctx: z.RefinementCtx): void {
  // 未开启每日备份时允许不选项目：新电脑可以先保存云盘连接再恢复。
  if (value.enabled && (value.projectIds?.length === 0 || (!value.projectIds && !value.projectId))) ctx.addIssue({ code: 'custom', path: ['projectIds'], message: '请选择备份项目' });
  if (value.provider === 'dropbox') {
    if (!/^[!-~]{1,200}$/.test(value.appKey)) ctx.addIssue({ code: 'custom', path: ['appKey'], message: '请填写 Dropbox App key' });
    return;
  }
  try {
    const url = new URL(value.url);
    if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash) throw new Error();
  } catch { ctx.addIssue({ code: 'custom', path: ['url'], message: 'WebDAV 地址必须是 HTTPS，不能内嵌账号、密码或查询参数' }); }
}
function canonicalSelection<T extends { projectIds?: string[]; projectId?: string }>({ projectIds, projectId: legacy, ...value }: T) {
  return { ...value, projectIds: canonicalProjectIds(projectIds ?? (legacy ? [legacy] : [])) };
}

/** 浏览器输入：未知字段（含任何 token）一律丢弃。 */
export const backupConfigSchema = backupFields.superRefine(refineBackup).transform(canonicalSelection);
/** 本地 config.json：额外读取 Dropbox 长期凭据；旧版短期 Access token 被丢弃。 */
export const storedBackupConfigSchema = backupFields.extend({ refreshToken: secret, appSecret: secret }).superRefine(refineBackup).transform(canonicalSelection);

export function publicBackupConfig(config: BackupConfig): BackupPublicConfig {
  const { password, refreshToken, appSecret: _secret, ...rest } = config;
  return { ...rest, hasPassword: Boolean(password), hasRefreshToken: Boolean(refreshToken) };
}

export function backupFilename(config: BackupConfig, now: Date, nonce: string): string {
  return `taskboard-${config.instanceId}-${backupIdentity(config.projectIds)}-${now.toISOString().replace(/[-:.]/g, '')}-${nonce}.tbbak`;
}

/** 名字结尾：UTC 时间（无分隔符）、8 位随机串、扩展名。前缀里的实例和组合可能含 -，只从结尾解析。 */
const BACKUP_TAIL = /-(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})(\d{3})Z-[A-Za-z0-9_-]{8}\.tbbak$/;
export interface RemoteBackup { name: string; createdAt: string; local: boolean }

/**
 * 云盘目录里可恢复的加密备份，新的在前。明文 ZIP 不列出：放在云盘的明文可能被人替换，
 * 只接受用户自己上传的本机文件。
 */
export function remoteBackups(names: readonly string[], instanceId: string): RemoteBackup[] {
  const backups: RemoteBackup[] = [];
  for (const name of new Set(names)) {
    const match = name.startsWith('taskboard-') && !/[\/\\]/.test(name) ? BACKUP_TAIL.exec(name) : null;
    if (!match) continue;
    const [, y, mo, d, h, mi, sec, ms] = match;
    const created = new Date(`${y}-${mo}-${d}T${h}:${mi}:${sec}.${ms}Z`);
    if (Number.isNaN(created.getTime())) continue;
    backups.push({ name, createdAt: created.toISOString(), local: name.startsWith(`taskboard-${instanceId}-`) });
  }
  return backups.sort((a, b) => b.createdAt.localeCompare(a.createdAt) || b.name.localeCompare(a.name));
}

/** 恢复页显示的列表：backups 为 null 表示这个云盘目录还没读过。 */
export interface RemoteBackupList { backups: RemoteBackup[] | null; listedAt: string | null }

/** 云盘目录的身份：换了服务、账号（含重新授权 Dropbox）或目录，记住的列表就不再作数。只存摘要，不落明文凭据。 */
export function remoteLocation(config: BackupConfig): string {
  return createHash('sha256').update(JSON.stringify([config.provider, config.url, config.username, config.appKey, config.refreshToken, config.directory])).digest('hex');
}

/** 记下一次列目录的结果。同一目录已有更晚开始的读取时保留那份：慢的旧请求不覆盖新列表。 */
export function recordRemoteList(state: BackupState, config: BackupConfig, names: readonly string[], listedAt: Date): BackupState {
  const location = remoteLocation(config);
  const current = state.remoteList;
  if (current?.location === location && current.listedAt > listedAt.toISOString()) return state;
  return { ...state, remoteList: { location, names: remoteBackups(names, config.instanceId).map(backup => backup.name), listedAt: listedAt.toISOString() } };
}

/** 记住的列表只对读取时的那个云盘目录有效；不访问云盘。 */
export function rememberedRemoteBackups(state: BackupState, config: BackupConfig): RemoteBackupList {
  const snapshot = state.remoteList;
  if (snapshot?.location !== remoteLocation(config)) return { backups: null, listedAt: null };
  return { backups: remoteBackups(snapshot.names, config.instanceId), listedAt: snapshot.listedAt };
}

/** 附件在备份包内的路径；打包与恢复共用这一处。ID 不合法时返回 undefined。 */
export function backupFileEntry(file: { id: string; suffix: string | null }): string | undefined {
  if (!/^[A-Za-z0-9_-]+$/.test(file.id)) return undefined;
  const suffix = (file.suffix ?? '').replace(/^\.+/, '').replace(/[^A-Za-z0-9]/g, '').toLowerCase();
  return `files/${file.id}${suffix ? `.${suffix}` : ''}`;
}

export function backupIdentity(projectIds: readonly string[]): string {
  const ids = canonicalProjectIds(projectIds);
  return ids.length === 1 ? ids[0]! : `set.${createHash('sha256').update(JSON.stringify(ids)).digest('hex')}`;
}

export function canonicalProjectIds(projectIds: readonly string[]): string[] {
  return [...new Set(projectIds)].sort();
}

/**
 * 只清理此安装实例及项目组合的完整备份，不触碰其他文件或临时上传：
 * 加密备份保留最近 3 份；旧版明文 ZIP 在加密备份确认上传后全部删除。
 */
export function backupsToRemove(names: string[], config: BackupConfig): string[] {
  const prefix = `taskboard-${config.instanceId}-${backupIdentity(config.projectIds)}-`;
  const own = (ext: string) => [...new Set(names)].filter(name => name.startsWith(prefix) && new RegExp(`^\\d{8}T\\d{9}Z-[A-Za-z0-9_-]{8}\\.${ext}$`).test(name.slice(prefix.length))).sort();
  const encrypted = own('tbbak');
  return [...own('zip'), ...encrypted.slice(0, Math.max(0, encrypted.length - 3))];
}

export function scheduleKey(config: BackupConfig, now: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}:${config.time}:${backupIdentity(config.projectIds)}`;
}

export function isScheduleDue(config: BackupConfig, state: BackupState, now: Date): boolean {
  return config.enabled && scheduleKey(config, now) !== state.lastScheduledKey && now >= scheduledToday(config, now);
}

function scheduledToday(config: BackupConfig, now: Date): Date {
  const [hours, minutes] = config.time.split(':').map(Number);
  return new Date(now.getFullYear(), now.getMonth(), now.getDate(), hours!, minutes!, 0, 0);
}

export function nextScheduledAt(config: BackupConfig, now: Date): Date | null {
  if (!config.enabled) return null;
  const next = scheduledToday(config, now);
  if (next <= now) next.setDate(next.getDate() + 1);
  return next;
}
