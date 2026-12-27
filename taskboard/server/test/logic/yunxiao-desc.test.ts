import { describe, expect, it } from 'vitest';
import { descriptionToMarkdown, noteFingerprint, planSync, toDraft, type YxWorkItem } from '../../src/logic/yunxiao.js';
import type { Task } from '../../src/logic/types.js';

const wi = (over: Partial<YxWorkItem> = {}): YxWorkItem => ({
  id: 'w1', subject: '做一件事', description: '', serialNumber: 'DEMO-26', statusStageId: '1',
  status: { name: '待处理' }, categoryId: 'Task', space: { id: 's1', name: 'Demo' }, customFieldValues: [], ...over,
});

describe('descriptionToMarkdown', () => {
  it('解析云效的 {htmlValue} 包装并转成 Markdown', () => {
    const raw = JSON.stringify({ htmlValue: '<article><p><span style="font-weight:bold">标题</span></p><ul><li>第一点</li><li>第二点</li></ul></article>' });
    const md = descriptionToMarkdown(raw);
    expect(md).toContain('**标题**');
    expect(md).toMatch(/^- 第一点$/m);
    expect(md).toMatch(/^- 第二点$/m);
    expect(md).not.toContain('<');
  });
  it('修掉云效富文本里解析不了的强调标记', () => {
    const raw = (html: string) => descriptionToMarkdown(JSON.stringify({ htmlValue: html }));
    // 相邻两段加粗 → 合并
    expect(raw('<p><span style="font-weight:bold">1.1</span><span style="font-weight:bold">、标题</span></p>')).toBe('**1.1、标题**');
    // 只包住标点的加粗 → 去掉标记，保留标点
    expect(raw('<p>对钩<span style="font-weight:bold">（√）</span>：需要添加</p>')).toBe('对钩（√）：需要添加');
  });

  it('跨段落的加粗不留下落单的星号（每段成对）', () => {
    const md = descriptionToMarkdown(JSON.stringify({ htmlValue: '<p><span style="font-weight:bold">报表和诊断</span></p><p><span style="font-weight:bold">Demo 报表的逻辑</span></p>' }).replace('</span></p><p><span style="font-weight:bold">', '</p><p>'));
    for (const block of md.split(/\n{2,}/)) {
      expect((block.match(/\*\*/g) ?? []).length % 2, `落单的星号: ${block}`).toBe(0);
    }
    expect(md).toContain('报表和诊断');
    expect(md).toContain('Demo 报表的逻辑');
  });

  it('纯文本描述原样返回', () => expect(descriptionToMarkdown('就是一段话')).toBe('就是一段话'));
  it('空描述返回空串', () => {
    expect(descriptionToMarkdown('')).toBe('');
    expect(descriptionToMarkdown(null)).toBe('');
    expect(descriptionToMarkdown(JSON.stringify({ htmlValue: '<p><br></p>' }))).toBe('');
  });
});

describe('toDraft 带描述与附件', () => {
  it('备注只有描述本身：不写来源，也不重复列附件', () => {
    const d = toDraft(wi({ description: JSON.stringify({ htmlValue: '<p>要做的事情</p>' }) }));
    expect(d.note).toBe('要做的事情');
    expect(d.note).not.toMatch(/云效|DEMO|Demo|附件/);
  });
});

describe('planSync 备注同步', () => {
  const task = (over: Partial<Task> = {}): Task => ({
    id: 't1', project_id: 'p1', parent_id: null, title: '做一件事', note: '', status: 'todo', priority: 'medium',
    source: 'ai', position: 0, created_at: '', updated_at: '', completed_at: null, external_id: 'yunxiao:w1', note_hash: null, ...over,
  });
  const draft = toDraft(wi({ description: JSON.stringify({ htmlValue: '<p>新描述</p>' }) }), []);

  it('上次同步写的备注（指纹匹配）会被更新', () => {
    const old = '旧的同步内容';
    const plan = planSync([task({ note: old, note_hash: noteFingerprint(old) })], [draft]);
    expect(plan.update[0]!.patch.note).toContain('新描述');
  });
  it('空备注会被填上', () => {
    expect(planSync([task({ note: '' })], [draft]).update[0]!.patch.note).toContain('新描述');
  });
  it('人改过的备注不覆盖（指纹对不上）', () => {
    const plan = planSync([task({ note: '这是我自己写的分析', note_hash: noteFingerprint('同步写的原文') })], [draft]);
    expect(plan.update.find(u => 'note' in u.patch)).toBeUndefined();
  });
  it('备注一致时不产生更新', () => {
    expect(planSync([task({ note: draft.note })], [draft]).update).toHaveLength(0);
  });
});

describe('相邻两段加粗不会互相吃掉标记', () => {
  it('两段纯加粗文字各自保留', () => {
    const out = descriptionToMarkdown(JSON.stringify({ htmlValue:
      '<p><span style="font-weight:bold;font-size:14pt">第一句</span></p><p><span style="font-weight:bold;font-size:14pt">第二句</span></p>' }));
    expect(out).toBe('**第一句**\n\n**第二句**');
  });
});
