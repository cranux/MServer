import { beforeEach, describe, expect, it } from 'vitest';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { InMemoryTransport } from '@modelcontextprotocol/sdk/inMemory.js';
import { openDb } from '../../src/store/db.js';
import { createServices } from '../../src/service/index.js';
import { createMcpServer } from '../../src/mcp/server.js';

let client: Client; let s: ReturnType<typeof createServices>;
beforeEach(async () => {
  s = createServices(openDb(':memory:'));
  const [ct, st] = InMemoryTransport.createLinkedPair();
  await createMcpServer(s).connect(st);
  client = new Client({ name: 'test', version: '0' });
  await client.connect(ct);
});
const text = (r: Awaited<ReturnType<Client['callTool']>>) => (r.content as Array<{ type: string; text: string }>)[0]!.text;

describe('mcp tools', () => {
  it('exposes the task tools', async () => {
    const names = (await client.listTools()).tools.map(t => t.name).sort();
    expect(names).toEqual(['complete_task', 'create_tasks', 'delete_task', 'get_task', 'list_projects', 'list_tasks', 'read_file', 'search_tasks', 'update_task', 'upload_file']);
  });
  it('create_tasks marks source=ai and auto-creates project', async () => {
    const r = await client.callTool({ name: 'create_tasks', arguments: { project: 'demo', tasks: [{ title: 'a' }, { title: 'b', priority: 'high' }] } });
    const created = JSON.parse(text(r)) as Array<{ id: string; source: string }>;
    expect(created).toHaveLength(2); expect(created[0]!.source).toBe('ai');
    expect(s.projects.list()[0]!.name).toBe('demo');
  });
  it('complete_task sets done and list_tasks renders text', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'x' }]);
    await client.callTool({ name: 'complete_task', arguments: { id: t!.id } });
    const out = text(await client.callTool({ name: 'list_tasks', arguments: { project: 'demo' } }));
    expect(out).toContain('## done (1)'); expect(out).toContain(`[x] ${t!.id}`);
  });
  it('list_tasks does not conjure the project it was asked about', async () => {
    s.tasks.createMany('新名字', [{ title: 'x' }]);
    const out = text(await client.callTool({ name: 'list_tasks', arguments: { project: '旧名字' } }));
    expect(out).toContain('"旧名字"');
    expect(out).toContain('"新名字"');
    expect(s.projects.list().map(p => p.name)).toEqual(['新名字']);
  });
  it('list_tasks on an empty board says so instead of creating one', async () => {
    const out = text(await client.callTool({ name: 'list_tasks', arguments: { project: '随便' } }));
    expect(out).toContain('no projects yet');
    expect(s.projects.list()).toHaveLength(0);
  });
  it('list_tasks filters by status', async () => {
    s.tasks.createMany('demo', [{ title: 'x' }]);
    const out = text(await client.callTool({ name: 'list_tasks', arguments: { project: 'demo', status: 'done' } }));
    expect(out).not.toContain('x');
  });
  it('list_tasks filters by priority and drops subtasks with top_level_only', async () => {
    const [parent] = s.tasks.createMany('demo', [{ title: 'HighParent', priority: 'high' }]);
    s.tasks.createMany('demo', [{ title: 'LowChild', parent_id: parent!.id, priority: 'low' }]);
    s.tasks.createMany('demo', [{ title: 'LowTop', priority: 'low' }]);
    const high = text(await client.callTool({ name: 'list_tasks', arguments: { project: 'demo', priority: 'high' } }));
    expect(high).toContain('HighParent');
    // 过滤打在顶层任务上：HighParent 是 high，所以它整条（含 low 的子任务）不会出现在 low 的结果里
    const low = text(await client.callTool({ name: 'list_tasks', arguments: { project: 'demo', priority: 'low' } }));
    expect(low).toContain('LowTop'); expect(low).not.toContain('HighParent');
    const top = text(await client.callTool({ name: 'list_tasks', arguments: { project: 'demo', top_level_only: true } }));
    expect(top).toContain('HighParent'); expect(top).not.toContain('LowChild');
  });
  it('list_tasks truncates at limit and says how many are left', async () => {
    s.tasks.createMany('demo', [{ title: 'a' }, { title: 'b' }, { title: 'c' }]);
    const out = text(await client.callTool({ name: 'list_tasks', arguments: { project: 'demo', limit: 2 } }));
    expect(out).toContain('1 more top-level task(s) in "demo"');
    const all = text(await client.callTool({ name: 'list_tasks', arguments: { project: 'demo' } }));
    expect(all).not.toContain('more top-level task(s)');
  });
  it('search_tasks finds by title and note across projects, marking subtasks', async () => {
    const [parent] = s.tasks.createMany('alpha', [{ title: 'OIDC 单点登录' }]);
    s.tasks.createMany('alpha', [{ title: '跳出率采集', parent_id: parent!.id }]);
    s.tasks.createMany('beta', [{ title: '无关', note: '参考 oidc 的实现' }]);
    const out = text(await client.callTool({ name: 'search_tasks', arguments: { query: 'oidc' } }));
    expect(out).toContain('## alpha'); expect(out).toContain('## beta');
    expect(out).toContain('OIDC 单点登录');
    const scoped = text(await client.callTool({ name: 'search_tasks', arguments: { query: 'oidc', project: 'beta' } }));
    expect(scoped).toContain('## beta'); expect(scoped).not.toContain('## alpha');
    const sub = text(await client.callTool({ name: 'search_tasks', arguments: { query: '跳出率' } }));
    expect(sub).toContain('↳'); expect(sub).toContain('← OIDC 单点登录');
  });
  it('search_tasks finds subtasks whose parent does not match, and escapes LIKE wildcards', async () => {
    const [parent] = s.tasks.createMany('alpha', [{ title: 'parent' }]);
    s.tasks.createMany('alpha', [{ title: 'needle', parent_id: parent!.id }]);
    expect(text(await client.callTool({ name: 'search_tasks', arguments: { query: 'needle' } }))).toContain('↳');
    expect(text(await client.callTool({ name: 'search_tasks', arguments: { query: '%' } }))).toBe('(no matches)');
    expect(text(await client.callTool({ name: 'search_tasks', arguments: { query: 'needle', project: 'nope' } }))).toBe('(no matches)');
  });
  it('search_tasks puts in-progress first and is case-insensitive', async () => {
    const [, done, doing] = s.tasks.createMany('alpha', [{ title: 'OIDC 提示词' }, { title: 'oidc 收尾' }, { title: 'oidc 进行中' }]);
    s.tasks.update(done!.id, { status: 'done' });
    s.tasks.update(doing!.id, { status: 'doing' });
    const out = text(await client.callTool({ name: 'search_tasks', arguments: { query: 'OIDC' } }));
    const order = ['oidc 进行中', 'OIDC 提示词', 'oidc 收尾'].map(t => out.indexOf(t));
    expect(order.every(i => i > -1)).toBe(true);
    expect(order[0]).toBeLessThan(order[1]);   // 进行中排在待办前
    expect(order[1]).toBeLessThan(order[2]);   // 待办排在完成前
  });
  it('search_tasks does not create the project it was asked about', async () => {
    await client.callTool({ name: 'search_tasks', arguments: { query: 'x', project: 'ghost' } });
    expect(s.projects.list()).toEqual([]);
  });
  it('errors come back as isError with the message', async () => {
    const r = await client.callTool({ name: 'update_task', arguments: { id: 'nope', title: 'y' } });
    expect(r.isError).toBe(true); expect(text(r)).toContain('not found');
  });
  it('list_projects and delete_task', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'x' }]);
    expect(text(await client.callTool({ name: 'list_projects', arguments: {} }))).toContain('demo');
    await client.callTool({ name: 'delete_task', arguments: { id: t!.id } });
    expect(s.tasks.tree(t!.project_id)).toEqual([]);
  });
});
