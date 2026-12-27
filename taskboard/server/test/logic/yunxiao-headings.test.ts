import { describe, expect, it } from 'vitest';
import { descriptionToMarkdown } from '../../src/logic/yunxiao.js';

const md = (html: string) => descriptionToMarkdown(JSON.stringify({ htmlValue: html }));
const span = (text: string, style: string) => `<p><span style="${style}">${text}</span></p>`;

describe('云效用行内样式假装标题，要还原成真标题', () => {
  it('比正文大的加粗段落变成二级标题', () => {
    const html = span('第一部分：导出数据不准确', 'font-weight:bold;font-size:16pt')
      + '<p><span style="font-size:12pt">正文一段</span></p>'
      + span('第二部分：新增字段', 'font-weight:bold;font-size:16pt')
      + '<p><span style="font-size:12pt">正文二段</span></p>';
    const out = md(html);
    expect(out).toMatch(/^## 第一部分：导出数据不准确$/m);
    expect(out).toMatch(/^## 第二部分：新增字段$/m);
    expect(out).toMatch(/^正文一段$/m);
  });

  it('两级字号 → 两级标题', () => {
    const out = md(span('大标题', 'font-weight:bold;font-size:18pt') + span('小标题', 'font-weight:bold;font-size:14pt')
      + '<p><span style="font-size:12pt">正文</span></p><p><span style="font-size:12pt">再一段正文</span></p>');
    expect(out).toMatch(/^## 大标题$/m);
    expect(out).toMatch(/^### 小标题$/m);
  });

  it('通篇只有一种字号时不乱升标题', () => {
    const out = md(span('第一句', 'font-weight:bold;font-size:14pt') + span('第二句', 'font-weight:bold;font-size:14pt'));
    expect(out).not.toMatch(/^#/m);
    expect(out).toContain('**第一句**');
  });

  it('长段落即使字号大也不当标题', () => {
    const long = '这是一段很长的说明文字'.repeat(6);
    expect(md(span(long, 'font-weight:bold;font-size:16pt') + '<p><span style="font-size:12pt">正文</span></p>')).not.toMatch(/^#/m);
  });

  it('保留黄色高亮', () => {
    const out = md('<p><span style="background-color:#FCC102">要注意这里</span>其余正文</p>');
    expect(out).toContain('<mark>要注意这里</mark>');
  });

  it('白色 / 透明背景不算高亮', () => {
    const out = md('<p><span style="background-color:#FFFFFF">普通文字</span></p>');
    expect(out).not.toContain('<mark>');
    expect(out).toContain('普通文字');
  });
});

describe('只有标题带字号、正文裸段落的文档', () => {
  it('带字号的那几行升为标题', () => {
    const html = '<p><span style="font-weight:bold;background-color:#FCC102;font-size:16pt">第一部分：导出数据不准确</span></p>'
      + '<p><span></span>说明文字一段</p>'
      + '<p><span style="font-weight:bold;background-color:#FEFF00;font-size:16pt">第二部分：新增字段</span></p>'
      + '<p>说明文字二段</p>';
    const out = md(html);
    expect(out).toMatch(/^## 第一部分：导出数据不准确$/m);
    expect(out).toMatch(/^## 第二部分：新增字段$/m);
    expect(out).toContain('说明文字一段');
    expect(out).not.toContain('<mark>第一部分');   // 标题里不再留高亮标记
  });
});

describe('句子不该当标题', () => {
  const doc = (...bodies: string[]) => md(bodies.join('') + '<p>普通正文一段</p>');
  const big = (t: string) => `<p><span style="font-weight:bold;font-size:16pt">${t}</span></p>`;

  it('以句号结尾的不升标题', () => {
    const out = doc(big('①增加缺少的字段信息。'), big('关于招商'));
    expect(out).not.toMatch(/^## ①增加缺少的字段信息。$/m);
    expect(out).toContain('**①增加缺少的字段信息。**');
    expect(out).toMatch(/^## 关于招商$/m);
  });

  it('句中带句号的整段说明也不升标题', () => {
    const out = doc(big('②暂时隐藏用不上的字段信息。主要是这2个方向的调整。'));
    expect(out).not.toMatch(/^##/m);
  });

  it('问号感叹号结尾同样不升', () => {
    const out = doc(big('这个字段还需要吗？'), big('注意！'));
    expect(out).not.toMatch(/^##/m);
  });

  it('带括号注解的短标题仍然升', () => {
    expect(doc(big('Demo报表的逻辑(根据数据调整)'))).toMatch(/^## Demo报表的逻辑\(根据数据调整\)$/m);
  });
});

describe('相邻高亮合并', () => {
  it('紧挨着的两段高亮合成一段', () => {
    const out = md('<p><span style="background-color:#FCC102">创作方向：共21个</span><span style="background-color:#FCC102">：</span></p>');
    expect(out).toBe('<mark>创作方向：共21个：</mark>');
  });
});
