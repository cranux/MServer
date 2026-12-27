import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { InMemoryTransport } from '@modelcontextprotocol/sdk/inMemory.js';
import { createMcpServer } from '../../src/mcp/server.js';
import { createServices } from '../../src/service/index.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb } from '../../src/store/db.js';

const PNG = Buffer.from('89504e470d0a1a0a0000000d49484452', 'hex');   // 只要字节，不需要是合法图
let s: ReturnType<typeof createServices>; let dir: string;
const connect = async (publicUrl?: string, dataDir?: string) => {
  const [ct, st] = InMemoryTransport.createLinkedPair();
  await createMcpServer(s, { publicUrl, dataDir }).connect(st);
  const c = new Client({ name: 't', version: '0' }); await c.connect(ct); return c;
};
type Block = { type: string; text?: string; data?: string; mimeType?: string };
const blocks = (r: Awaited<ReturnType<Client['callTool']>>) => r.content as Block[];

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'tb-mcp-files-'));
  s = createServices(openDb(':memory:'), { blobs: createBlobStore(join(dir, 'blobs')) });
});

describe('get_task file references', () => {
  it('本机模式：正文与附件给绝对路径', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const img = await s.tasks.attach(t!.id, { name: 'shot.png', bytes: PNG, kind: 'image' });
    await s.tasks.attach(t!.id, { name: 'doc.pdf', bytes: new Uint8Array([1]) });
    s.tasks.update(t!.id, { note: `看图 ![shot](${img.url})` });
    const c = await connect();
    const out = JSON.parse(blocks(await c.callTool({ name: 'get_task', arguments: { id: t!.id } }))[0]!.text!);
    expect(out.note).toContain(join(dir, 'blobs', `${img.id}.png`));
    expect(out.attachments[0].path).toBe(join(dir, 'blobs', `${out.attachments[0].id}.pdf`));
    expect(out.attachments[0].owner).toBeUndefined();
  });
  it('远程模式：给公网地址，不给路径', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const img = await s.tasks.attach(t!.id, { name: 'shot.png', bytes: PNG, kind: 'image' });
    await s.tasks.attach(t!.id, { name: 'doc.pdf', bytes: new Uint8Array([1]) });
    s.tasks.update(t!.id, { note: `看图 ![shot](${img.url})` });
    const c = await connect('https://tb.example.com');
    const out = JSON.parse(blocks(await c.callTool({ name: 'get_task', arguments: { id: t!.id } }))[0]!.text!);
    expect(out.note).toContain(`https://tb.example.com/api/files/${img.id}`);
    expect(out.attachments[0].url).toBe(`https://tb.example.com/api/files/${out.attachments[0].id}`);
    expect(out.attachments[0].path).toBeUndefined();
    const desc = (await c.listTools()).tools.find(x => x.name === 'get_task')!.description!;
    expect(desc).toContain('read_file');
  });
  it('AI 写回公网地址时存成相对地址', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const img = await s.tasks.attach(t!.id, { name: 'shot.png', bytes: PNG, kind: 'image' });
    const c = await connect('https://tb.example.com');
    await c.callTool({ name: 'update_task', arguments: { id: t!.id, note: `![x](https://tb.example.com/api/files/${img.id})` } });
    expect(s.tasks.detail(t!.id).note).toBe(`![x](/api/files/${img.id})`);
  });
});

describe('read_file', () => {
  it('图片 → image 块（接受 id / 地址）', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const img = await s.tasks.attach(t!.id, { name: 'shot.png', bytes: PNG, kind: 'image' });
    const c = await connect('https://tb.example.com');
    for (const file of [img.id, `https://tb.example.com/api/files/${img.id}`]) {
      const [b] = blocks(await c.callTool({ name: 'read_file', arguments: { file } }));
      expect(b!.type).toBe('image'); expect(b!.mimeType).toBe('image/png'); expect(b!.data).toBe(PNG.toString('base64'));
    }
  });
  it('文本 → text 块', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const f = await s.tasks.attach(t!.id, { name: 'notes.md', bytes: Buffer.from('# hi') });
    const c = await connect();
    expect(blocks(await c.callTool({ name: 'read_file', arguments: { file: f.id } }))[0]).toMatchObject({ type: 'text', text: '# hi' });
  });
  it('图片超 5MB 报错并给地址', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const f = await s.tasks.attach(t!.id, { name: 'big.png', bytes: new Uint8Array(5 * 1024 * 1024 + 1), kind: 'image' });
    const c = await connect('https://tb.example.com');
    const r = await c.callTool({ name: 'read_file', arguments: { file: f.id } });
    expect(r.isError).toBe(true);
    expect(blocks(r)[0]!.text).toContain('5 MB'); expect(blocks(r)[0]!.text).toContain(`https://tb.example.com/api/files/${f.id}`);
  });
  it('其他类型报错并给地址；未知 id 报错', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const f = await s.tasks.attach(t!.id, { name: 'a.zip', bytes: new Uint8Array([1]) });
    const c = await connect('https://tb.example.com');
    const r = await c.callTool({ name: 'read_file', arguments: { file: f.id } });
    expect(r.isError).toBe(true); expect(blocks(r)[0]!.text).toContain(`https://tb.example.com/api/files/${f.id}`);
    expect((await c.callTool({ name: 'read_file', arguments: { file: 'nope' } })).isError).toBe(true);
  });
});

describe('upload_file', () => {
  it('读服务器本机路径并挂到任务', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const src = join(dir, '截图.png'); writeFileSync(src, PNG);
    const c = await connect();
    const out = JSON.parse(blocks(await c.callTool({ name: 'upload_file', arguments: { task_id: t!.id, path: src, kind: 'image' } }))[0]!.text!);
    expect(out.name).toBe('截图.png'); expect(out.path).toMatch(/\.png$/);
    expect(s.tasks.detail(t!.id).images).toHaveLength(1);
  });
  it('路径不存在 → 明确错误', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const c = await connect();
    const r = await c.callTool({ name: 'upload_file', arguments: { task_id: t!.id, path: '/nope/x.png' } });
    expect(r.isError).toBe(true); expect(blocks(r)[0]!.text).toContain('/nope/x.png');
  });
  it('远程模式不提供 upload_file（MCP token 不能变成服务器文件读取权）', async () => {
    const c = await connect('https://tb.example.com');
    expect((await c.listTools()).tools.map(x => x.name)).not.toContain('upload_file');
  });
  it('data 目录下的文件（config.json / 库）拒绝挂载', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const home = join(dir, 'home'); mkdirSync(home); writeFileSync(join(home, 'config.json'), '{"token":"secret"}');
    const c = await connect(undefined, home);
    const r = await c.callTool({ name: 'upload_file', arguments: { task_id: t!.id, path: join(home, 'config.json') } });
    expect(r.isError).toBe(true); expect(blocks(r)[0]!.text).not.toContain('secret');
    expect(s.tasks.detail(t!.id).attachments).toEqual([]);
  });
  it('超过 50MB 的本机文件在读入前就拒绝', async () => {
    const [t] = s.tasks.createMany('demo', [{ title: 'a' }]);
    const src = join(dir, 'big.bin'); writeFileSync(src, new Uint8Array(50 * 1024 * 1024 + 1));
    const c = await connect();
    const r = await c.callTool({ name: 'upload_file', arguments: { task_id: t!.id, path: src } });
    expect(r.isError).toBe(true); expect(blocks(r)[0]!.text).toContain('50 MB');
  });
});
