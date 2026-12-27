import { beforeEach, describe, expect, it } from 'vitest';
import { createServices } from '../../src/service/index.js';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { openDb } from '../../src/store/db.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import type { YunxiaoClient } from '../../src/integrations/yunxiao.js';
import type { YxAttachment, YxWorkItem } from '../../src/logic/yunxiao.js';

const wi = (id: string, subject: string, over: Partial<YxWorkItem> = {}): YxWorkItem => ({
  id, subject, description: '', serialNumber: `X-${id}`, statusStageId: '1', status: { name: '待处理' },
  categoryId: 'Task', space: { id: 'sp-Demo', name: 'Demo' }, customFieldValues: [], ...over,
});

type Fake = YunxiaoClient & {
  items: Record<string, YxWorkItem[]>;
  details: Record<string, Partial<YxWorkItem>>;
  files: Record<string, YxAttachment[]>;
  /** 记录每次下载，验证「只下一次」 */
  downloads: string[];
};

/** 可变的假客户端：测试里改 items / details / files 再同步一次，模拟云效侧的变化。 */
function fakeClient(items: Record<string, YxWorkItem[]>): Fake {
  const all = () => Object.values(items).flat();
  return {
    items,
    details: {},
    files: {},
    downloads: [],
    listProjects: async () => Object.keys(items).map(name => ({ id: `sp-${name}`, name })),
    searchWorkitems: async (spaceId: string) => (items[spaceId.replace('sp-', '')] ?? []).map(w => ({ ...w, description: '' })),
    getWorkitem: async (id: string) => ({ ...(all().find(w => w.id === id) ?? { id, subject: '' }), ...(client.details[id] ?? {}) }) as YxWorkItem,
    listAttachments: async (id: string) => client.files[id] ?? [],
    getFile: async (workitemId: string, fileId: string) => {
      const found = (client.files[workitemId] ?? []).find(f => f.fileId === fileId);
      // 单文件接口总会给一个新鲜地址
      return { fileId, fileName: `${fileId}.png`, suffix: 'png', size: 10, ...found, url: found?.url ?? `https://oss/${fileId}` };
    },
    download: async (url: string) => { client.downloads.push(url); return new Uint8Array([1, 2, 3]); },
  };
}

let client: Fake;
let s: ReturnType<typeof createServices>;
const projectId = () => s.projects.list().find(p => p.name === 'Demo')!.id;
const tasks = () => s.tasks.tree(projectId());

beforeEach(() => {
  client = fakeClient({ Demo: [wi('w1', '任务一'), wi('w2', '任务二', { statusStageId: '4' })] });
  s = createServices(openDb(':memory:'), { yunxiao: client, blobs: createBlobStore(mkdtempSync(join(tmpdir(), 'tb-files-'))) });
});

