import type { RestoreConflicts } from '../logic/backup-restore.js';
import { ownerKey } from '../logic/files.js';
import type { Project, Task } from '../logic/types.js';
import type { Db } from './db.js';
import type { StoredFile } from './files.js';

export interface RestoreItem { project: Project; tasks: Task[]; files: StoredFile[] }

/** 恢复的原子数据操作：查询占用情况，以及在一个事务里整体替换项目。 */
export class RestoreStore {
  constructor(private db: Db) {}

  existingProjects(): Array<Pick<Project, 'id' | 'name'>> {
    return this.db.prepare('SELECT id, name FROM projects ORDER BY created_at').all() as Array<Pick<Project, 'id' | 'name'>>;
  }

  /** 包内项目的任务 ID、云效关联、附件 ID 是否已被其他项目占用；本项目自己的不算。 */
  conflicts(projectId: string, tasks: readonly Task[], files: ReadonlyArray<Pick<StoredFile, 'id'>>): RestoreConflicts {
    const taskProject = this.db.prepare('SELECT project_id FROM tasks WHERE id = ?');
    const external = this.db.prepare('SELECT 1 FROM tasks WHERE external_id = ? AND project_id != ?');
    const fileOwner = this.db.prepare('SELECT owner FROM files WHERE id = ?');
    const ownedBy = this.db.prepare('SELECT id FROM files WHERE owner = ?');
    const ownOwners = new Set((this.db.prepare('SELECT * FROM tasks WHERE project_id = ?').all(projectId) as Task[]).map(ownerKey));
    const fileIds = new Set<string>();
    // 包内附件 ID 已被别处的附件占用
    for (const f of files) {
      const row = fileOwner.get(f.id) as { owner: string } | undefined;
      if (row && !ownOwners.has(row.owner)) fileIds.add(f.id);
    }
    // 恢复后的任务会认领的归属键上已有别处的附件行（如云效同步中断留下的）
    for (const owner of new Set(tasks.map(ownerKey))) {
      if (ownOwners.has(owner)) continue;
      for (const row of ownedBy.all(owner) as Array<{ id: string }>) fileIds.add(row.id);
    }
    return {
      taskIds: tasks.filter(t => { const row = taskProject.get(t.id) as { project_id: string } | undefined; return row !== undefined && row.project_id !== projectId; }).map(t => t.id),
      externalIds: tasks.flatMap(t => t.external_id && external.get(t.external_id, projectId) ? [t.external_id] : []),
      fileIds: [...fileIds],
    };
  }

  /**
   * 单事务：先删掉所有被覆盖项目（任务级联，附件行按归属删除），再插入备份内容。
   * 先删后插，项目之间可以互换名字。返回被删除的附件行，由调用方在提交后清理磁盘。
   */
  replace(items: readonly RestoreItem[]): StoredFile[] {
    return this.db.transaction(() => {
      const removed: StoredFile[] = [];
      const currentTasks = this.db.prepare('SELECT * FROM tasks WHERE project_id = ?');
      const ownedFiles = this.db.prepare('SELECT * FROM files WHERE owner = ?');
      const deleteFile = this.db.prepare('DELETE FROM files WHERE id = ?');
      for (const { project } of items) {
        for (const owner of new Set((currentTasks.all(project.id) as Task[]).map(ownerKey))) {
          for (const f of ownedFiles.all(owner) as StoredFile[]) { deleteFile.run(f.id); removed.push(f); }
        }
        this.db.prepare('DELETE FROM projects WHERE id = ?').run(project.id);
      }
      const insertProject = this.db.prepare('INSERT INTO projects (id, name, created_at) VALUES (@id, @name, @created_at)');
      const insertTask = this.db.prepare(`INSERT INTO tasks (id, project_id, parent_id, title, note, status, priority, source, position, created_at, updated_at, completed_at, external_id, note_hash)
        VALUES (@id, @project_id, @parent_id, @title, @note, @status, @priority, @source, @position, @created_at, @updated_at, @completed_at, @external_id, @note_hash)`);
      const insertFile = this.db.prepare(`INSERT INTO files (id, owner, source_key, name, suffix, size, kind, created_at)
        VALUES (@id, @owner, @source_key, @name, @suffix, @size, @kind, @created_at)`);
      for (const { project, tasks, files } of items) {
        insertProject.run({ id: project.id, name: project.name, created_at: project.created_at });
        // 父任务先插：子任务的外键和「只有一层」触发器都要求父任务已存在。
        for (const t of [...tasks.filter(t => t.parent_id === null), ...tasks.filter(t => t.parent_id !== null)]) insertTask.run(t);
        for (const f of files) insertFile.run({ id: f.id, owner: f.owner, source_key: f.source_key, name: f.name, suffix: f.suffix, size: f.size, kind: f.kind, created_at: f.created_at });
      }
      return removed;
    })();
  }
}
