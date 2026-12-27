import { randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { backupConfigSchema, JIANGUOYUN_URL, storedBackupConfigSchema, type BackupConfig, type BackupConfigInput, type BackupSettingsRepository, type BackupState, type DropboxCredentials } from '../logic/backup.js';
import { AppError } from '../service/errors.js';

/** 备份设置合并到现有配置，运行状态独立保存；不保存到浏览器。 */
export class BackupSettingsStore implements BackupSettingsRepository {
  constructor(private home: string) {}

  private read(file: string): Record<string, unknown> {
    const path = join(this.home, file);
    return existsSync(path) ? JSON.parse(readFileSync(path, 'utf8')) as Record<string, unknown> : {};
  }

  private write(file: string, value: unknown): void {
    mkdirSync(this.home, { recursive: true });
    const path = join(this.home, file);
    const temp = `${path}.${randomBytes(6).toString('hex')}.tmp`;
    try {
      writeFileSync(temp, JSON.stringify(value, null, 2) + '\n', { mode: 0o600, flag: 'wx' });
      renameSync(temp, path);
    } finally { rmSync(temp, { force: true }); }
  }

  load(): BackupConfig | null {
    const raw = this.read('config.json').backup;
    if (!raw) return null;
    const parsed = storedBackupConfigSchema.safeParse(raw);
    const instanceId = (raw as { instanceId?: unknown }).instanceId;
    if (!parsed.success || typeof instanceId !== 'string' || !/^[A-Za-z0-9_-]{1,64}$/.test(instanceId)) throw AppError.validation('本地备份配置无效，请重新保存');
    const cfg = parsed.data;
    return { ...cfg, instanceId, password: cfg.password ?? '', refreshToken: cfg.refreshToken ?? '', appSecret: cfg.appSecret ?? '' };
  }

  save(input: BackupConfigInput, credentials?: DropboxCredentials): BackupConfig {
    const parsed = backupConfigSchema.safeParse(input);
    if (!parsed.success) throw AppError.validation('备份配置无效：检查时间、项目、HTTPS 地址、远端目录和 Dropbox App key');
    const value = parsed.data;
    const previous = this.load();
    const url = value.provider === 'jianguoyun' ? JIANGUOYUN_URL : value.url;
    const sameProvider = previous?.provider === value.provider;
    const sameWebdav = sameProvider && previous?.url === url && previous?.username === value.username;
    const sameDropbox = sameProvider && previous?.appKey === value.appKey;
    const cfg: BackupConfig = {
      ...value, url,
      instanceId: previous?.instanceId ?? randomBytes(8).toString('hex'),
      password: value.password ?? (sameWebdav ? previous?.password ?? '' : ''),
      // 新授权替换旧凭据（含旧版 App secret）；普通保存只在同一 Dropbox 应用下沿用。
      refreshToken: credentials?.refreshToken ?? (sameDropbox ? previous?.refreshToken ?? '' : ''),
      appSecret: credentials ? '' : sameDropbox ? previous?.appSecret ?? '' : '',
    };
    if (cfg.provider === 'dropbox') {
      if (!cfg.refreshToken) throw AppError.validation('请先连接 Dropbox：确认授权后会自动保存长期凭据');
      cfg.password = ''; cfg.username = ''; cfg.url = '';
    } else {
      if (!cfg.username || !cfg.password) throw AppError.validation('WebDAV 需要用户名和应用密码；换服务器或账号后请重新填写密码');
      cfg.refreshToken = ''; cfg.appKey = ''; cfg.appSecret = '';
    }
    this.write('config.json', { ...this.read('config.json'), backup: cfg });
    return cfg;
  }

  loadState(): BackupState {
    const state = this.read('backup-state.json') as BackupState & { lastRun?: BackupState['lastRun'] & { projectId?: string } };
    const legacy = state.lastRun as (BackupState['lastRun'] & { projectId?: string }) | undefined;
    if (legacy && !legacy.projectIds && legacy.projectId) {
      const { projectId: _legacy, ...run } = legacy;
      state.lastRun = { ...run, projectIds: [legacy.projectId] };
    }
    return state;
  }
  saveState(state: BackupState): void { this.write('backup-state.json', state); }
}
