import { z } from 'zod';
import { backupFileEntry } from './backup.js';
import { ownerKey } from './files.js';
import { PRIORITIES, SOURCES, STATUSES, type Project, type Task } from './types.js';
import { EXTERNAL_PREFIX } from './yunxiao.js';

export const MAX_MANIFEST_BYTES = 64 * 1024 * 1024;
/** 一次恢复解出的附件总量上限，同时也是上传备份文件的大小上限。 */
export const MAX_RESTORE_BYTES = 4 * 1024 * 1024 * 1024;

const id = z.string().regex(/^[A-Za-z0-9_-]{1,100}$/);
const time = z.string().min(1).max(64);
const projectSchema = z.object({ id, name: z.string().min(1).max(100), created_at: time });
const taskSchema = z.object({
  id, project_id: id, parent_id: id.nullable(),
  title: z.string().min(1).max(2000), note: z.string().max(5_000_000),
  status: z.enum(STATUSES), priority: z.enum(PRIORITIES), source: z.enum(SOURCES),
  position: z.number().int(), created_at: time, updated_at: time, completed_at: time.nullable(),
  // 只接受云效关联：附件按 external_id ?? id 归属，任意字符串可能冒充别的任务去认领它的附件。
  external_id: z.string().max(300).refine(v => v.startsWith(EXTERNAL_PREFIX) && v.length > EXTERNAL_PREFIX.length).nullable(), note_hash: z.string().max(200).nullable(),
});
const fileSchema = z.object({
  id, owner: z.string().min(1).max(300), source_key: z.string().min(1).max(2000), name: z.string().min(1).max(1000),
  suffix: z.string().max(50).nullable(), size: z.number().int().nonnegative().nullable(),
  kind: z.enum(['attachment', 'image']), created_at: time, path: z.string().max(200),
});
const common = { createdAt: time, tasks: z.array(taskSchema), files: z.array(fileSchema) };
const manifestSchema = z.discriminatedUnion('version', [
  z.object({ version: z.literal(1), project: projectSchema, ...common }),
  z.object({ version: z.literal(2), projects: z.array(projectSchema).min(1), ...common }),
]);

export type RestoreFile = z.infer<typeof fileSchema>;

/** HTTP 请求体 */
export const restoreRemoteSchema = z.object({ name: z.string().min(1).max(300) });
export const restoreApplySchema = z.object({ projectIds: z.array(id).min(1).max(1000) });
export interface RestoreManifest { createdAt: string; projects: Project[]; tasks: Task[]; files: RestoreFile[] }

const invalid = (reason: string): never => { throw new Error(`备份内容无效：${reason}`); };
function unique<T>(values: T[], what: string): void {
  if (new Set(values).size !== values.length) invalid(`${what}重复`);
}

/** 校验并统一 manifest v1 / v2；任何不一致都整体拒绝，不做部分恢复。 */
export function parseRestoreManifest(raw: unknown): RestoreManifest {
  const parsed = manifestSchema.safeParse(raw);
  if (!parsed.success) return invalid('manifest.json 格式不符');
  const value = parsed.data;
  const manifest: RestoreManifest = {
    createdAt: value.createdAt, tasks: value.tasks, files: value.files,
    projects: value.version === 1 ? [value.project] : value.projects,
  };
  unique(manifest.projects.map(p => p.id), '项目 ID ');
  unique(manifest.tasks.map(t => t.id), '任务 ID ');
  unique(manifest.tasks.flatMap(t => t.external_id ? [t.external_id] : []), '云效关联');
  unique(manifest.files.map(f => f.id), '附件 ID ');
  unique(manifest.files.map(f => JSON.stringify([f.owner, f.source_key])), '附件来源');
  const projects = new Set(manifest.projects.map(p => p.id));
  const tasks = new Map(manifest.tasks.map(t => [t.id, t]));
  for (const t of manifest.tasks) {
    if (!projects.has(t.project_id)) invalid('任务所属项目不在备份中');
    if (t.parent_id === null) continue;
    const parent = tasks.get(t.parent_id);
    if (!parent || parent.id === t.id || parent.project_id !== t.project_id || parent.parent_id !== null) invalid('父子任务关系不一致');
  }
  const owners = new Set(manifest.tasks.map(ownerKey));
  for (const f of manifest.files) {
    if (!owners.has(f.owner)) invalid('附件没有对应的任务');
    if (f.path !== backupFileEntry(f)) invalid('附件路径不符');
  }
  return manifest;
}

/** 包内某项目的任务、云效关联、附件已被数据库里其他项目占用的情况（由存储层查询）。 */
export interface RestoreConflicts { taskIds: string[]; externalIds: string[]; fileIds: string[] }
export interface RestorePlanItem {
  id: string; name: string; finalName: string;
  action: 'overwrite' | 'create';
  tasks: number; files: number;
  /** 有值时该项目不能恢复，内容是给用户看的原因 */
  blocked?: string;
}

const NAME_LIMIT = 100;
function restoredName(name: string, attempt: number): string {
  const suffix = attempt === 1 ? '（恢复）' : `（恢复 ${attempt}）`;
  return [...name].slice(0, NAME_LIMIT - [...suffix].length).join('') + suffix;
}

/**
 * 每个项目的恢复计划：同 ID 已存在则覆盖，否则新建；名字被别的项目占用时加「（恢复）」。
 * 被覆盖的项目让出现有名字；未选中的项目继续占着名字。selected 缺省为全部可恢复项目。
 */
export function planRestore(
  manifest: RestoreManifest,
  existing: ReadonlyArray<Pick<Project, 'id' | 'name'>>,
  conflicts: ReadonlyMap<string, RestoreConflicts>,
  selected?: readonly string[],
): RestorePlanItem[] {
  const blockedReason = (projectId: string): string | undefined => {
    const c = conflicts.get(projectId);
    const reasons = [
      c?.taskIds.length ? `${c.taskIds.length} 个任务已属于其他项目` : '',
      c?.externalIds.length ? `${c.externalIds.length} 个云效任务已在其他项目中` : '',
      c?.fileIds.length ? `${c.fileIds.length} 个附件已属于其他任务` : '',
    ].filter(Boolean);
    return reasons.length ? `无法恢复：${reasons.join('；')}` : undefined;
  };
  const existingIds = new Set(existing.map(p => p.id));
  const chosen = new Set(selected ?? manifest.projects.filter(p => !blockedReason(p.id)).map(p => p.id));
  const occupied = new Set(existing.filter(p => !(chosen.has(p.id) && !blockedReason(p.id))).map(p => p.name));
  const ownersOf = (projectId: string) => new Set(manifest.tasks.filter(t => t.project_id === projectId).map(ownerKey));
  // 先给选中的项目分配名字，再给其余项目（仅供展示）。
  const ordered = [...manifest.projects].sort((a, b) => Number(chosen.has(b.id)) - Number(chosen.has(a.id)));
  const names = new Map<string, string>();
  for (const p of ordered) {
    let finalName = p.name;
    for (let attempt = 1; occupied.has(finalName); attempt++) finalName = restoredName(p.name, attempt);
    occupied.add(finalName);
    names.set(p.id, finalName);
  }
  return manifest.projects.map(p => {
    const owners = ownersOf(p.id);
    const blocked = blockedReason(p.id);
    return {
      id: p.id, name: p.name, finalName: names.get(p.id)!,
      action: existingIds.has(p.id) ? 'overwrite' : 'create',
      tasks: manifest.tasks.filter(t => t.project_id === p.id).length,
      files: manifest.files.filter(f => owners.has(f.owner)).length,
      ...(blocked ? { blocked } : {}),
    };
  });
}
