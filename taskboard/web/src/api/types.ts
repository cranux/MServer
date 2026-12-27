export type Status = 'todo' | 'doing' | 'done';
export type Priority = 'high' | 'medium' | 'low';
export type Source = 'ai' | 'human';
export interface Project { id: string; name: string; created_at: string }
/** external：任务同步自云效，名字是云效那边的地址，看板里不能改。 */
export interface ProjectWithCounts extends Project { counts: Record<Status, number>; external: boolean }
export interface Attachment { id: string; name: string; size?: number | null; url: string }

export interface Task {
  id: string; project_id: string; parent_id: string | null;
  title: string; note: string; status: Status; priority: Priority; source: Source;
  position: number; created_at: string; updated_at: string; completed_at: string | null;
  external_id: string | null;
}
export interface TaskTree extends Task { children: Task[] }

export type BackupProvider = 'jianguoyun' | 'webdav' | 'dropbox';
/** Dropbox 只填公开的 App key；长期凭据由服务端在授权回调里保存，浏览器拿不到也提交不了。 */
export interface BackupConfigInput {
  provider: BackupProvider;
  url: string;
  username: string;
  password?: string;
  appKey: string;
  directory: string;
  projectIds: string[];
  enabled: boolean;
  time: string;
}
export interface BackupPublicConfig extends Omit<BackupConfigInput, 'password'> {
  instanceId: string;
  hasPassword: boolean;
  /** Dropbox 已连接（保存了长期 Refresh token） */
  hasRefreshToken: boolean;
}
export interface BackupRun {
  startedAt: string;
  finishedAt: string;
  projectIds: string[];
  filename?: string;
  status: 'success' | 'error';
  message?: string;
}
export interface BackupStatus {
  config: BackupPublicConfig | null;
  running: boolean;
  lastRun: BackupRun | null;
  nextRun: string | null;
  timeZone: string;
  /** 需要登记到 Dropbox 应用的回调地址 */
  dropboxRedirectUri: string;
}
export interface DropboxAuthorization { authorizationUrl: string; redirectUri: string; expiresAt: string }

/** 云盘里可恢复的备份（只列加密备份） */
export interface RemoteBackup { name: string; createdAt: string; local: boolean }
/** 服务端记住的云盘列表：backups 为 null 表示这个云盘目录还没读过；listedAt 是开始读取云盘的时间 */
export interface RemoteBackupList { backups: RemoteBackup[] | null; listedAt: string | null }
export interface RestorePlanItem {
  id: string; name: string; finalName: string;
  action: 'overwrite' | 'create';
  tasks: number; files: number;
  /** 有值时不能恢复，内容是原因 */
  blocked?: string;
}
export interface RestorePreview { session: string; createdAt: string; encrypted: boolean; expiresAt: string; projects: RestorePlanItem[] }
export interface RestoreResult { projects: Array<{ id: string; name: string; action: RestorePlanItem['action'] }> }
