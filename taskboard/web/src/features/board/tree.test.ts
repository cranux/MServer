import { describe, expect, it } from 'vitest';
import type { Status, Task, TaskTree } from '../../api/types';
import { locate, progress } from './tree';

const task = (id: string, status: Status = 'todo', parent: string | null = null): Task => ({
  id, project_id: 'p', parent_id: parent, title: id, note: '', status, priority: 'medium', source: 'human',
  position: 0, created_at: '', updated_at: '', completed_at: null, external_id: null,
});
const root = (id: string, status: Status, children: Task[] = []): TaskTree => ({ ...task(id, status), children });

const c1 = task('c1', 'done', 'a');
const c2 = task('c2', 'doing', 'a');
const c3 = task('c3', 'todo', 'a');
const a = root('a', 'doing', [c1, c2, c3]);
const b = root('b', 'todo', [task('c4', 'todo', 'b')]);
const tree: TaskTree[] = [a, b];

describe('locate', () => {
  it('找根任务：无父、索引在根列表里、兄弟就是根列表', () => {
    expect(locate(tree, 'b')).toEqual({ task: b, parent: null, index: 1, siblings: tree });
  });

  it('找子任务：带上父任务、在兄弟中的索引、兄弟列表', () => {
    const found = locate(tree, 'c2');
    expect(found?.parent).toBe(a);
    expect(found?.index).toBe(1);
    expect(found?.siblings).toBe(a.children);
    expect(found?.task.id).toBe('c2');
  });

  it('子任务补齐空 children：一层到底，它不可能再有子任务', () => {
    expect(locate(tree, 'c2')?.task.children).toEqual([]);
  });

  it('在后面的根下面也找得到', () => {
    expect(locate(tree, 'c4')?.parent).toBe(b);
  });

  it('找不到就是 null', () => {
    expect(locate(tree, 'nope')).toBeNull();
    expect(locate([], 'a')).toBeNull();
  });
});

describe('progress', () => {
  it('按状态计数', () => {
    expect(progress(a.children)).toEqual({ todo: 1, doing: 1, done: 1 });
  });

  it('空列表三个零', () => {
    expect(progress([])).toEqual({ todo: 0, doing: 0, done: 0 });
  });
});
