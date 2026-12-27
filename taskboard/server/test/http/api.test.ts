import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Hono } from 'hono';
import { beforeEach, describe, expect, it } from 'vitest';
import { openDb } from '../../src/store/db.js';
import { createServices } from '../../src/service/index.js';
import { createApp } from '../../src/http/app.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import type { YunxiaoClient } from '../../src/integrations/yunxiao.js';

const TOKEN = 'secret';
let app: ReturnType<typeof createApp>; let services: ReturnType<typeof createServices>;
beforeEach(() => { services = createServices(openDb(':memory:')); app = createApp({ services, token: TOKEN }); });
const req = (path: string, init: RequestInit = {}, auth = true) =>
  app.request(path, { ...init, headers: { 'content-type': 'application/json', ...(auth ? { authorization: `Bearer ${TOKEN}` } : {}), ...(init.headers ?? {}) } });
const post = (path: string, body: unknown) => req(path, { method: 'POST', body: JSON.stringify(body) });

describe('auth', () => {
  it('401 without token', async () => expect((await req('/api/projects', {}, false)).status).toBe(401));
  it('401 with wrong token', async () => {
    const r = await app.request('/api/projects', { headers: { authorization: 'Bearer nope' } });
    expect(r.status).toBe(401);
  });
  it('accepts ?token= query (for EventSource)', async () => {
    expect((await app.request(`/api/projects?token=${TOKEN}`)).status).toBe(200);
    expect((await app.request('/api/projects?token=nope')).status).toBe(401);
  });
});

describe('projects & tasks', () => {
  it('full flow', async () => {
    const t = await (await post('/api/tasks', { project: 'demo', title: 'Build', priority: 'high' })).json();
    expect(t.status).toBe('todo'); expect(t.source).toBe('human');
    const projects = await (await req('/api/projects')).json();
    expect(projects[0].name).toBe('demo'); expect(projects[0].counts.todo).toBe(1);

    const c = await (await post('/api/tasks', { project: 'demo', title: 'sub', parent_id: t.id })).json();
    const u = await req(`/api/tasks/${c.id}`, { method: 'PATCH', body: JSON.stringify({ status: 'done' }) });
    expect(u.status).toBe(200);
    const tree = await (await req(`/api/projects/${t.project_id}/tasks`)).json();
    expect(tree[0].status).toBe('done'); expect(tree[0].children).toHaveLength(1);

    const conflict = await req(`/api/tasks/${t.id}`, { method: 'PATCH', body: JSON.stringify({ status: 'doing' }) });
    expect(conflict.status).toBe(409);
    expect((await conflict.json()).error.code).toBe('PARENT_STATUS_DERIVED');

    expect((await post(`/api/tasks/${t.id}/move`, { status: 'done', before_id: null })).status).toBe(204);
    expect((await req(`/api/tasks/${t.id}`, { method: 'DELETE' })).status).toBe(204);
    expect((await req(`/api/tasks/${t.id}`, { method: 'DELETE' })).status).toBe(404);
    expect((await req(`/api/projects/${t.project_id}`, { method: 'DELETE' })).status).toBe(204);
  });
  it('400 on validation error and on invalid JSON', async () => {
    const r = await post('/api/tasks', { project: 'demo' });
    expect(r.status).toBe(400); expect((await r.json()).error.code).toBe('VALIDATION');
    expect((await req('/api/tasks', { method: 'POST', body: '{oops' })).status).toBe(400);
  });
  it('POST /api/projects creates and rejects duplicates', async () => {
    expect((await post('/api/projects', { name: 'x' })).status).toBe(201);
    expect((await post('/api/projects', { name: 'x' })).status).toBe(400);
  });
  it('404 for unknown project tasks', async () => {
    expect((await req('/api/projects/nope/tasks')).status).toBe(404);
  });
});

