import { z } from 'zod';

export const STATUSES = ['todo', 'doing', 'done'] as const;
export const PRIORITIES = ['high', 'medium', 'low'] as const;
export const SOURCES = ['ai', 'human'] as const;
export type Status = (typeof STATUSES)[number];
export type Priority = (typeof PRIORITIES)[number];
export type Source = (typeof SOURCES)[number];

export const statusSchema = z.enum(STATUSES);
export const prioritySchema = z.enum(PRIORITIES);
export const sourceSchema = z.enum(SOURCES);
export const fileKindSchema = z.enum(['attachment', 'image']);
export type FileKind = z.infer<typeof fileKindSchema>;

const title = z.string().trim().min(1).max(200);
const note = z.string().max(5000);

/** 项目名：新建和重命名共用同一份校验。 */
export const projectNameSchema = z.object({ name: z.string().trim().min(1).max(100) });

export const createTaskSchema = z.object({
  project: z.string().trim().min(1).max(100),
  title,
  note: note.default(''),
  priority: prioritySchema.default('medium'),
  parent_id: z.string().nullable().optional(),
  source: sourceSchema.default('human'),
});

export const updateTaskSchema = z.object({
  title: title.optional(),
  note: note.optional(),
  status: statusSchema.optional(),
  priority: prioritySchema.optional(),
});

export const moveTaskSchema = z.object({
  status: statusSchema.optional(),
  before_id: z.string().nullable().optional(),
});

export type CreateTaskInput = z.infer<typeof createTaskSchema>;
export type UpdateTaskInput = z.infer<typeof updateTaskSchema>;
export type MoveTaskInput = z.infer<typeof moveTaskSchema>;

export interface Project { id: string; name: string; created_at: string }
/** external：项目里有同步来的任务，名字是外部系统的地址，不能在看板里改。 */
export interface ProjectWithCounts extends Project { counts: Record<Status, number>; external: boolean }
export interface Task {
  id: string; project_id: string; parent_id: string | null;
  title: string; note: string; status: Status; priority: Priority; source: Source;
  position: number; created_at: string; updated_at: string; completed_at: string | null;
  /** 外部来源标识，如 `yunxiao:<工作项 id>`；本地任务为 null。仅供网页与同步使用，不对 AI 暴露 */
  external_id: string | null;
  /** 上次由同步写入的备注指纹，用于判断备注有没有被人改过 */
  note_hash: string | null;
}
export interface TaskTree extends Task { children: Task[] }
