import type { Status } from './types.js';

/** 父任务状态由子任务推导：全 done→done，全 todo→todo，否则 doing。 */
export function deriveParentStatus(children: ReadonlyArray<{ status: Status }>): Status {
  if (children.length === 0) return 'todo';
  if (children.every(c => c.status === 'done')) return 'done';
  if (children.every(c => c.status === 'todo')) return 'todo';
  return 'doing';
}
