import type { YxAttachment, YxWorkItem } from '../logic/yunxiao.js';

export interface YxProject { id: string; name: string }
export interface YunxiaoClient {
  listProjects(): Promise<YxProject[]>;
  /** 某个云效项目下的全部工作项（需求 / 任务 / 缺陷），已翻页。搜索接口不返回描述。 */
  searchWorkitems(spaceId: string): Promise<YxWorkItem[]>;
  /** 工作项详情，含富文本描述。 */
  getWorkitem(id: string): Promise<YxWorkItem>;
  /** 工作项附件元信息；`url` 是 10 秒过期的签名地址，用时现取。 */
  listAttachments(id: string): Promise<YxAttachment[]>;
  /** 工作项里的单个文件（正文插图也走这里）。 */
  getFile(workitemId: string, fileId: string): Promise<YxAttachment>;
  /** 按签名地址下载字节。 */
  download(url: string): Promise<Uint8Array>;
}
export interface YunxiaoOptions { token: string; org: string; domain?: string }

const CATEGORIES = ['Req', 'Task', 'Bug'] as const;
const PER_PAGE = 100;

/** 云效 OpenAPI 适配器：只做 HTTP，不含业务判断。 */
export function createYunxiaoClient({ token, org, domain = 'openapi-rdc.aliyuncs.com' }: YunxiaoOptions): YunxiaoClient {
  const base = `https://${domain}/oapi/v1/projex/organizations/${org}`;

  async function call<T>(path: string, init?: RequestInit): Promise<T> {
    const res = await fetch(base + path, {
      ...init,
      headers: { 'content-type': 'application/json', 'x-yunxiao-token': token, ...init?.headers },
    });
    const text = await res.text();
    if (!res.ok) throw new Error(`云效接口 ${path} 返回 ${res.status}：${text.slice(0, 200)}`);
    return JSON.parse(text) as T;
  }

  return {
    listProjects: () => call<YxProject[]>('/projects:search', { method: 'POST', body: JSON.stringify({ page: 1, perPage: 100 }) }),
    async searchWorkitems(spaceId) {
      const all: YxWorkItem[] = [];
      for (const category of CATEGORIES) {
        for (let page = 1; ; page++) {
          const body = JSON.stringify({ category, spaceId, spaceType: 'Project', page, perPage: PER_PAGE, orderBy: 'gmtCreate', sort: 'desc' });
          const items = await call<YxWorkItem[]>('/workitems:search', { method: 'POST', body });
          all.push(...items);
          if (items.length < PER_PAGE) break;
        }
      }
      return all;
    },
    getWorkitem: id => call<YxWorkItem>(`/workitems/${id}`),
    listAttachments: id => call<YxAttachment[]>(`/workitems/${id}/attachments`),
    getFile: (workitemId, fileId) => call<YxAttachment>(`/workitems/${workitemId}/files/${fileId}`),
    async download(url) {
      const res = await fetch(url);
      if (!res.ok) throw new Error(`下载文件失败：HTTP ${res.status}`);
      return new Uint8Array(await res.arrayBuffer());
    },
  };
}