describe('PATCH /api/projects/:id', () => {
  const rename = (id: string, name: string) => req(`/api/projects/${id}`, { method: 'PATCH', body: JSON.stringify({ name }) });
  const make = async (name: string) => (await (await post('/api/projects', { name })).json()) as { id: string };

  it('renames and reports the project as not external', async () => {
    const p = await make('旧名字');
    const r = await rename(p.id, '新名字');
    expect(r.status).toBe(200);
    expect(await r.json()).toMatchObject({ id: p.id, name: '新名字' });
    expect((await (await req('/api/projects')).json())[0]).toMatchObject({ name: '新名字', external: false });
  });
  it('accepts renaming a project to the name it already has', async () => {
    const p = await make('同名');
    expect((await rename(p.id, '同名')).status).toBe(200);
  });
  it('400 when another project already uses that name', async () => {
    await make('已占用');
    const p = await make('我的项目');
    const r = await rename(p.id, '已占用');
    expect(r.status).toBe(400);
    expect((await r.json()).error.code).toBe('VALIDATION');
  });
  it('400 on an empty name', async () => {
    const p = await make('有效');
    expect((await rename(p.id, '   ')).status).toBe(400);
  });
  it('404 for an unknown project', async () => {
    expect((await rename('nope', '随便')).status).toBe(404);
  });
  it('400 for a project synced from 云效, which is addressed by name', async () => {
    services.tasks.createMany('Demo', [{ title: '云效工作项', external_id: 'yunxiao:1' }]);
    const p = (await (await req('/api/projects')).json())[0] as { id: string; external: boolean };
    expect(p.external).toBe(true);
    const r = await rename(p.id, 'Demo 优化');
    expect(r.status).toBe(400);
    expect((await (await req('/api/projects')).json())[0].name).toBe('Demo');
  });
});

describe('integrations', () => {
  it('未配置云效时状态为 false，同步返回 400', async () => {
    expect(await (await req('/api/integrations')).json()).toEqual({ yunxiao: { configured: false, spaces: [] } });
    const r = await post('/api/integrations/yunxiao/sync', {});
    expect(r.status).toBe(400);
    expect((await r.json()).error.message).toContain('云效');
    expect((await req('/api/integrations/yunxiao/projects')).status).toBe(400);
  });

  it('列出云效项目名，供同步弹窗勾选', async () => {
    const yunxiao = { listProjects: async () => [{ id: 'sp-1', name: 'Demo' }, { id: 'sp-2', name: '促销' }] } as unknown as YunxiaoClient;
    services = createServices(openDb(':memory:'), { yunxiao, blobs: createBlobStore(mkdtempSync(join(tmpdir(), 'tb-files-'))) });
    app = createApp({ services, token: TOKEN });
    const r = await req('/api/integrations/yunxiao/projects');
    expect(r.status).toBe(200);
    expect(await r.json()).toEqual(['Demo', '促销']);
  });
});

describe('events', () => {
  it('streams changed events as SSE', async () => {
    const res = await req('/api/events');
    expect(res.headers.get('content-type')).toContain('text/event-stream');
    const reader = res.body!.getReader();
    await post('/api/tasks', { project: 'demo', title: 'x' });
    let buf = '';
    for (let i = 0; i < 5 && !buf.includes('"type":"changed"'); i++) {
      const { value } = await reader.read();
      buf += new TextDecoder().decode(value);
    }
    expect(buf).toContain('"type":"changed"');
    await reader.cancel();
  });
});

