import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApp } from '../../src/http/app.js';
import { createServices } from '../../src/service/index.js';
import { BackupSettingsStore } from '../../src/storage/backup-settings.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb } from '../../src/store/db.js';
import type { BackupRemote } from '../../src/logic/backup.js';
let home: string; let db: ReturnType<typeof openDb>; let services: ReturnType<typeof createServices>; let app: ReturnType<typeof createApp>;
const cloud = new Map<string, Buffer>();
const remote: BackupRemote = { upload: async (name, file) => { cloud.set(name, readFileSync(file)); }, list: async () => [...cloud.keys()], download: async (name, path) => { writeFileSync(path, cloud.get(name)!, { flag: 'wx' }); }, remove: async name => { cloud.delete(name); } };
let exchange: ReturnType<typeof vi.fn<typeof fetch>>;
beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), 'tb-backup-http-')); db = openDb(':memory:'); cloud.clear();
  exchange = vi.fn<typeof fetch>().mockResolvedValue(new Response(JSON.stringify({ access_token: 'private-oauth-access', refresh_token: 'private-oauth-refresh', token_type: 'bearer', expires_in: 14400, scope: 'files.content.write files.content.read files.metadata.read' }), { status: 200, headers: { 'content-type': 'application/json' } }));
  services = createServices(db, { blobs: createBlobStore(join(home, 'files')), backupSettings: new BackupSettingsStore(home), backupRemote: () => remote, dropboxOAuthFetch: exchange, backupPassword: 'http-backup-password', backupKdf: { log2N: 14, r: 8, p: 1, log2Chunk: 16 } });
  app = createApp({ services, token: 'rest-secret', mcpToken: 'mcp-secret' });
});
afterEach(() => { db.close(); rmSync(home, { recursive: true, force: true }); });
const req = (path: string, method = 'GET', value?: unknown, token = 'rest-secret') => app.request(path, { method, headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' }, body: value === undefined ? undefined : JSON.stringify(value) });
const form = (projectId: string) => ({ projectId, provider: 'jianguoyun', url: 'https://dav.jianguoyun.com/dav/', username: 'account', password: 'private-app-password', directory: 'TaskBoard', enabled: true, time: '21:45' });
const dropboxForm = (projectId: string) => ({ projectIds: [projectId], provider: 'dropbox', appKey: 'test-app-key', directory: 'TaskBoard', enabled: true, time: '21:45' });
const location = (response: Response) => response.headers.get('location');
describe('authenticated backup API', () => {
  it('REST token 可操作备份，MCP token 不可读取配置或触发上传', async () => {
    const project = services.projects.create('selected');
    expect((await req('/api/backup')).status).toBe(200);
    expect((await req('/api/backup', 'GET', undefined, 'mcp-secret')).status).toBe(401);
    expect((await req('/api/backup', 'PUT', form(project.id), 'mcp-secret')).status).toBe(401);
    expect((await req('/api/backup/run', 'POST', {}, 'mcp-secret')).status).toBe(401);
    expect(cloud.size).toBe(0);
  });
  it('保存选择项目和任意时间，不在返回的配置或备份状态中暴露凭据', async () => {
    const project = services.projects.create('selected');
    const saved = await req('/api/backup', 'PUT', form(project.id));
    expect(saved.status).toBe(200);
    const status = await saved.json();
    expect(status.config.projectIds).toEqual([project.id]);
    expect(status.config).not.toHaveProperty('projectId');
    expect(status.config.time).toBe('21:45');
    expect(status.config.hasPassword).toBe(true);
    expect(JSON.stringify(status)).not.toContain('private-app-password');
    const done = await req('/api/backup/run', 'POST', {});
    expect(done.status).toBe(200);
    expect((await done.json()).status).toBe('success');
    expect(cloud.size).toBe(1);
    expect((await (await req('/api/backup')).json()).lastRun.status).toBe('success');
  });
  it('拒绝无效时间、未知项目、没有设置时执行，拒绝格式错误 JSON', async () => {
    const project = services.projects.create('selected');
    expect((await req('/api/backup/run', 'POST', {})).status).toBe(400);
    expect((await req('/api/backup', 'PUT', { ...form(project.id), time: '27:00' })).status).toBe(400);
    expect((await req('/api/backup', 'PUT', form('unknown'))).status).toBe(404);
    const response = await app.request('/api/backup', { method: 'PUT', headers: { authorization: 'Bearer rest-secret', 'content-type': 'application/json' }, body: '{invalid' });
    expect(response.status).toBe(400);
    expect(cloud.size).toBe(0);
  });
  it('项目删除后可以停用已有每日计划，不能给不存在的项目新建计划', async () => {
    const project = services.projects.create('selected');
    expect((await req('/api/backup', 'PUT', form(project.id))).status).toBe(200);
    services.projects.remove(project.id);
    const response = await req('/api/backup', 'PUT', { ...form(project.id), enabled: false });
    expect(response.status).toBe(200);
    const status = await response.json();
    expect(status.config.enabled).toBe(false);
    expect(status.nextRun).toBeNull();
    expect((await req('/api/backup', 'PUT', { ...form('unknown'), enabled: false })).status).toBe(404);
  });
  it('saves a canonical selection and uploads one ZIP for all selected projects', async () => {
    const first = services.projects.create('first');
    const second = services.projects.create('second');
    const { projectId: _legacy, ...fields } = form(first.id);
    const saved = await req('/api/backup', 'PUT', { ...fields, projectIds: [second.id, first.id, second.id] });
    expect(saved.status).toBe(200);
    const chosen = [first.id, second.id].sort();
    expect((await saved.json()).config.projectIds).toEqual(chosen);
    const done = await req('/api/backup/run', 'POST', {});
    expect(done.status).toBe(200);
    expect((await done.json()).projectIds).toEqual(chosen);
    expect(cloud.size).toBe(1);
    expect((await (await req('/api/backup')).json()).lastRun.projectIds).toEqual(chosen);
  });
  it('rejects empty selections and missing members without replacing saved settings', async () => {
    const project = services.projects.create('selected');
    expect((await req('/api/backup', 'PUT', form(project.id))).status).toBe(200);
    expect((await req('/api/backup', 'PUT', { ...form(project.id), projectIds: [] })).status).toBe(400);
    expect((await req('/api/backup', 'PUT', { ...form(project.id), projectIds: [project.id, 'missing'] })).status).toBe(404);
    expect((await (await req('/api/backup')).json()).config.projectIds).toEqual([project.id]);
  });
  it('allows only the unchanged saved set to be disabled after a selected project is deleted', async () => {
    const first = services.projects.create('first');
    const second = services.projects.create('second');
    const fields = { ...form(first.id), projectIds: [first.id, second.id] };
    expect((await req('/api/backup', 'PUT', fields)).status).toBe(200);
    services.projects.remove(second.id);
    expect((await req('/api/backup', 'PUT', { ...fields, projectIds: [second.id, first.id], enabled: false })).status).toBe(200);
    expect((await (await req('/api/backup')).json()).nextRun).toBeNull();
    expect((await req('/api/backup', 'PUT', { ...fields, projectIds: [second.id], enabled: false })).status).toBe(404);
    expect((await req('/api/backup', 'PUT', fields)).status).toBe(404);
    expect((await req('/api/backup/run', 'POST', {})).status).toBe(502);
    expect(cloud.size).toBe(0);
  });
});

describe('Dropbox authorization API', () => {
  it('requires the REST token to start authorization and exempts only the exact GET callback', async () => {
    const project = services.projects.create('selected');
    expect((await app.request('/api/backup/dropbox/authorize', { method: 'POST' })).status).toBe(401);
    expect((await req('/api/backup/dropbox/authorize', 'POST', dropboxForm(project.id), 'mcp-secret')).status).toBe(401);
    for (const [path, method] of [
      ['/api/backup/dropbox/callback', 'POST'],
      ['/api/backup/dropbox/callback', 'HEAD'],
      ['/api/backup/dropbox/callback/', 'GET'],
      ['/api/backup/dropbox/callback/other', 'GET'],
    ]) expect((await app.request(path!, { method })).status).toBe(401);
    expect((await req('/api/backup/dropbox/authorize', 'POST', dropboxForm(project.id))).status).toBe(200);
    const unknown = await app.request('/api/backup/dropbox/callback?state=unknown&code=private-code');
    expect(unknown.status).toBe(303);
    expect(location(unknown)).toBe('http://localhost/?backup=dropbox-expired');
    expect(services.backup!.status().config).toBeNull();
  });

  it('tells the browser which callback address to register', async () => {
    expect((await (await req('/api/backup')).json()).dropboxRedirectUri).toBe('http://localhost/api/backup/dropbox/callback');
  });

  it('returns an offline PKCE URL, saves the Refresh token on callback and redirects back without credentials', async () => {
    const project = services.projects.create('selected');
    const started = await req('/api/backup/dropbox/authorize', 'POST', dropboxForm(project.id));
    expect(started.status).toBe(200);
    expect(started.headers.get('cache-control')).toBe('no-store');
    const authorization = await started.json();
    expect(authorization.redirectUri).toBe('http://localhost/api/backup/dropbox/callback');
    expect(Number.isFinite(Date.parse(authorization.expiresAt))).toBe(true);
    const target = new URL(authorization.authorizationUrl);
    expect(target.origin).toBe('https://www.dropbox.com');
    expect(target.searchParams.get('redirect_uri')).toBe(authorization.redirectUri);
    expect(target.searchParams.get('token_access_type')).toBe('offline');
    expect(target.searchParams.get('code_challenge_method')).toBe('S256');
    const callback = await app.request(`${authorization.redirectUri}?state=${target.searchParams.get('state')}&code=private-authorization-code`);
    expect(callback.status).toBe(303);
    expect(location(callback)).toBe('http://localhost/?backup=dropbox-connected');
    expect(callback.headers.get('cache-control')).toBe('no-store');
    expect(callback.headers.get('referrer-policy')).toBe('no-referrer');
    const body = await callback.text();
    const status = await (await req('/api/backup')).json();
    expect(status.config).toMatchObject({ provider: 'dropbox', projectIds: [project.id], appKey: 'test-app-key', hasRefreshToken: true, time: '21:45' });
    expect(status.config).not.toHaveProperty('hasToken');
    expect(new BackupSettingsStore(home).load()!.refreshToken).toBe('private-oauth-refresh');
    expect(JSON.parse(readFileSync(join(home, 'config.json'), 'utf8')).backup).not.toHaveProperty('token');
    for (const secret of ['private-authorization-code', 'private-oauth-access', 'private-oauth-refresh']) {
      expect(body + location(callback)).not.toContain(secret);
      expect(JSON.stringify(status)).not.toContain(secret);
      expect(JSON.stringify(authorization)).not.toContain(secret);
    }
  });

  it('connects Dropbox on an empty board while daily backup is off, so a new computer can restore', async () => {
    const started = await req('/api/backup/dropbox/authorize', 'POST', { ...dropboxForm('unused'), projectIds: [], enabled: false });
    expect(started.status).toBe(200);
    const state = new URL((await started.json()).authorizationUrl).searchParams.get('state');
    const callback = await app.request(`http://localhost/api/backup/dropbox/callback?state=${state}&code=private-authorization-code`);
    expect(location(callback)).toBe('http://localhost/?backup=dropbox-connected');
    expect(services.backup!.status().config).toMatchObject({ provider: 'dropbox', projectIds: [], enabled: false, hasRefreshToken: true });
    expect((await req('/api/backup/dropbox/authorize', 'POST', { ...dropboxForm('unused'), projectIds: [] })).status).toBe(400);
  });

  it('ignores tokens submitted by the browser: Dropbox can only be connected through authorization', async () => {
    const project = services.projects.create('selected');
    const injected = { ...dropboxForm(project.id), token: 'short-lived', refreshToken: 'injected-refresh', appSecret: 'injected-secret' };
    expect((await req('/api/backup', 'PUT', injected)).status).toBe(400);
    expect(services.backup!.status().config).toBeNull();
  });

  it('uses the configured public origin for the callback and the return address', async () => {
    app = createApp({ services, token: 'rest-secret', publicUrl: 'https://board.example.test/ignored?private=value' });
    const project = services.projects.create('selected');
    const authorization = await (await req('/api/backup/dropbox/authorize', 'POST', dropboxForm(project.id))).json();
    expect(authorization.redirectUri).toBe('https://board.example.test/api/backup/dropbox/callback');
    const state = new URL(authorization.authorizationUrl).searchParams.get('state');
    const response = await app.request(`https://internal.example.test/api/backup/dropbox/callback?state=${state}&code=private-code`);
    expect(location(response)).toBe('https://board.example.test/?backup=dropbox-connected');
  });

  it('keeps saved settings after denial and does not reflect the provider text', async () => {
    const project = services.projects.create('selected');
    await req('/api/backup', 'PUT', form(project.id));
    const previous = services.backup!.status().config;
    const authorization = await (await req('/api/backup/dropbox/authorize', 'POST', dropboxForm(project.id))).json();
    const state = new URL(authorization.authorizationUrl).searchParams.get('state');
    const attackerText = '</script><img src=x onerror=alert(1)>private-denial';
    const response = await app.request(`/api/backup/dropbox/callback?state=${state}&error=access_denied&error_description=${encodeURIComponent(attackerText)}`);
    expect(location(response)).toBe('http://localhost/?backup=dropbox-denied');
    expect(await response.text()).not.toContain('private-denial');
    expect(services.backup!.status().config).toEqual(previous);
    expect(exchange).not.toHaveBeenCalled();
  });

  it('does not log or echo exchange failures and refuses a callback replay', async () => {
    const project = services.projects.create('selected');
    const authorization = await (await req('/api/backup/dropbox/authorize', 'POST', dropboxForm(project.id))).json();
    const state = new URL(authorization.authorizationUrl).searchParams.get('state');
    exchange.mockRejectedValueOnce(new Error('private-code private-remote-token </script>'));
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      const path = `/api/backup/dropbox/callback?state=${state}&code=private-code`;
      const response = await app.request(path);
      expect(location(response)).toBe('http://localhost/?backup=dropbox-failed');
      expect(await response.text()).not.toContain('private-remote-token');
      expect(log).not.toHaveBeenCalled();
      expect(services.backup!.status().config).toBeNull();
      expect(location(await app.request(path))).toBe('http://localhost/?backup=dropbox-expired');
    } finally { log.mockRestore(); }
  });
});

describe('restore API', () => {
  it('requires the REST token for every restore endpoint', async () => {
    for (const [path, method] of [
      ['/api/backup/restore/remote', 'GET'], ['/api/backup/restore/remote', 'POST'], ['/api/backup/restore/remote/refresh', 'POST'], ['/api/backup/restore/upload', 'POST'],
      ['/api/backup/restore/session/apply', 'POST'], ['/api/backup/restore/session', 'DELETE'],
    ]) {
      expect((await app.request(path!, { method })).status).toBe(401);
      expect((await req(path!, method, undefined, 'mcp-secret')).status).toBe(401);
    }
  });

  it('backs up encrypted, then restores a deleted project from the cloud list', async () => {
    const project = services.projects.create('restored');
    expect((await req('/api/tasks', 'POST', { project: 'restored', title: 'kept task' })).status).toBe(201);
    expect((await req('/api/backup', 'PUT', form(project.id))).status).toBe(200);
    expect((await req('/api/backup/run', 'POST', {})).status).toBe(200);
    const [name] = [...cloud.keys()];
    expect(name).toMatch(/\.tbbak$/);
    expect(cloud.get(name!)!.includes(Buffer.from('kept task'))).toBe(false);
    expect((await req(`/api/projects/${project.id}`, 'DELETE')).status).toBeLessThan(300);
    // 备份时列过目录，列表已记住；刷新才重新读云盘
    const backups = [{ name, createdAt: expect.any(String), local: true }];
    expect(await (await req('/api/backup/restore/remote')).json()).toEqual({ backups, listedAt: expect.any(String) });
    expect(await (await req('/api/backup/restore/remote/refresh', 'POST', {})).json()).toEqual({ backups, listedAt: expect.any(String) });
    const preview = await (await req('/api/backup/restore/remote', 'POST', { name })).json();
    expect(preview.projects).toEqual([expect.objectContaining({ id: project.id, action: 'create', tasks: 1 })]);
    const applied = await req(`/api/backup/restore/${preview.session}/apply`, 'POST', { projectIds: [project.id] });
    expect(applied.status).toBe(200);
    expect(await applied.json()).toEqual({ projects: [{ id: project.id, name: 'restored', action: 'create' }] });
    const tree = await (await req(`/api/projects/${project.id}/tasks`)).json();
    expect(tree.map((t: { title: string }) => t.title)).toEqual(['kept task']);
  });

  it('restores from an uploaded file body and discards previews on request', async () => {
    const project = services.projects.create('uploaded');
    await req('/api/backup', 'PUT', form(project.id));
    await req('/api/backup/run', 'POST', {});
    const bytes = [...cloud.values()][0]!;
    const upload = await app.request('/api/backup/restore/upload', { method: 'POST', headers: { authorization: 'Bearer rest-secret', 'content-type': 'application/octet-stream' }, body: new Uint8Array(bytes) });
    expect(upload.status).toBe(200);
    const preview = await upload.json();
    expect(preview.projects[0]).toMatchObject({ id: project.id, action: 'overwrite' });
    expect((await req(`/api/backup/restore/${preview.session}`, 'DELETE')).status).toBe(204);
    expect((await req(`/api/backup/restore/${preview.session}/apply`, 'POST', { projectIds: [project.id] })).status).toBe(404);
  });

  it('rejects invalid requests with safe messages', async () => {
    expect((await req('/api/backup/restore/remote', 'POST', { name: '' })).status).toBe(400);
    expect((await req('/api/backup/restore/session/apply', 'POST', { projectIds: [] })).status).toBe(400);
    const junk = await app.request('/api/backup/restore/upload', { method: 'POST', headers: { authorization: 'Bearer rest-secret' }, body: 'not a backup' });
    expect(junk.status).toBe(400);
    expect((await junk.json()).error.message).toBe('不是有效的 TaskBoard 备份文件');
  });
});
