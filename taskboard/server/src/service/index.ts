import type { YunxiaoClient } from '../integrations/yunxiao.js';
import type { BackupConfig, BackupRemote, BackupSettingsRepository } from '../logic/backup.js';
import type { BlobStore } from '../storage/blobs.js';
import { FileStore } from '../store/files.js';
import type { Db } from '../store/db.js';
import { ProjectStore } from '../store/projects.js';
import { TaskStore } from '../store/tasks.js';
import { EventBus } from './events.js';
import { FileService } from './files.js';
import { ProjectService } from './projects.js';
import { TaskService } from './tasks.js';
import { YunxiaoService } from './yunxiao.js';
import type { BackupKdfParams } from '../logic/backup-crypto.js';
import { BackupService } from './backup.js';
import { BackupRestoreService } from './backup-restore.js';
import { DropboxAuthService } from './dropbox-auth.js';

export interface ServiceDeps {
  yunxiao?: YunxiaoClient;
  yunxiaoSpaces?: string[];
  blobs?: BlobStore;
  backupSettings?: BackupSettingsRepository;
  backupRemote?: (config: BackupConfig) => BackupRemote;
  /** 测试替换 Dropbox 授权码换取请求。 */
  dropboxOAuthFetch?: typeof fetch;
  /** config.json 的 backupPassword：云盘备份加密与恢复解密都用它 */
  backupPassword?: string;
  /** 只在测试里调低密钥派生强度 */
  backupKdf?: BackupKdfParams;
  /** 恢复用的临时目录（data/tmp/restore），启动时清理 */
  restoreTempDir?: string;
}

export function createServices(db: Db, deps: ServiceDeps = {}) {
  const events = new EventBus();
  const taskStore = new TaskStore(db);
  const files = new FileStore(db);
  const fileService = new FileService(files, deps.blobs);
  const projects = new ProjectService(new ProjectStore(db), events, taskStore, fileService);
  const tasks = new TaskService(taskStore, projects, events, fileService);
  const yunxiao = deps.yunxiao && deps.blobs
    ? new YunxiaoService(deps.yunxiao, projects, tasks, taskStore, events, files, deps.blobs, deps.yunxiaoSpaces)
    : undefined;
  const backup = deps.backupSettings
    ? new BackupService(db, deps.blobs, deps.backupSettings, deps.backupRemote, { password: deps.backupPassword, kdf: deps.backupKdf })
    : undefined;
  const dropboxAuth = backup ? new DropboxAuthService(backup, deps.dropboxOAuthFetch) : undefined;
  const backupRestore = deps.backupSettings
    ? new BackupRestoreService({ db, blobs: deps.blobs, settings: deps.backupSettings, files: fileService, events, remoteFactory: deps.backupRemote, password: deps.backupPassword, tempDirectory: deps.restoreTempDir })
    : undefined;
  return { projects, tasks, events, yunxiao, files, backup, dropboxAuth, backupRestore, yunxiaoSpaces: deps.yunxiaoSpaces };
}
export type Services = ReturnType<typeof createServices>;