describe('YunxiaoService.sync', () => {
  it('只导入未完成的，写进同名项目', async () => {
    const [r] = await s.yunxiao!.sync(['Demo']);
    expect(r).toMatchObject({ project: 'Demo', created: 1, updated: 0, completed: 0 });
    expect(tasks().map(t => t.title)).toEqual(['任务一']);
    expect(tasks()[0]!.external_id).toBe('yunxiao:w1');
    expect(tasks()[0]!.source).toBe('ai');
    expect(tasks()[0]!.note).not.toMatch(/云效|X-w1/);
  });

  it('重复同步不重复建任务', async () => {
    await s.yunxiao!.sync(['Demo']);
    const [r] = await s.yunxiao!.sync(['Demo']);
    expect(r!.created).toBe(0);
    expect(tasks()).toHaveLength(1);
  });

  it('云效改了标题和优先级会同步过来', async () => {
    await s.yunxiao!.sync(['Demo']);
    client.items.Demo = [wi('w1', '任务一改名', { customFieldValues: [{ fieldId: 'priority', values: [{ displayValue: '高' }] }] })];
    const [r] = await s.yunxiao!.sync(['Demo']);
    expect(r!.updated).toBe(1);
    expect(tasks()[0]).toMatchObject({ title: '任务一改名', priority: 'high' });
  });

  it('云效侧完成后本地打勾', async () => {
    await s.yunxiao!.sync(['Demo']);
    client.items.Demo = [wi('w1', '任务一', { statusStageId: '4' })];
    const [r] = await s.yunxiao!.sync(['Demo']);
    expect(r!.completed).toBe(1);
    expect(tasks()[0]!.status).toBe('done');
    expect(tasks()[0]!.completed_at).not.toBeNull();
  });

  it('本地手写的任务不受同步影响', async () => {
    s.tasks.create({ project: 'Demo', title: '我自己加的', note: '', priority: 'medium', source: 'human' });
    await s.yunxiao!.sync(['Demo']);
    client.items.Demo = [];
    await s.yunxiao!.sync(['Demo']);
    const mine = tasks().find(t => t.title === '我自己加的')!;
    expect(mine.status).toBe('todo');
    expect(mine.external_id).toBeNull();
  });

  it('描述与附件写进备注（搜索接口不返回描述，要取详情）', async () => {
    client.details.w1 = { description: JSON.stringify({ htmlValue: '<p>先做 <span style="font-weight:bold">鉴权</span></p><ul><li>登录</li></ul>' }) };
    client.files.w1 = [{ fileId: 'f1', fileName: '设计稿.xmind', suffix: 'xmind', size: 144362 }];
    await s.yunxiao!.sync(['Demo']);
    const note = tasks()[0]!.note;
    expect(note).toContain('**鉴权**');
    expect(note).toMatch(/^- 登录$/m);
    expect(note).not.toContain('附件');            // 附件不重复写进正文
    expect(s.tasks.detail(tasks()[0]!.id).attachments.map(f => f.name)).toEqual(['设计稿.xmind']);
  });

  it('云效改了描述，下次同步会更新备注', async () => {
    await s.yunxiao!.sync(['Demo']);
    client.details.w1 = { description: JSON.stringify({ htmlValue: '<p>补充说明</p>' }) };
    const [r] = await s.yunxiao!.sync(['Demo']);
    expect(r!.updated).toBe(1);
    expect(tasks()[0]!.note).toContain('补充说明');
  });

  it('附件下载到本地，重复同步不重复下载', async () => {
    client.files.w1 = [{ fileId: 'f1', fileName: '设计稿.xmind', suffix: 'xmind', size: 1024, url: 'https://oss.example/signed' }];
    await s.yunxiao!.sync(['Demo']);
    const local = s.files.listByOwner(tasks()[0]!.external_id!);
    expect(local).toHaveLength(1);
    expect(local[0]).toMatchObject({ name: '设计稿.xmind', kind: 'attachment' });
    expect(s.tasks.findFile(local[0]!.id)).toBeDefined();
    expect(client.downloads).toHaveLength(1);
    await s.yunxiao!.sync(['Demo']);
    expect(client.downloads).toHaveLength(1);
  });

  it('正文插图下载到本地，备注指向本地地址', async () => {
    client.details.w1 = { description: JSON.stringify({ htmlValue: '<p>看图</p><p><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=img9"></p>' }) };
    await s.yunxiao!.sync(['Demo']);
    const note = tasks()[0]!.note;
    expect(note).not.toContain('devops.aliyun.com');
    const id = /\/api\/files\/([A-Za-z0-9_-]+)/.exec(note)?.[1];
    expect(id).toBeTruthy();
    const stored = s.files.get(id!)!;
    expect(stored).toMatchObject({ kind: 'image', source_key: 'img9' });
    expect(s.tasks.findFile(id!)?.path).toMatch(/\.png$/);   // 带扩展名，本机工具能直接打开
  });

  it('不传项目名时同步全部', async () => {
    const rs = await s.yunxiao!.sync();
    expect(rs.map(r => r.project)).toEqual(['Demo']);
  });

  it('未知项目名报错', async () => {
    await expect(s.yunxiao!.sync(['不存在'])).rejects.toThrow(/不存在/);
  });

  it('同步会发出变更事件', async () => {
    const seen: string[] = [];
    s.events.on(e => seen.push(e.project_id));
    await s.yunxiao!.sync(['Demo']);
    expect(seen).toContain(projectId());
  });
});

describe('文件下载失败时的处理', () => {
  it('取不到的图片不会在备注里留下死链', async () => {
    client.details.w1 = { description: JSON.stringify({ htmlValue: '<p>正文</p><p><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=gone"></p>' }) };
    client.getFile = async () => { throw new Error('403'); };
    await s.yunxiao!.sync(['Demo']);
    const note = tasks()[0]!.note;
    expect(note).toContain('正文');
    expect(note).not.toContain('/api/files/');
    expect(note).not.toContain('devops.aliyun.com');
  });
});

describe('force 重写', () => {
  it('人改过的备注默认不动，force 时一并重写', async () => {
    client.details.w1 = { description: JSON.stringify({ htmlValue: '<p>云效上的说明</p>' }) };
    await s.yunxiao!.sync(['Demo']);
    const id = tasks()[0]!.id;
    s.tasks.update(id, { note: '我自己改的分析' });

    expect((await s.yunxiao!.sync(['Demo']))[0]!.updated).toBe(0);
    expect(tasks()[0]!.note).toBe('我自己改的分析');

    expect((await s.yunxiao!.sync(['Demo'], { force: true }))[0]!.updated).toBe(1);
    expect(tasks()[0]!.note).toContain('云效上的说明');
  });
});

describe('YunxiaoService.listSpaces', () => {
  it('列出云效组织下全部项目名，供同步前挑选', async () => {
    client.items.促销 = [];
    expect(await s.yunxiao!.listSpaces()).toEqual(['Demo', '促销']);
  });
});
