import { nanoid } from 'nanoid';
import { deriveParentStatus } from '../logic/status.js';
import { reorder } from '../logic/reorder.js';
import type { CreateTaskInput, FileKind, MoveTaskInput, Priority, Source, Status, Task, TaskTree, UpdateTaskInput } from '../logic/types.js';
import type { StoredFile } from '../store/files.js';
import type { TaskStore } from '../store/tasks.js';
import { AppError } from './errors.js';
import type { EventBus } from './events.js';
import type { FileContent, FileService, LocatedFile } from './files.js';
import type { ProjectService } from './projects.js';

export interface TaskFile { id: string; name: string; size: number | null; url: string; path?: string }
export type TaskDetail = Task & { children: Task[]; attachments: TaskFile[]; images: TaskFile[] };

export interface BatchItem { title: string; note?: string; priority?: Priority; parent_id?: string | null; source?: Source; external_id?: string; status?: Status; note_hash?: string }
const now = () => new Date().toISOString();

export class TaskService {
  constructor(private store: TaskStore, private projects: ProjectService, private events: EventBus, private files: FileService) {}

  tree(projectId: string): TaskTree[] {
    const all = this.store.listByProject(projectId);
    return all.filter(t => t.parent_id === null).map(r => ({ ...r, children: all.filter(t => t.parent_id === r.id) }));
  }

  /** 顶层任务条数（列表截断提示用）。 */
  topLevelCount(projectId: string): number { return this.store.countByProject(projectId); }

  /** 跨项目按标题 / 备注检索；子任务附带它的父任务标题，便于 AI 判断这条讲什么。 */
  find(query: string, projectId: string | null, limit: number): Array<{ project: string; task: Task; parent: Task | null }> {
    return this.store.search(query, projectId, limit).map(task => ({
      project: this.projects.get(task.project_id).name,
      task,
      parent: task.parent_id ? this.store.get(task.parent_id) ?? null : null,
    }));
  }

  create(input: CreateTaskInput): Task { return this.createMany(input.project, [input])[0]!; }

  /** 批量创建；项目不存在自动建。 */
  createMany(project: string, items: BatchItem[]): Task[] {
    const p = this.projects.ensure(project);
    const created = this.store.transaction(() => items.map(item => {
      const parent = item.parent_id ? this.get(item.parent_id) : null;
      if (parent && parent.project_id !== p.id) throw AppError.validation('parent belongs to another project');
      const t = this.store.insert({
        id: nanoid(10), project_id: p.id, parent_id: parent?.id ?? null,
        title: item.title, note: item.note ?? '', status: item.status ?? 'todo', priority: item.priority ?? 'medium', source: item.source ?? 'human',
        external_id: item.external_id ?? null, note_hash: item.note_hash ?? null,
      });
      if (parent) this.syncParent(parent.id);
      return t;
    }));
    this.events.emit(p.id);
    return created;
  }

  update(id: string, patch: UpdateTaskInput): Task {
    const t = this.get(id);
    const result = this.store.transaction(() => {
      const { status, ...rest } = patch;
      const out = this.store.update(id, rest);
      return status !== undefined && status !== t.status ? this.setStatus(t, status) : out;
    });
    this.events.emit(t.project_id);
    return result;
  }

  move(id: string, input: MoveTaskInput): void {
    const t = this.get(id);
    this.store.transaction(() => {
      if (input.status !== undefined && input.status !== t.status) this.setStatus(t, input.status);
      const ids = this.store.siblings(t.project_id, t.parent_id).map(s => s.id);
      this.store.setPositions(reorder(ids, id, input.before_id ?? null));
    });
    this.events.emit(t.project_id);
  }

  /** 删任务：连同子任务的文件一起回收（files 行在事务内删，磁盘在提交后清）。 */
  remove(id: string): void {
    const t = this.get(id);
    const owned = this.store.transaction(() => {
      const files = this.files.forget([t, ...this.store.children(id)]);
      this.store.remove(id);
      if (t.parent_id) this.syncParent(t.parent_id);
      return files;
    });
    this.files.purge(owned);
    this.events.emit(t.project_id);
  }

  /** 任务连同它的文件（附件与正文插图都已存在本地）。 */
  detail(id: string): TaskDetail {
    const task = this.get(id);
    const files = this.files.listFor(task);
    return {
      ...task,
      children: this.store.children(id),
      attachments: files.filter(f => f.kind === 'attachment').map(f => this.shapeFile(f)),
      images: files.filter(f => f.kind === 'image').map(f => this.shapeFile(f)),
    };
  }

  async attach(taskId: string, input: { name: string; bytes: Uint8Array; kind?: FileKind }): Promise<TaskFile> {
    const t = this.get(taskId);
    const f = await this.files.attach(t, input);
    this.events.emit(t.project_id);
    return this.shapeFile(f);
  }

  detach(taskId: string, fileId: string): void {
    const t = this.get(taskId);
    this.files.detach(t, fileId);
    this.events.emit(t.project_id);
  }

  /** 文件定位 / 读内容：用户层（HTTP 文件服务、MCP read_file）只经这里拿文件。 */
  findFile(id: string): LocatedFile | undefined { return this.files.find(id); }
  file(id: string): LocatedFile { return this.files.file(id); }
  readFile(ref: string): FileContent { return this.files.read(ref); }

  private shapeFile(f: StoredFile): TaskFile {
    return { id: f.id, name: f.name, size: f.size, url: `/api/files/${f.id}`, path: this.files.locate(f)?.path };
  }

  /** 记录「这条备注是同步写的」，供下次判断人有没有改过。 */
  setNoteFingerprint(id: string, hash: string): void { this.store.update(id, { note_hash: hash }); }

  private get(id: string): Task {
    const t = this.store.get(id);
    if (!t) throw AppError.notFound('task');
    return t;
  }

  private write(id: string, status: Status): Task {
    return this.store.update(id, { status, completed_at: status === 'done' ? now() : null });
  }

  /** 状态写入规则（spec §3.1）：有子任务的父任务只接受 done（级联），其余由子任务推导。 */
  private setStatus(t: Task, status: Status): Task {
    const children = t.parent_id === null ? this.store.children(t.id) : [];
    if (children.length > 0) {
      if (status !== 'done') throw new AppError('PARENT_STATUS_DERIVED', 'parent status follows its subtasks; update the subtasks instead', 409);
      children.forEach(c => this.write(c.id, 'done'));
    }
    const out = this.write(t.id, status);
    if (t.parent_id) this.syncParent(t.parent_id);
    return out;
  }

  private syncParent(parentId: string): void {
    const parent = this.store.get(parentId);
    if (!parent) return;
    const derived = deriveParentStatus(this.store.children(parentId));
    if (derived !== parent.status) this.write(parentId, derived);
  }
}