describe('两把 token 各管一段', () => {
  const MCP_TOKEN = 'mcp-secret';
  const twoTokenApp = () => {
    const services = createServices(openDb(':memory:'));
    const mcp = new Hono();
    mcp.all('/', c => c.json({ ok: true }));
    return createApp({ services, token: TOKEN, mcpToken: MCP_TOKEN, mcp });
  };
  const hit = (path: string, token: string) => twoTokenApp().request(path, { method: 'POST', headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' }, body: '{}' });

  it('MCP token 打不开 REST', async () => {
    expect((await hit('/api/tasks', MCP_TOKEN)).status).toBe(401);
    expect((await twoTokenApp().request('/api/projects', { headers: { authorization: `Bearer ${MCP_TOKEN}` } })).status).toBe(401);
  });
  it('网页 token 打不开 MCP', async () => {
    expect((await hit('/mcp', TOKEN)).status).toBe(401);
  });
  it('各用各的都通', async () => {
    expect((await hit('/mcp', MCP_TOKEN)).status).toBe(200);
    expect((await twoTokenApp().request('/api/projects', { headers: { authorization: `Bearer ${TOKEN}` } })).status).toBe(200);
  });
});

describe('task files', () => {
  beforeEach(() => {
    const blobs = createBlobStore(mkdtempSync(join(tmpdir(), 'tb-http-files-')));
    app = createApp({ services: createServices(openDb(':memory:'), { blobs }), token: TOKEN });
  });
  const upload = (taskId: string, name: string, bytes: Uint8Array, kind?: string, auth = true) => {
    const fd = new FormData();
    fd.append('file', new Blob([bytes]), name);
    if (kind) fd.append('kind', kind);
    return app.request(`/api/tasks/${taskId}/files`, { method: 'POST', body: fd, headers: auth ? { authorization: `Bearer ${TOKEN}` } : {} });
  };

  it('upload → list → delete', async () => {
    const t = await (await post('/api/tasks', { project: 'demo', title: 'a' })).json();
    const r = await upload(t.id, '方案.pdf', new Uint8Array([1, 2, 3]));
    expect(r.status).toBe(201);
    const f = await r.json();
    expect(f).toMatchObject({ name: '方案.pdf', size: 3, url: `/api/files/${f.id}` });
    expect(f.path).toBeUndefined();

    const list = await (await req(`/api/tasks/${t.id}/files`)).json();
    expect(list.map((x: { id: string }) => x.id)).toEqual([f.id]);
    expect((await app.request(`/api/files/${f.id}`)).status).toBe(200);

    expect((await req(`/api/tasks/${t.id}/files/${f.id}`, { method: 'DELETE' })).status).toBe(204);
    expect(await (await req(`/api/tasks/${t.id}/files`)).json()).toEqual([]);
    expect((await req(`/api/tasks/${t.id}/files/${f.id}`, { method: 'DELETE' })).status).toBe(404);
  });
  it('kind=image 不进附件列表', async () => {
    const t = await (await post('/api/tasks', { project: 'demo', title: 'a' })).json();
    expect((await upload(t.id, 'x.png', new Uint8Array([1]), 'image')).status).toBe(201);
    expect(await (await req(`/api/tasks/${t.id}/files`)).json()).toEqual([]);
  });
  it('401 without token, 400 without file field, 404 unknown task', async () => {
    const t = await (await post('/api/tasks', { project: 'demo', title: 'a' })).json();
    expect((await upload(t.id, 'x.txt', new Uint8Array([1]), undefined, false)).status).toBe(401);
    const fd = new FormData(); fd.append('kind', 'image');
    expect((await app.request(`/api/tasks/${t.id}/files`, { method: 'POST', body: fd, headers: { authorization: `Bearer ${TOKEN}` } })).status).toBe(400);
    expect((await upload('nope', 'x.txt', new Uint8Array([1]))).status).toBe(404);
  });
  it('kind 不是 attachment|image → 400', async () => {
    const t = await (await post('/api/tasks', { project: 'demo', title: 'a' })).json();
    expect((await upload(t.id, 'x.txt', new Uint8Array([1]), 'thumbnail')).status).toBe(400);
  });
  it('413 over 50MB', async () => {
    const t = await (await post('/api/tasks', { project: 'demo', title: 'a' })).json();
    const r = await upload(t.id, 'big.bin', new Uint8Array(50 * 1024 * 1024 + 1));
    expect(r.status).toBe(413);
    expect((await r.json()).error.code).toBe('PAYLOAD_TOO_LARGE');
  });
});
