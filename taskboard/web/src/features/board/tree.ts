import type { Status, Task, TaskTree } from '../../api/types';
import { STATUSES } from './glyph';

export interface Located {
  /** 命中的任务；子任务补齐空 children，父子两种情形对上层是同一个形状 */
  task: TaskTree;
  /** 命中的是子任务时它的父任务，根任务则为 null */
  parent: TaskTree | null;
  /** 在 siblings 中的下标（从 0 数） */
  index: number;
  siblings: Task[];
}

/** 在任务树里按 id 定位一条任务（根或子），连带它的父与兄弟位置。 */
export function locate(tree: TaskTree[], id: string): Located | null {
  for (const [index, root] of tree.entries()) {
    if (root.id === id) return { task: root, parent: null, index, siblings: tree };
    const i = root.children.findIndex(c => c.id === id);
    const child = root.children[i];
    if (child) return { task: { ...child, children: [] }, parent: root, index: i, siblings: root.children };
  }
  return null;
}

/** 按状态计数，进度轨与「x 完成 · y 进行中」都读它。 */
export function progress(tasks: Task[]): Record<Status, number> {
  const n = Object.fromEntries(STATUSES.map(s => [s, 0])) as Record<Status, number>;
  for (const t of tasks) n[t.status] += 1;
  return n;
}
