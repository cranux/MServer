import { describe, expect, it } from 'vitest';
import { backupConfigSchema, storedBackupConfigSchema, backupFileEntry, backupFilename, backupsToRemove, remoteBackups, recordRemoteList, rememberedRemoteBackups, remoteLocation, isScheduleDue, nextScheduledAt, publicBackupConfig, scheduleKey, type BackupConfig } from '../../src/logic/backup.js';
const cfg: BackupConfig = { provider: 'jianguoyun', url: 'https://dav.jianguoyun.com/dav/', username: 'u', password: 'secret', refreshToken: '', appKey: '', appSecret: '', directory: 'TaskBoard', projectIds: ['project_A'], enabled: true, time: '03:00', instanceId: 'instance_A' };
describe('backup policy', () => {
  it('只删严格匹配本实例本项目的旧备份：加密备份保留最近三份', () => {
    const name = (day: string) => `taskboard-instance_A-project_A-202610${day}T030000000Z-abcdefgh.tbbak`;
    const names = [name('04'), name('01'), name('02'), name('03'), 'other.tbbak', 'taskboard-instance_B-project_A-20261001T030000000Z-abcdefgh.tbbak', '../' + name('01'), name('01') + '.tmp'];
    expect(backupsToRemove(names, cfg)).toEqual([name('01')]);
  });
  it('加密备份上传后删除同组合的全部旧明文 ZIP，不动其他组合和其他文件', () => {
    const zip = (day: string, project = 'project_A') => `taskboard-instance_A-${project}-202609${day}T030000000Z-abcdefgh.zip`;
    const names = [zip('01'), zip('02'), zip('03', 'project_B'), 'taskboard-instance_A-project_A-20261005T030000000Z-abcdefgh.tbbak', 'notes.zip'];
    expect(backupsToRemove(names, cfg)).toEqual([zip('01'), zip('02')]);
  });
  it('新备份使用 .tbbak 扩展名', () => {
    expect(backupFilename(cfg, new Date('2026-10-10T03:00:00.000Z'), 'abcdefgh')).toBe('taskboard-instance_A-project_A-20261010T030000000Z-abcdefgh.tbbak');
  });
  it('列出云盘里可恢复的加密备份：新的在前，标明是否本机产生', () => {
    const names = [
      'taskboard-instance_A-project_A-20261001T030000000Z-abcdefgh.zip',
      'taskboard-other-host-set.abc-20261005T120000000Z-12345678.tbbak',
      'taskboard-instance_A-project_A-20261003T030000000Z-abcdefgh.tbbak',
      'notes.tbbak', 'taskboard-instance_A-project_A-20261003T030000000Z-abcdefgh.tbbak.tmp', '../taskboard-x-y-20261003T030000000Z-abcdefgh.tbbak',
    ];
    // 云盘里只认加密备份：明文 ZIP 可能被人替换，只能通过上传本机文件恢复。
    expect(remoteBackups(names, 'instance_A')).toEqual([
      { name: names[1], createdAt: '2026-10-05T12:00:00.000Z', local: false },
      { name: names[2], createdAt: '2026-10-03T03:00:00.000Z', local: true },
    ]);
  });
  describe('记住的云盘列表', () => {
    const tbbak = (instance: string, day: string) => `taskboard-${instance}-project_A-202610${day}T030000000Z-abcdefgh.tbbak`;
    const at = (iso: string) => new Date(iso);

    it('目录身份只随服务、账号（含 Dropbox 重新授权）和目录变化，且不含明文凭据', () => {
      const key = remoteLocation(cfg);
      expect(remoteLocation({ ...cfg, enabled: false, time: '05:30', projectIds: ['x', 'y'], password: 'changed' })).toBe(key);
      for (const changed of [{ directory: 'Other' }, { username: 'bob' }, { url: 'https://dav.example.com/' }, { provider: 'webdav' as const }]) {
        expect(remoteLocation({ ...cfg, ...changed })).not.toBe(key);
      }
      const dropbox: BackupConfig = { ...cfg, provider: 'dropbox', url: '', username: '', password: '', appKey: 'app', refreshToken: 'token-1' };
      expect(remoteLocation({ ...dropbox, refreshToken: 'token-2' })).not.toBe(remoteLocation(dropbox));
      expect(remoteLocation(dropbox)).not.toContain('token-1');
    });

    it('没读过或换了目录时没有列表；读过后按当前实例重新标注本机', () => {
      expect(rememberedRemoteBackups({}, cfg)).toEqual({ backups: null, listedAt: null });
      const state = recordRemoteList({}, cfg, [tbbak('instance_A', '01'), tbbak('other', '02'), 'notes.txt'], at('2026-10-10T08:00:00Z'));
      expect(state.remoteList?.names).toEqual([tbbak('other', '02'), tbbak('instance_A', '01')]);
      expect(rememberedRemoteBackups(state, cfg)).toEqual({
        listedAt: '2026-10-10T08:00:00.000Z',
        backups: [
          { name: tbbak('other', '02'), createdAt: '2026-10-02T03:00:00.000Z', local: false },
          { name: tbbak('instance_A', '01'), createdAt: '2026-10-01T03:00:00.000Z', local: true },
        ],
      });
      expect(rememberedRemoteBackups(state, { ...cfg, directory: 'Other' })).toEqual({ backups: null, listedAt: null });
    });

    it('同一目录不让更早开始的读取覆盖更新的列表，其他状态原样保留', () => {
      const lastRun = { startedAt: 'a', finishedAt: 'b', projectIds: ['project_A'], status: 'success' as const };
      const newer = recordRemoteList({ lastRun, lastScheduledKey: 'k' }, cfg, [tbbak('instance_A', '02')], at('2026-10-10T09:00:00Z'));
      expect(newer).toMatchObject({ lastRun, lastScheduledKey: 'k' });
      expect(recordRemoteList(newer, cfg, [tbbak('instance_A', '01')], at('2026-10-10T08:00:00Z'))).toBe(newer);
      const moved = recordRemoteList(newer, { ...cfg, directory: 'Other' }, [], at('2026-10-10T08:00:00Z'));
      expect(rememberedRemoteBackups(moved, { ...cfg, directory: 'Other' })).toEqual({ backups: [], listedAt: '2026-10-10T08:00:00.000Z' });
    });
  });
  it('附件在包内的路径只由文件 ID 和清洗后的扩展名决定', () => {
    expect(backupFileEntry({ id: 'abc_DEF-123', suffix: '.PNG' })).toBe('files/abc_DEF-123.png');
    expect(backupFileEntry({ id: 'abc', suffix: null })).toBe('files/abc');
    expect(backupFileEntry({ id: 'abc', suffix: 'ta r/../gz' })).toBe('files/abc.targz');
    expect(backupFileEntry({ id: '../evil', suffix: 'png' })).toBeUndefined();
  });
  it('时间到了才执行，持久化日期和时间键防重启重复', () => {
    const now = new Date(2026, 9, 10, 3, 0);
    expect(isScheduleDue(cfg, {}, new Date(2026, 9, 10, 2, 59))).toBe(false);
    expect(isScheduleDue(cfg, {}, now)).toBe(true);
    expect(isScheduleDue(cfg, { lastScheduledKey: '2026-10-10:03:00:project_A' }, now)).toBe(false);
    expect(isScheduleDue({ ...cfg, time: '21:15' }, {}, new Date(2026, 9, 10, 21, 14))).toBe(false);
    expect(isScheduleDue({ ...cfg, enabled: false }, {}, now)).toBe(false);
  });
  it('下次执行时间使用本地时间并跨日', () => {
    expect(nextScheduledAt(cfg, new Date(2026, 9, 10, 2, 0))?.getTime()).toBe(new Date(2026, 9, 10, 3, 0).getTime());
    expect(nextScheduledAt(cfg, new Date(2026, 9, 10, 4, 0))?.getTime()).toBe(new Date(2026, 9, 11, 3, 0).getTime());
    expect(nextScheduledAt({ ...cfg, enabled: false }, new Date())).toBeNull();
  });
  it('不回显秘密，并使用可排序的 UTC 文件名', () => {
    const result = publicBackupConfig({ ...cfg, refreshToken: 'secret3', appSecret: 'secret4' });
    expect(JSON.stringify(result)).not.toContain('secret');
    expect(result).toMatchObject({ hasPassword: true, hasRefreshToken: true });
    expect(result).not.toHaveProperty('hasToken');
    expect(result).not.toHaveProperty('hasAppSecret');
  });
  it('验证时间、HTTPS 地址及云端路径，拒绝穿越和 URL 内嵌凭据', () => {
    expect(backupConfigSchema.safeParse(cfg).success).toBe(true);
    for (const bad of [{ time: '25:00' }, { time: '3:00' }, { url: 'http://dav.example.com/' }, { url: 'https://u:p@example.com/' }, { directory: '../other' }, { directory: 'backup/../other' }, { url: 'https://example.com/?token=secret' }]) {
      expect(backupConfigSchema.safeParse({ ...cfg, ...bad }).success).toBe(false);
    }
  });
  it('浏览器提交的 token 一律丢弃：Dropbox 只能经授权回调拿到长期凭据', () => {
    const parsed = backupConfigSchema.parse({ ...cfg, provider: 'dropbox', appKey: 'public-key', token: 'short-lived', refreshToken: 'injected', appSecret: 'injected' });
    for (const key of ['token', 'refreshToken', 'appSecret']) expect(parsed).not.toHaveProperty(key);
    expect(storedBackupConfigSchema.parse({ ...cfg, token: 'short-lived', refreshToken: 'kept', appSecret: 'legacy' })).toMatchObject({ refreshToken: 'kept', appSecret: 'legacy' });
    expect(storedBackupConfigSchema.parse({ ...cfg, token: 'short-lived' })).not.toHaveProperty('token');
  });
  it('Dropbox 必须有 App key，且不能含空白或非 ASCII 字符', () => {
    const dropbox = { ...cfg, provider: 'dropbox' };
    expect(backupConfigSchema.safeParse({ ...dropbox, appKey: 'a1b2c3d4e5f6g7h' }).success).toBe(true);
    for (const appKey of ['', 'has space', '中文', 'a'.repeat(201)]) expect(backupConfigSchema.safeParse({ ...dropbox, appKey }).success).toBe(false);
  });
  it('normalizes selected projects while accepting legacy single-project requests', () => {
    expect(backupConfigSchema.parse({ ...cfg, projectIds: ['project_B', 'project_A', 'project_B'] }).projectIds).toEqual(['project_A', 'project_B']);
    const { projectIds: _projects, ...legacy } = cfg;
    const parsed = backupConfigSchema.parse({ ...legacy, projectId: 'project_A' });
    expect(parsed.projectIds).toEqual(['project_A']);
    expect(parsed).not.toHaveProperty('projectId');
  });
  it('未开启每日备份时可以不选项目（新电脑先连云盘再恢复）', () => {
    expect(backupConfigSchema.safeParse({ ...cfg, projectIds: [], enabled: false }).success).toBe(true);
    expect(backupConfigSchema.safeParse({ ...cfg, projectIds: [], enabled: true }).success).toBe(false);
  });
  it('rejects an empty or invalid selection even when a legacy project is provided', () => {
    for (const projectIds of [[], ['project_A', '../unsafe'], ['project_A', ''], 'project_A', [null]]) {
      expect(backupConfigSchema.safeParse({ ...cfg, projectIds, projectId: 'project_A' }).success).toBe(false);
    }
    const { projectIds: _projects, ...missing } = cfg;
    expect(backupConfigSchema.safeParse(missing).success).toBe(false);
  });
  it('uses one retention pool and daily claim for the same canonical project set', () => {
    const multi = { ...cfg, projectIds: ['project_B', 'project_A', 'project_B'] };
    const prefix = 'taskboard-instance_A-set.cf99c3dc05753cb8c9e26eee30518ac0edb2489788cad67cf1a68cf7ff245808-';
    const own = (day: string) => `${prefix}202610${day}T030000000Z-abcdefgh.tbbak`;
    expect(backupFilename(multi, new Date('2026-10-10T03:00:00Z'), 'abcdefgh')).toBe(own('10'));
    const otherSet = backupFilename({ ...cfg, projectIds: ['project_A', 'project_C'] }, new Date('2026-10-01T03:00:00Z'), 'abcdefgh');
    const singleton = 'taskboard-instance_A-project_A-20261001T030000000Z-abcdefgh.tbbak';
    expect(backupsToRemove([own('04'), own('01'), own('02'), own('03'), own('01'), otherSet, singleton, own('01') + '.tmp'], multi)).toEqual([own('01')]);
    const now = new Date(2026, 9, 10, 3, 0);
    const claim = '2026-10-10:03:00:set.cf99c3dc05753cb8c9e26eee30518ac0edb2489788cad67cf1a68cf7ff245808';
    expect(scheduleKey(multi, now)).toBe(claim);
    expect(isScheduleDue({ ...cfg, projectIds: ['project_A', 'project_B'] }, { lastScheduledKey: claim }, now)).toBe(false);
    expect(isScheduleDue({ ...cfg, projectIds: ['project_A', 'project_C'] }, { lastScheduledKey: claim }, now)).toBe(true);
  });
});
