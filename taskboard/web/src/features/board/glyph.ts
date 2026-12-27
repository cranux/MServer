import type { Priority, Status } from '../../api/types';

/** 点一下字形循环一圈：待办 → 进行中 → 完成 → 待办。 */
export const NEXT_STATUS: Record<Status, Status> = { todo: 'doing', doing: 'done', done: 'todo' };
export const STATUS_LABEL: Record<Status, string> = { todo: '待办', doing: '进行中', done: '完成' };
export const STATUS_COLOR: Record<Status, string> = { todo: 'text-todo', doing: 'text-doing', done: 'text-done' };
export const STATUS_BG: Record<Status, string> = { todo: 'bg-todo/35', doing: 'bg-doing', done: 'bg-done' };
/** 状态砖的淡底（右面板总览）。 */
export const STATUS_SOFT: Record<Status, string> = { todo: 'bg-todo-soft', doing: 'bg-doing-soft', done: 'bg-done-soft' };
/** 三列的淡底色：列头之下每一格都用它标明自己是哪一列。 */
export const STATUS_TINT: Record<Status, string> = { todo: 'bg-col-todo', doing: 'bg-col-doing', done: 'bg-col-done' };
export const PRIORITY_LABEL: Record<Priority, string> = { high: '高', medium: '中', low: '低' };
export const PRIORITY_BAR: Record<Priority, string> = { high: 'bg-p-high', medium: 'bg-p-medium', low: 'bg-p-low' };
export const PRIORITY_TEXT: Record<Priority, string> = { high: 'text-p-high', medium: 'text-p-medium', low: 'text-p-low' };
export const STATUSES: Status[] = ['todo', 'doing', 'done'];
