import { describe, expect, it } from 'vitest';
import { descriptionToMarkdown, scrubSourceLinks } from '../../src/logic/yunxiao.js';

const md = (html: string) => descriptionToMarkdown(JSON.stringify({ htmlValue: html }));

describe('scrubSourceLinks', () => {
  it('去掉云效控制台链接，保留文字', () => {
    expect(scrubSourceLinks('见 [这个需求](https://devops.aliyun.com/projex/workitem/abc123) 的说明'))
      .toBe('见 这个需求 的说明');
  });
  it('去掉裸露的云效地址', () => {
    const out = scrubSourceLinks('登录 https://devops.aliyun.com/projex/project/abc12345 看详情');
    expect(out).not.toContain('devops.aliyun.com');
    expect(out).toContain('看详情');
  });
  it('去掉云效对象存储与接口地址', () => {
    expect(scrubSourceLinks('https://aone-common-cloud.oss-cn-hangzhou.aliyuncs.com/x/y.png?Expires=1')).not.toContain('aliyuncs');
    expect(scrubSourceLinks('https://openapi-rdc.aliyuncs.com/oapi/v1/projex/x')).not.toContain('openapi-rdc');
    expect(scrubSourceLinks('[图](https://x.test/file/url?fileIdentifier=abc)')).toBe('图');
  });
  it('用户自己的链接与本地文件不动', () => {
    expect(scrubSourceLinks('官网 [示例](http://www.example.com)')).toBe('官网 [示例](http://www.example.com)');
    expect(scrubSourceLinks('![图](/api/files/abc123)')).toBe('![图](/api/files/abc123)');
    expect(scrubSourceLinks('阿里云文档 https://help.aliyun.com/zh/ecs 可参考')).toContain('help.aliyun.com');
  });
});

describe('描述转换时就把来源链接摘掉', () => {
  it('<a> 指向云效时只留文字', () => {
    const out = md('<p>参考<a href="https://devops.aliyun.com/projex/workitem/x">DEMO-1 的方案</a></p>');
    expect(out).toContain('DEMO-1 的方案');
    expect(out).not.toContain('devops.aliyun.com');
    expect(out).not.toContain('](');
  });
  it('普通链接照常转成 Markdown', () => {
    expect(md('<p><a href="http://www.example.com">示例官网</a></p>')).toBe('[示例官网](http://www.example.com)');
  });
});

describe('纯文本描述同样过滤', () => {
  it('不是 HTML 的描述里的云效地址也会被摘掉', () => {
    const out = descriptionToMarkdown('详见 https://devops.aliyun.com/projex/workitem/abc 的记录');
    expect(out).not.toContain('devops.aliyun.com');
    expect(out).toContain('的记录');
  });
});
