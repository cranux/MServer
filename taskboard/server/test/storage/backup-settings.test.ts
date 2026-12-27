import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { BackupSettingsStore } from '../../src/storage/backup-settings.js';
const dirs: string[] = [];
const fixture = () => { const home = mkdtempSync(join(tmpdir(), 'tb-backup-settings-')); dirs.push(home); writeFileSync(join(home, 'config.json'), JSON.stringify({ token: 'rest-secret', mcpToken: 'mcp-secret', port: 3777 })); return { home, store: new BackupSettingsStore(home) }; };
const input = { provider: 'webdav' as const, url: 'https://dav.example.com/', username: 'me', password: 'app-secret', appKey: '', directory: 'TaskBoard', projectIds: ['project_A'], enabled: true, time: '04:35' };
afterEach(() => dirs.splice(0).forEach(dir => rmSync(dir, { recursive: true, force: true })));
describe('backup settings persistence', () => {
  it('保留原有应用配置，重启后仍读到备份设置与实例 ID', () => {
    const { home, store } = fixture();
    const saved = store.save(input);
    const reloaded = new BackupSettingsStore(home).load();
    expect(reloaded).toEqual(saved);
    const raw = JSON.parse(readFileSync(join(home, 'config.json'), 'utf8'));
    expect(raw.token).toBe('rest-secret');
    expect(raw.mcpToken).toBe('mcp-secret');
    expect(statSync(join(home, 'config.json')).mode & 0o777).toBe(0o600);
  });
  it('留空保留旧密码，切换 URL 不可把旧密码带到新服务器', () => {
    const { store } = fixture();
    store.save(input);
    expect(store.save({ ...input, password: undefined }).password).toBe('app-secret');
    expect(() => store.save({ ...input, password: undefined, url: 'https://other.example.com/' })).toThrow();
    expect(store.load()?.url).toBe('https://dav.example.com/');
  });
  it('Dropbox 只在授权回调时写入 Refresh token，切换提供商不保留 WebDAV 密码', () => {
    const { home, store } = fixture();
    store.save(input);
    const dropbox = { ...input, provider: 'dropbox' as const, username: '', url: '', password: undefined, appKey: 'public-app-key' };
    expect(() => store.save(dropbox)).toThrow(/连接 Dropbox/);
    const saved = store.save(dropbox, { refreshToken: 'pkce-refresh' });
    expect(saved).toMatchObject({ refreshToken: 'pkce-refresh', appKey: 'public-app-key', appSecret: '', password: '' });
    expect(saved).not.toHaveProperty('token');
    expect(new BackupSettingsStore(home).load()).toEqual(saved);
  });
  it('普通保存沿用同一 App key 的长期授权，换 App key 必须重新连接', () => {
    const { store } = fixture();
    const dropbox = { ...input, provider: 'dropbox' as const, username: '', url: '', password: undefined, appKey: 'app-a' };
    store.save(dropbox, { refreshToken: 'refresh-a' });
    expect(store.save({ ...dropbox, time: '05:00' }).refreshToken).toBe('refresh-a');
    expect(() => store.save({ ...dropbox, appKey: 'app-b' })).toThrow(/连接 Dropbox/);
    expect(store.load()).toMatchObject({ appKey: 'app-a', refreshToken: 'refresh-a', time: '05:00' });
  });
  it('旧配置的短期 Access token 读取时丢弃、保存时清除；旧 App secret 在重新连接前继续可用', () => {
    const { home, store } = fixture();
    const legacy = { ...input, provider: 'dropbox', username: '', url: '', password: '', token: 'short-lived', refreshToken: 'manual-refresh', appKey: 'app-a', appSecret: 'legacy-secret', instanceId: 'legacy_instance' };
    writeFileSync(join(home, 'config.json'), JSON.stringify({ token: 'rest-secret', backup: legacy }));
    expect(store.load()).not.toHaveProperty('token');
    const { password: _p, token: _t, refreshToken: _r, appSecret: _s, instanceId: _i, ...fields } = legacy;
    expect(store.save({ ...fields, provider: 'dropbox' })).toMatchObject({ refreshToken: 'manual-refresh', appSecret: 'legacy-secret' });
    expect(JSON.parse(readFileSync(join(home, 'config.json'), 'utf8')).backup).not.toHaveProperty('token');
    expect(store.save({ ...fields, provider: 'dropbox' }, { refreshToken: 'pkce-refresh' })).toMatchObject({ refreshToken: 'pkce-refresh', appSecret: '' });
  });
  it('每日执行标记和失败记录独立原子持久化', () => {
    const { home, store } = fixture();
    const state = { lastScheduledKey: '2026-10-10:04:35:project_A', lastRun: { startedAt: '2026-10-10T12:00:00Z', finishedAt: '2026-10-10T12:01:00Z', projectIds: ['project_A'], status: 'error' as const, message: '上传失败' } };
    store.saveState(state);
    expect(new BackupSettingsStore(home).loadState()).toEqual(state);
    expect(store.load()).toBeNull();
  });
  it('migrates legacy configuration on load and persists only canonical selections on save', () => {
    const { home, store } = fixture();
    const { projectIds: _selection, ...legacy } = input;
    writeFileSync(join(home, 'config.json'), JSON.stringify({ backup: { ...legacy, projectId: 'project_A', instanceId: 'legacy_instance' } }));
    expect(store.load()).toMatchObject({ projectIds: ['project_A'], instanceId: 'legacy_instance' });
    expect(store.load()).not.toHaveProperty('projectId');
    const { projectIds: _ids, ...fields } = input;
    const saved = store.save({ ...fields, password: undefined, projectIds: ['project_B', 'project_A', 'project_B'] });
    expect(saved.projectIds).toEqual(['project_A', 'project_B']);
    expect(saved.password).toBe('app-secret');
    expect(saved.instanceId).toBe('legacy_instance');
    const persisted = JSON.parse(readFileSync(join(home, 'config.json'), 'utf8')).backup;
    expect(persisted.projectIds).toEqual(['project_A', 'project_B']);
    expect(persisted).not.toHaveProperty('projectId');
    expect(new BackupSettingsStore(home).load()).toEqual(saved);
  });
  it('returns legacy run history as projectIds without changing its daily claim', () => {
    const { home, store } = fixture();
    writeFileSync(join(home, 'backup-state.json'), JSON.stringify({
      lastScheduledKey: '2026-10-10:04:35:project_A',
      lastRun: { startedAt: '2026-10-10T12:00:00Z', finishedAt: '2026-10-10T12:01:00Z', projectId: 'project_A', status: 'success' },
    }));
    const loaded = store.loadState();
    expect(loaded.lastScheduledKey).toBe('2026-10-10:04:35:project_A');
    expect(loaded.lastRun?.projectIds).toEqual(['project_A']);
    expect(loaded.lastRun).not.toHaveProperty('projectId');
  });
});
