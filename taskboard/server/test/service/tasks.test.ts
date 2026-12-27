import { existsSync, mkdtempSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb } from '../../src/store/db.js';
import { createServices } from '../../src/service/index.js';
import { AppError } from '../../src/service/errors.js';

let s: ReturnType<typeof createServices>;
beforeEach(() => { s = createServices(openDb(':memory:')); });
const add = (title: string, extra: Record<string, unknown> = {}) =>
  s.tasks.create({ project: 'demo', title, note: '', priority: 'medium', source: 'ai', ...extra });

describe('TaskService.create', () => {
  it('auto-creates the project by name', () => {
    const t = add('a');
    expect(s.projects.list().map(p => p.name)).toEqual(['demo']);
    expect(t.project_id).toBe(s.projects.list()[0]!.id);
  });
  it('emits changed with project_id', () => {
    const spy = vi.fn(); s.events.on(spy); const t = add('a');
    expect(spy).toHaveBeenCalledWith({ type: 'changed', project_id: t.project_id });
  });
  it('rejects unknown parent', () => {
    expect(() => add('c', { parent_id: 'nope' })).toThrow(AppError);
  });
  it('rejects parent from another project', () => {
    const other = s.tasks.create({ project: 'other', title: 'x', note: '', priority: 'medium', source: 'ai' });
    expect(() => add('c', { parent_id: other.id })).toThrowError(expect.objectContaining({ code: 'VALIDATION' }));
  });
  it('createMany keeps order', () => {
    const [a, b] = s.tasks.createMany('demo', [{ title: 'a' }, { title: 'b' }]);
    expect([a!.position, b!.position]).toEqual([0, 1]);
  });
});

describe('parent status rules', () => {
  it('child done -> parent derived (partial -> doing, all -> done with completed_at)', () => {
    const p = add('p'); const c1 = add('c1', { parent_id: p.id }); const c2 = add('c2', { parent_id: p.id });
    s.tasks.update(c1.id, { status: 'done' });
    expect(s.tasks.tree(p.project_id)[0]!.status).toBe('doing');
    s.tasks.update(c2.id, { status: 'done' });
    const parent = s.tasks.tree(p.project_id)[0]!;
    expect(parent.status).toBe('done'); expect(parent.completed_at).not.toBeNull();
  });
  it('parent -> done cascades to children', () => {
    const p = add('p'); add('c1', { parent_id: p.id });
    s.tasks.update(p.id, { status: 'done' });
    expect(s.tasks.tree(p.project_id)[0]!.children[0]!.status).toBe('done');
  });
  it('parent with children -> todo/doing is rejected with 409', () => {
    const p = add('p'); add('c1', { parent_id: p.id });
    expect(() => s.tasks.update(p.id, { status: 'doing' })).toThrowError(expect.objectContaining({ code: 'PARENT_STATUS_DERIVED', status: 409 }));
  });
  it('leaving done clears completed_at', () => {
    const t = add('t'); s.tasks.update(t.id, { status: 'done' });
    expect(s.tasks.update(t.id, { status: 'todo' }).completed_at).toBeNull();
  });
  it('removing a child recomputes the parent', () => {
    const p = add('p'); const c1 = add('c1', { parent_id: p.id }); const c2 = add('c2', { parent_id: p.id });
    s.tasks.update(c1.id, { status: 'done' });
    s.tasks.remove(c2.id);
    expect(s.tasks.tree(p.project_id)[0]!.status).toBe('done');
  });
  it('adding a subtask to a done parent reopens it', () => {
    const p = add('p'); s.tasks.update(p.id, { status: 'done' });
    add('c', { parent_id: p.id });
    expect(s.tasks.tree(p.project_id)[0]!.status).toBe('todo');
  });
});

describe('move', () => {
  it('reorders within siblings and changes status', () => {
    const a = add('a'); const b = add('b'); const c = add('c');
    s.tasks.move(c.id, { status: 'doing', before_id: a.id });
    const tree = s.tasks.tree(a.project_id);
    expect(tree.map(t => t.id)).toEqual([c.id, a.id, b.id]);
    expect(tree[0]!.status).toBe('doing');
  });
  it('unknown id -> 404', () => {
    expect(() => s.tasks.move('x', {})).toThrowError(expect.objectContaining({ status: 404 }));
  });
});

describe('ProjectService', () => {
  it('create duplicate -> VALIDATION 400', () => {
    s.projects.create('x');
    expect(() => s.projects.create('x')).toThrowError(expect.objectContaining({ code: 'VALIDATION' }));
  });
  it('get unknown -> 404', () => {
    expect(() => s.projects.get('nope')).toThrowError(expect.objectContaining({ status: 404 }));
  });
  it('remove emits and deletes', () => {
    const p = s.projects.create('x'); const spy = vi.fn(); s.events.on(spy);
    s.projects.remove(p.id);
    expect(s.projects.list()).toEqual([]); expect(spy).toHaveBeenCalled();
  });
});

