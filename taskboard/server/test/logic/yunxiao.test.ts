import { describe, expect, it } from 'vitest';
import { isOpen, planSync, toDraft, type YxWorkItem } from '../../src/logic/yunxiao.js';
import type { Task } from '../../src/logic/types.js';

const wi = (over: Partial<YxWorkItem> = {}): YxWorkItem => ({
  id: 'w1', subject: '做一件事', description: '', serialNumber: 'DEMO-26',
  statusStageId: '1', status: { name: '待处理' }, categoryId: 'Task',
  space: { id: 's1', name: 'Demo' }, customFieldValues: [], ...over,
});
const SYNCED_NOTE = toDraft(wi()).note;
const task = (over: Partial<Task> = {}): Task => ({
  id: 't1', project_id: 'p1', parent_id: null, title: '做一件事', note: SYNCED_NOTE, status: 'todo',
  priority: 'medium', source: 'ai', position: 0, created_at: '', updated_at: '', completed_at: null, note_hash: null,
  external_id: 'yunxiao:w1', ...over,
});

describe('isOpen', () => {
  it('待处理 / 待确认 / 开发中 是未完成', () => {
    expect(isOpen(wi({ statusStageId: '1' }))).toBe(true);
    expect(isOpen(wi({ statusStageId: '11' }))).toBe(true);
  });
  it('已修复 / 无效 / 已完成 算已结束', () => {
    expect(isOpen(wi({ statusStageId: '3' }))).toBe(false);
    expect(isOpen(wi({ statusStageId: '4' }))).toBe(false);
  });
  it('未知阶段按未完成处理', () => expect(isOpen(wi({ statusStageId: '99' }))).toBe(true));
});

describe('toDraft', () => {
  it('映射标题、外部 id、状态与优先级', () => {
    const d = toDraft(wi({ statusStageId: '11', customFieldValues: [{ fieldId: 'priority', values: [{ displayValue: '高' }] }] }));
    expect(d.external_id).toBe('yunxiao:w1');
    expect(d.title).toBe('做一件事');
    expect(d.status).toBe('doing');
    expect(d.priority).toBe('high');
  });
  it('待处理映射成待办，缺优先级时为中', () => {
    const d = toDraft(wi());
    expect(d.status).toBe('todo');
    expect(d.priority).toBe('medium');
  });
  it('备注只有描述，不带任何来源痕迹', () => {
    const d = toDraft(wi({ description: '<p>细节</p>' }));
    expect(d.note).toContain('细节');
    expect(d.note).not.toMatch(/云效|DEMO|Demo|yunxiao/i);
  });
  it('标题为空时用编号兜底', () => expect(toDraft(wi({ subject: '  ' })).title).toBe('DEMO-26'));
});

describe('planSync', () => {
  const drafts = [toDraft(wi()), toDraft(wi({ id: 'w2', subject: '第二件', serialNumber: 'DEMO-27' }))];
  it('没有本地任务时全部新建', () => {
    const plan = planSync([], drafts);
    expect(plan.create).toHaveLength(2);
    expect(plan.update).toHaveLength(0);
    expect(plan.complete).toHaveLength(0);
  });
  it('已存在的只更新变化字段，不覆盖备注', () => {
    const existing = [task({ title: '旧标题', note: '我自己写的', priority: 'low' })];
    const plan = planSync(existing, [drafts[0]!]);
    expect(plan.create).toHaveLength(0);
    expect(plan.update).toEqual([{ id: 't1', patch: { title: '做一件事', priority: 'medium' } }]);
  });
  it('字段一致时不产生更新', () => {
    expect(planSync([task()], [drafts[0]!]).update).toHaveLength(0);
  });
  it('云效侧已消失（完成/关闭）的标记完成', () => {
    const existing = [task({ id: 't9', external_id: 'yunxiao:gone' })];
    const plan = planSync(existing, [drafts[0]!]);
    expect(plan.complete).toEqual(['t9']);
    expect(plan.create).toHaveLength(1);
  });
  it('已完成的不再重复标记', () => {
    expect(planSync([task({ id: 't9', external_id: 'yunxiao:gone', status: 'done' })], []).complete).toEqual([]);
  });
  it('云效状态是权威：本地被改过也拉回来', () => {
    const existing = [task({ status: 'done' })];
    expect(planSync(existing, [drafts[0]!]).update).toEqual([{ id: 't1', patch: { status: 'todo' } }]);
  });
});
