import type { MoveInput } from '../../api/client';
import type { Status, Task, TaskTree } from '../../api/types';
import { locate } from './tree';

/** 未拆分任务的三列投放区。 */
export const colId = (s: Status) => `col:${s}`;
/** 泳道里的一格投放区：父任务 + 状态唯一确定一格。 */
export const cellId = (parentId: string, s: Status) => `cell:${parentId}:${s}`;

/** 把 dnd-kit 的 (active, over) 换算成服务端 move 参数；放不得的组合返回 null。 */
export function resolveDrop(tree: TaskTree[], activeId: string, overId: string): MoveInput | null {
  const from = locate(tree, activeId);
  if (!from || activeId === overId) return null;

  // 空白投放区：三列只收未拆分任务，泳道格子只收这条泳道自己的子任务
  const [kind, one, two] = overId.split(':');
  if (kind === 'col') return !from.parent && from.task.children.length === 0 ? { status: one as Status, before_id: null } : null;
  if (kind === 'cell') return from.parent?.id === one ? { status: two as Status, before_id: null } : null;

  // 落在另一条任务上：只在同一个父下排序，跨泳道 / 跨层都不成立
  const to = locate(tree, overId);
  if (!to || (from.parent?.id ?? null) !== (to.parent?.id ?? null)) return null;
  // 有子任务的父任务状态由子任务推导，换状态服务端会 409
  if (from.task.children.length > 0 && to.task.status !== from.task.status) return null;
  const column = from.siblings.filter(t => t.status === to.task.status);
  const fromIdx = column.findIndex(t => t.id === activeId);
  const toIdx = column.findIndex(t => t.id === overId);
  // 同列向下拖：落在 over 之后；否则落在 over 之前
  const movingDown = fromIdx !== -1 && fromIdx < toIdx;
  return { status: to.task.status, before_id: movingDown ? (column[toIdx + 1]?.id ?? null) : overId };
}

/** 把一条挪到 before_id 之前（null 或找不到 → 末尾）。 */
function place<T extends Task>(list: T[], moved: T, beforeId: string | null | undefined): T[] {
  const rest = list.filter(t => t.id !== moved.id);
  const at = beforeId ? rest.findIndex(t => t.id === beforeId) : -1;
  return at === -1 ? [...rest, moved] : [...rest.slice(0, at), moved, ...rest.slice(at)];
}

/** 乐观更新：在本地树上应用一次 move。父任务的推导状态等服务端回话，这里不假装。 */
export function applyMove(tree: TaskTree[], id: string, input: MoveInput): TaskTree[] {
  const found = locate(tree, id);
  if (!found) return tree;
  const status = input.status ?? found.task.status;
  if (!found.parent) return place(tree, { ...found.task, status }, input.before_id);
  const pid = found.parent.id;
  const child = { ...found.siblings[found.index]!, status };
  return tree.map(r => (r.id === pid ? { ...r, children: place(r.children, child, input.before_id) } : r));
}