describe('files on tasks', () => {
  let blobs: ReturnType<typeof createBlobStore>; let dir: string;
  beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), 'tb-files-'));
    blobs = createBlobStore(dir);
    s = createServices(openDb(':memory:'), { blobs });
  });
  const attach = (taskId: string, name = 'shot.png', kind: 'attachment' | 'image' = 'attachment') =>
    s.tasks.attach(taskId, { name, bytes: new Uint8Array([1, 2, 3]), kind });

  it('attach 落盘并出现在 detail 里（本地任务用自己的 id 作归属）', async () => {
    const t = add('a');
    const f = await attach(t.id, '需求.pdf');
    expect(f.url).toBe(`/api/files/${f.id}`); expect(f.size).toBe(3);
    expect(existsSync(blobs.path(f.id, 'pdf'))).toBe(true);
    expect(s.tasks.detail(t.id).attachments.map(x => x.name)).toEqual(['需求.pdf']);
    expect(s.files.get(f.id)?.owner).toBe(t.id);
  });
  it('kind=image 进 images 不进 attachments', async () => {
    const t = add('a'); await attach(t.id, 'x.png', 'image');
    expect(s.tasks.detail(t.id).images).toHaveLength(1);
    expect(s.tasks.detail(t.id).attachments).toHaveLength(0);
  });
  it('attach 发项目事件', async () => {
    const t = add('a'); const spy = vi.fn(); s.events.on(spy);
    await attach(t.id);
    expect(spy).toHaveBeenCalledWith({ type: 'changed', project_id: t.project_id });
  });
  it('detach 删行删盘；不属于该任务 → 404', async () => {
    const a = add('a'); const b = add('b');
    const f = await attach(a.id);
    expect(() => s.tasks.detach(b.id, f.id)).toThrowError(expect.objectContaining({ code: 'NOT_FOUND' }));
    s.tasks.detach(a.id, f.id);
    expect(s.files.get(f.id)).toBeUndefined();
    expect(blobs.exists(f.id, 'png')).toBe(false);
  });
  it('删任务连同子任务的文件一起回收', async () => {
    const p = add('p'); const c = add('c', { parent_id: p.id });
    const f1 = await attach(p.id); const f2 = await attach(c.id);
    s.tasks.remove(p.id);
    expect(s.files.get(f1.id)).toBeUndefined(); expect(s.files.get(f2.id)).toBeUndefined();
    expect(blobs.exists(f1.id, 'png')).toBe(false); expect(blobs.exists(f2.id, 'png')).toBe(false);
  });
  it('没有 blob 存储时 attach 报错而不是静默', async () => {
    s = createServices(openDb(':memory:'));
    const t = add('a');
    await expect(attach(t.id)).rejects.toThrowError(expect.objectContaining({ code: 'VALIDATION' }));
  });
  it('attach 超过 50MB → VALIDATION（上限在业务层，不只在 HTTP）', async () => {
    const t = add('a');
    await expect(s.tasks.attach(t.id, { name: 'big.bin', bytes: new Uint8Array(50 * 1024 * 1024 + 1) }))
      .rejects.toThrowError(expect.objectContaining({ code: 'VALIDATION' }));
    expect(s.tasks.detail(t.id).attachments).toEqual([]);
  });
  it('attach 写库失败时收回已落盘的 blob', async () => {
    const t = add('a');
    vi.spyOn(s.files, 'insert').mockImplementationOnce(() => { throw new Error('boom'); });
    await expect(attach(t.id)).rejects.toThrow('boom');
    expect(readdirSync(dir)).toEqual([]);
  });
  it('文件名以点结尾时 suffix 为 null，不是空串', async () => {
    const t = add('a');
    const f = await attach(t.id, 'weird.');
    expect(s.files.get(f.id)?.suffix).toBeNull();
  });
  it('删项目连同其任务的文件一起回收', async () => {
    const p = add('p'); const c = add('c', { parent_id: p.id });
    const f1 = await attach(p.id); const f2 = await attach(c.id);
    s.projects.remove(p.project_id);
    expect(s.files.get(f1.id)).toBeUndefined(); expect(s.files.get(f2.id)).toBeUndefined();
    expect(blobs.exists(f1.id, 'png')).toBe(false); expect(blobs.exists(f2.id, 'png')).toBe(false);
  });

  describe('readFile（给 AI 读内容的策略）', () => {
    it('图片 → image + mime + 字节；接受 id / 地址 / 路径', async () => {
      const t = add('a');
      const f = await s.tasks.attach(t.id, { name: 'shot.png', bytes: new Uint8Array([1, 2]), kind: 'image' });
      for (const ref of [f.id, `/api/files/${f.id}`, `https://tb.example.com/api/files/${f.id}`, blobs.path(f.id, 'png')]) {
        const out = s.tasks.readFile(ref);
        expect(out).toMatchObject({ id: f.id, name: 'shot.png', kind: 'image', mime: 'image/png' });
        expect([...out.bytes]).toEqual([1, 2]);
      }
    });
    it('文本 → text', async () => {
      const t = add('a');
      const f = await s.tasks.attach(t.id, { name: 'notes.md', bytes: Buffer.from('# hi') });
      expect(s.tasks.readFile(f.id)).toMatchObject({ kind: 'text', mime: 'text/markdown; charset=utf-8' });
    });
    it('其他类型 / 图片超 5MB / 文本超 1MB → VALIDATION；未知 → NOT_FOUND', async () => {
      const t = add('a');
      const zip = await s.tasks.attach(t.id, { name: 'a.zip', bytes: new Uint8Array([1]) });
      const big = await s.tasks.attach(t.id, { name: 'big.png', bytes: new Uint8Array(5 * 1024 * 1024 + 1), kind: 'image' });
      const log = await s.tasks.attach(t.id, { name: 'big.log', bytes: new Uint8Array(1024 * 1024 + 1) });
      for (const f of [zip, big, log]) expect(() => s.tasks.readFile(f.id)).toThrowError(expect.objectContaining({ code: 'VALIDATION' }));
      expect(() => s.tasks.readFile('V1StGXR8_Z5jdHi6B-myT')).toThrowError(expect.objectContaining({ code: 'NOT_FOUND' }));
      expect(() => s.tasks.readFile('nope')).toThrowError(expect.objectContaining({ code: 'NOT_FOUND' }));
    });
  });
});
