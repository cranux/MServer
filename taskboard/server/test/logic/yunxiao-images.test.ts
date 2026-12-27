import { describe, expect, it } from 'vitest';
import { extractImageRefs, toDraft, type YxWorkItem } from '../../src/logic/yunxiao.js';

const html = (inner: string) => JSON.stringify({ htmlValue: inner });
const wi = (over: Partial<YxWorkItem> = {}): YxWorkItem => ({
  id: 'w1', subject: '带图的任务', description: '', serialNumber: 'DEMO-25', statusStageId: '1',
  status: { name: '待处理' }, categoryId: 'Task', space: { id: 's1', name: 'Demo' }, customFieldValues: [], ...over,
});

describe('extractImageRefs', () => {
  it('抓出云效图片的 fileIdentifier', () => {
    const raw = html('<p><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=abc123"/></p><p><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=def456"></p>');
    expect(extractImageRefs(raw)).toEqual(['abc123', 'def456']);
  });
  it('去重且忽略非云效图片', () => {
    const raw = html('<img src="https://x/y.png"><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=abc"><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=abc">');
    expect(extractImageRefs(raw)).toEqual(['abc']);
  });
  it('没有图片时返回空数组', () => expect(extractImageRefs(html('<p>纯文字</p>'))).toEqual([]));
});

describe('toDraft 图片改写', () => {
  it('把云效图片地址换成本地地址', () => {
    const raw = html('<p>看图：</p><p><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=abc123" alt="截图"></p>');
    const d = toDraft(wi({ description: raw }), new Map([['abc123', { url: '/api/files/local1', name: '栏目调整.png' }]]));
    expect(d.note).toContain('/api/files/local1');
    expect(d.note).not.toContain('devops.aliyun.com');
    expect(d.note).toContain('栏目调整.png');
  });
  it('没拿到本地副本的图片就丢掉，不留死链', () => {
    const raw = html('<p><img src="https://devops.aliyun.com/projex/api/workitem/file/url?fileIdentifier=missing"></p><p>正文还在</p>');
    const d = toDraft(wi({ description: raw }), new Map());
    expect(d.note).not.toContain('devops.aliyun.com');
    expect(d.note).toContain('正文还在');
  });
});
