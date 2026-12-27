import { describe, expect, it } from 'vitest';
import type { RestorePlanItem } from '../../api/types';
import { defaultRestoreSelection, planBadge, restoreSummary } from './restore';

const item = (id: string, extra: Partial<RestorePlanItem> = {}): RestorePlanItem => ({ id, name: id, finalName: id, action: 'create', tasks: 1, files: 0, ...extra });

describe('restore preview helpers', () => {
  it('selects every restorable project by default', () => {
    expect(defaultRestoreSelection([item('a'), item('b', { blocked: '无法恢复：…' }), item('c', { action: 'overwrite' })])).toEqual(['a', 'c']);
  });

  it('labels each project with what will happen to it', () => {
    expect(planBadge(item('a'))).toEqual({ text: '新建', tone: 'new' });
    expect(planBadge(item('a', { finalName: 'a（恢复）' }))).toEqual({ text: '新建为「a（恢复）」', tone: 'new' });
    expect(planBadge(item('a', { action: 'overwrite' }))).toEqual({ text: '覆盖现有项目', tone: 'warn' });
    expect(planBadge(item('a', { action: 'overwrite', blocked: '无法恢复：x' }))).toEqual({ text: '无法恢复', tone: 'blocked' });
  });

  it('spells out the consequence on the confirm button and warns before overwriting', () => {
    const projects = [item('a'), item('b', { action: 'overwrite' }), item('c', { action: 'overwrite' })];
    expect(restoreSummary(projects, [])).toEqual({ count: 0, label: '选择要恢复的项目', warning: null });
    expect(restoreSummary(projects, ['a'])).toEqual({ count: 1, label: '恢复 1 个项目', warning: null });
    expect(restoreSummary(projects, ['a', 'b', 'c'])).toEqual({ count: 3, label: '覆盖并恢复 3 个项目', warning: '2 个现有项目会回到备份时的状态，之后的改动会丢失。' });
    expect(restoreSummary(projects, ['missing'])).toMatchObject({ count: 0 });
  });
});
