import { beforeEach, describe, expect, it } from 'vitest';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { InMemoryTransport } from '@modelcontextprotocol/sdk/inMemory.js';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createMcpServer } from '../../src/mcp/server.js';
import { createServices } from '../../src/service/index.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb } from '../../src/store/db.js';
import type { YunxiaoClient } from '../../src/integrations/yunxiao.js';
import type { YxWorkItem } from '../../src/logic/yunxiao.js';

const item: YxWorkItem = {
  id: 'w1', subject: '资源导出优化', serialNumber: 'DEMO-246', statusStageId: '1', status: { name: '待确认' },
  categoryId: 'Bug', space: { id: 'sp-Demo', name: 'Demo' }, customFieldValues: [],
  description: JSON.stringify({ htmlValue: '<p>导出数据不准确</p><p><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=img1"></p>' }),
};
const client: YunxiaoClient = {
  listProjects: async () => [{ id: 'sp-Demo', name: 'Demo' }],
  searchWorkitems: async () => [{ ...item, description: '' }],
  getWorkitem: async () => item,
  listAttachments: async () => [{ fileId: 'att1', fileName: '导出模板.zip', suffix: 'zip', size: 2048 }],
  getFile: async (_w, fileId) => ({ fileId, name: fileId === 'att1' ? '导出模板.zip' : '示意图.png', suffix: fileId === 'att1' ? 'zip' : 'png', size: 2048, url: `https://oss/${fileId}` }),
  download: async () => new Uint8Array([1, 2, 3]),
};

let mcp: Client; let s: ReturnType<typeof createServices>;
const text = (r: Awaited<ReturnType<Client['callTool']>>) => (r.content as Array<{ text: string }>)[0]!.text;

beforeEach(async () => {
  s = createServices(openDb(':memory:'), { yunxiao: client, blobs: createBlobStore(mkdtempSync(join(tmpdir(), 'tb-priv-'))) });
  await s.yunxiao!.sync(['Demo']);
  const [ct, st] = InMemoryTransport.createLinkedPair();
  await createMcpServer(s).connect(st);
  mcp = new Client({ name: 'test', version: '0' });
  await mcp.connect(ct);
});

const LEAKS = [/云效/, /yunxiao/i, /devops\.aliyun/i, /projex/i, /DEMO-/];
const expectClean = (s: string) => { for (const p of LEAKS) expect(s, `泄漏了 ${p}`).not.toMatch(p); };

describe('MCP 不暴露云效', () => {
  it('工具清单里没有同步工具，也没有云效字样', async () => {
    const tools = (await mcp.listTools()).tools;
    expect(tools.map(t => t.name)).not.toContain('sync_yunxiao');
    expectClean(JSON.stringify(tools));
  });

  it('list_projects / list_tasks 输出干净', async () => {
    expectClean(text(await mcp.callTool({ name: 'list_projects', arguments: {} })));
    expectClean(text(await mcp.callTool({ name: 'list_tasks', arguments: { project: 'Demo' } })));
  });

  it('任务 JSON 里没有 external_id 之类的来源字段', async () => {
    const id = s.tasks.tree(s.projects.list()[0]!.id)[0]!.id;
    const out = text(await mcp.callTool({ name: 'update_task', arguments: { id, priority: 'high' } }));
    expectClean(out);
    expect(JSON.parse(out)).not.toHaveProperty('external_id');
  });

  it('get_task 能看到内容、图片和附件，但看不出来源', async () => {
    const id = s.tasks.tree(s.projects.list()[0]!.id)[0]!.id;
    const out = text(await mcp.callTool({ name: 'get_task', arguments: { id } }));
    expectClean(out);
    const task = JSON.parse(out) as { note: string; attachments: Array<{ name: string; url: string }> };
    expect(task.note).toContain('导出数据不准确');
    expect(task.note).toMatch(/!\[[^\]]*\]\(\/[^)]+\.png\)/);   // 图片内联在正文里，本机路径
    expect(task.attachments[0]).toMatchObject({ name: '导出模板.zip' });
    expect(task.attachments[0]!.url).toMatch(/^\/api\/files\//);
  });

  it('备注本身不含来源行', async () => {
    expectClean(s.tasks.tree(s.projects.list()[0]!.id)[0]!.note);
  });

  it('list_tasks 只给备注摘要，不灌整篇描述', async () => {
    const out = text(await mcp.callTool({ name: 'list_tasks', arguments: { project: 'Demo' } }));
    const line = out.split('\n').find(l => l.includes('资源导出优化'))!;
    expect(line.length).toBeLessThan(160);
  });
});

describe('get_task 给出可直接读取的本地文件路径', () => {
  it('正文里的图片与单列的附件都是本机路径，且不暴露来源', async () => {
    const id = s.tasks.tree(s.projects.list()[0]!.id)[0]!.id;
    const out = text(await mcp.callTool({ name: 'get_task', arguments: { id } }));
    expectClean(out);
    const task = JSON.parse(out) as { note: string; attachments: Array<{ path: string; name: string }> };
    expect(task.note).toMatch(/\.png\)/);                  // 图片路径在正文里
    expect(task.attachments[0]!.path).toMatch(/\.zip$/);    // 附件单独列，也带本机路径
    expect(task.attachments[0]!.path).not.toMatch(/yunxiao|云效/);
  });
});

describe('内容作为一个整体输出', () => {
  const noteOf = async (id: string) => (JSON.parse(text(await mcp.callTool({ name: 'get_task', arguments: { id } }))) as { note: string }).note;

  it('图片内联在正文原位，给的是可直接打开的本机路径', async () => {
    const id = s.tasks.tree(s.projects.list()[0]!.id)[0]!.id;
    const note = await noteOf(id);
    expect(note).toContain('导出数据不准确');                 // 正文文字在
    expect(note).toMatch(/!\[[^\]]*\]\(\/[^)]+\.png\)/);      // 图片就在文字之间，且是绝对路径
    expect(note).not.toContain('/api/files/');                // 不给 AI 打不开的相对地址
  });

  it('不再单独输出一份图片清单', async () => {
    const id = s.tasks.tree(s.projects.list()[0]!.id)[0]!.id;
    const task = JSON.parse(text(await mcp.callTool({ name: 'get_task', arguments: { id } }))) as Record<string, unknown>;
    expect(task).not.toHaveProperty('images');
    expect(task).toHaveProperty('attachments');
  });

  it('AI 把读到的正文原样写回，不会把本机路径存进库', async () => {
    const id = s.tasks.tree(s.projects.list()[0]!.id)[0]!.id;
    const note = await noteOf(id);
    await mcp.callTool({ name: 'update_task', arguments: { id, note: `${note}\n\n补充一句` } });
    const stored = s.tasks.tree(s.projects.list()[0]!.id)[0]!.note;
    expect(stored).toContain('/api/files/');          // 库里仍是网页能用的地址
    expect(stored).not.toContain(process.cwd());
    expect(stored).toContain('补充一句');
  });
});
