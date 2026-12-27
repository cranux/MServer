import { describe, expect, it } from 'vitest';
import type { Status, Task, TaskTree } from '../../api/types';
import { applyMove, cellId, colId, resolveDrop } from './dnd';

const task = (id: string, status: Status = 'todo', parent: string | null = null): Task => ({
  id, project_id: 'p', parent_id: parent, title: id, note: '', status, priority: 'medium', source: 'human',
  position: 0, created_at: '', updated_at: '', completed_at: null, external_id: null,
});
const root = (id: string, status: Status, children: Task[] = []): TaskTree => ({ ...task(id, status), children });

/** a 是有四个子任务的泳道，b 是另一条泳道，x / y / z 是未拆分任务 */
const kids = [task('c1', 'todo', 'a'), task('c2', 'todo', 'a'), task('c3', 'todo', 'a'), task('c4', 'doing', 'a')];
const a = root('a', 'doing', kids);
const b = root('b', 'todo', [task('c5', 'todo', 'b')]);
const tree: TaskTree[] = [a, b, root('x', 'todo'), root('y', 'todo'), root('z', 'done')];
const ids = (list: { id: string }[]) => list.map(t => t.id);

describe('resolveDrop · 投放区', () => {
  it('未拆分任务落到某一列：改状态、排到末尾', () => {
    expect(resolveDrop(tree, 'x', colId('done'))).toEqual({ status: 'done', before_id: null });
  });

  it('子任务落到自己泳道的格子：改状态、排到该格末尾', () => {
    expect(resolveDrop(tree, 'c1', cellId('a', 'doing'))).toEqual({ status: 'doing', before_id: null });
  });

  it('子任务落到别的泳道的格子：不成立', () => {
    expect(resolveDrop(tree, 'c1', cellId('b', 'doing'))).toBeNull();
  });

  it('子任务落到三列投放区：不成立（列只收未拆分任务）', () => {
    expect(resolveDrop(tree, 'c1', colId('doing'))).toBeNull();
  });

  it('有子任务的父任务落到某一列：不成立（状态由子任务推导）', () => {
    expect(resolveDrop(tree, 'a', colId('done'))).toBeNull();
  });

  it('未拆分任务落到泳道格子：不成立', () => {
    expect(resolveDrop(tree, 'x', cellId('a', 'todo'))).toBeNull();
  });
});

describe('resolveDrop · 落在另一条任务上', () => {
  it('同格向下拖：落在目标之后', () => {
    expect(resolveDrop(tree, 'c1', 'c2')).toEqual({ status: 'todo', before_id: 'c3' });
  });

  it('同格向上拖：落在目标之前', () => {
    expect(resolveDrop(tree, 'c3', 'c1')).toEqual({ status: 'todo', before_id: 'c1' });
  });

  it('拖到同一泳道另一格的兄弟上：跟着改成那一格的状态', () => {
    expect(resolveDrop(tree, 'c1', 'c4')).toEqual({ status: 'doing', before_id: 'c4' });
  });

  it('子任务落到别人家的子任务上：不成立', () => {
    expect(resolveDrop(tree, 'c1', 'c5')).toBeNull();
  });

  it('子任务落到根任务上：不成立', () => {
    expect(resolveDrop(tree, 'c1', 'x')).toBeNull();
  });

  it('根任务落到子任务上：不成立', () => {
    expect(resolveDrop(tree, 'x', 'c1')).toBeNull();
  });

  it('未拆分任务之间照旧排序、跨列改状态', () => {
    expect(resolveDrop(tree, 'x', 'y')).toEqual({ status: 'todo', before_id: null });
    expect(resolveDrop(tree, 'x', 'z')).toEqual({ status: 'done', before_id: 'z' });
  });

  it('有子任务的父任务只能在同状态里排序，换状态不成立', () => {
    expect(resolveDrop(tree, 'a', 'z')).toBeNull();
  });

  it('拖到自己 / 认不出的 id：不成立', () => {
    expect(resolveDrop(tree, 'c1', 'c1')).toBeNull();
    expect(resolveDrop(tree, 'nope', 'x')).toBeNull();
    expect(resolveDrop(tree, 'x', 'nope')).toBeNull();
  });
});

describe('applyMove', () => {
  it('子任务改状态并在同一个父下重排', () => {
    const next = applyMove(tree, 'c1', { status: 'doing', before_id: null });
    expect(ids(next[0]!.children)).toEqual(['c2', 'c3', 'c4', 'c1']);
    expect(next[0]!.children.at(-1)!.status).toBe('doing');
  });

  it('子任务插到指定的兄弟之前', () => {
    const next = applyMove(tree, 'c4', { status: 'todo', before_id: 'c2' });
    expect(ids(next[0]!.children)).toEqual(['c1', 'c4', 'c2', 'c3']);
  });

  it('不替服务端推导父任务的状态', () => {
    const next = applyMove(tree, 'c5', { status: 'done', before_id: null });
    expect(next[1]!.status).toBe('todo');
    expect(next[1]!.children[0]!.status).toBe('done');
  });

  it('根任务照旧：改状态 + 在根之间重排', () => {
    const next = applyMove(tree, 'x', { status: 'done', before_id: 'a' });
    expect(ids(next)).toEqual(['x', 'a', 'b', 'y', 'z']);
    expect(next[0]!.status).toBe('done');
  });

  it('认不出的 id：原样返回', () => {
    expect(applyMove(tree, 'nope', { status: 'done' })).toBe(tree);
  });

  it('不改动传进来的树', () => {
    applyMove(tree, 'c1', { status: 'doing', before_id: null });
    expect(ids(a.children)).toEqual(['c1', 'c2', 'c3', 'c4']);
  });
});
