import type { Task } from '../logic/types.js';
import type { Db } from './db.js';

export type NewTask = Omit<Task, 'position' | 'created_at' | 'updated_at' | 'completed_at' | 'external_id' | 'note_hash'> & { external_id?: string | null; note_hash?: string | null };
export type TaskPatch = Partial<Pick<Task, 'title' | 'note' | 'status' | 'priority' | 'completed_at' | 'note_hash'>>;

export class TaskStore {
  constructor(private db: Db) {}

  transaction<T>(fn: () => T): T { return this.db.transaction(fn)(); }

  /** 插入并把 position 设为该兄弟组末尾。 */
  insert(t: NewTask): Task {
    this.db.prepare(`INSERT INTO tasks (id, project_id, parent_id, title, note, status, priority, source, external_id, note_hash, position)
      VALUES (@id, @project_id, @parent_id, @title, @note, @status, @priority, @source, @external_id, @note_hash,
        COALESCE((SELECT MAX(position) + 1 FROM tasks WHERE project_id = @project_id AND parent_id IS @parent_id), 0))`).run({ external_id: null, note_hash: null, ...t });
    return this.get(t.id)!;
  }

  get(id: string) { return this.db.prepare('SELECT * FROM tasks WHERE id = ?').get(id) as Task | undefined; }

  listByProject(projectId: string) {
    return this.db.prepare('SELECT * FROM tasks WHERE project_id = ? ORDER BY position, created_at').all(projectId) as Task[];
  }

  /** 顶层任务条数：`list_tasks` 判断要不要提示还有剩余时用，不把整个项目读进内存。 */
  countByProject(projectId: string) {
    const row = this.db.prepare('SELECT COUNT(*) AS n FROM tasks WHERE project_id = ? AND parent_id IS NULL').get(projectId) as { n: number };
    return row.n;
  }

  /** 标题 / 备注的子串检索（大小写不敏感）。`LIKE` 的通配符先转义，按字面搜。 */
  search(q: string, projectId: string | null, limit: number): Task[] {
    const needle = `%${q.replace(/[\\%_]/g, c => `\\${c}`)}%`;
    const where = `(title LIKE @needle ESCAPE '\\' OR note LIKE @needle ESCAPE '\\')${projectId ? ' AND project_id = @project_id' : ''}`;
    // 同一毫秒写入的行 updated_at 会相同，用 id 兜底，否则顺序随扫描而变
    return this.db.prepare(`SELECT * FROM tasks WHERE ${where}
      ORDER BY CASE status WHEN 'doing' THEN 0 WHEN 'todo' THEN 1 ELSE 2 END, updated_at DESC, id LIMIT @limit`)
      .all({ needle, project_id: projectId, limit }) as Task[];
  }

  siblings(projectId: string, parentId: string | null) {
    return this.db.prepare('SELECT * FROM tasks WHERE project_id = ? AND parent_id IS ? ORDER BY position, created_at').all(projectId, parentId) as Task[];
  }

  children(parentId: string) {
    return this.db.prepare('SELECT * FROM tasks WHERE parent_id = ? ORDER BY position, created_at').all(parentId) as Task[];
  }

  update(id: string, patch: TaskPatch): Task {
    const keys = Object.keys(patch) as (keyof TaskPatch)[];
    if (keys.length) {
      const set = keys.map(k => `${k} = @${k}`).join(', ');
      this.db.prepare(`UPDATE tasks SET ${set}, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = @id`).run({ ...patch, id });
    }
    return this.get(id)!;
  }

  setPositions(ids: string[]) {
    const stmt = this.db.prepare('UPDATE tasks SET position = ? WHERE id = ?');
    this.transaction(() => ids.forEach((id, i) => stmt.run(i, id)));
  }

  remove(id: string) { return this.db.prepare('DELETE FROM tasks WHERE id = ?').run(id).changes > 0; }
}
