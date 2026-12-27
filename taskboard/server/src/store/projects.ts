import { nanoid } from 'nanoid';
import type { Project, ProjectWithCounts } from '../logic/types.js';
import { EXTERNAL_PREFIX } from '../logic/yunxiao.js';
import type { Db } from './db.js';

type CountRow = Project & Record<'todo' | 'doing' | 'done', number> & { external: number };
const EXTERNAL_LIKE = EXTERNAL_PREFIX + '%';

export class ProjectStore {
  constructor(private db: Db) {}

  insert(name: string): Project {
    const id = nanoid(10);
    this.db.prepare('INSERT INTO projects (id, name) VALUES (?, ?)').run(id, name);
    return this.getById(id)!;
  }

  rename(id: string, name: string): Project | undefined {
    this.db.prepare('UPDATE projects SET name = ? WHERE id = ?').run(name, id);
    return this.getById(id);
  }

  getById(id: string) { return this.db.prepare('SELECT * FROM projects WHERE id = ?').get(id) as Project | undefined; }
  getByName(name: string) { return this.db.prepare('SELECT * FROM projects WHERE name = ?').get(name) as Project | undefined; }

  /** 项目里有没有同步来的任务：有就说明它的名字是外部系统的地址。 */
  isExternal(id: string): boolean {
    return this.db.prepare('SELECT 1 FROM tasks WHERE project_id = ? AND external_id LIKE ? LIMIT 1').get(id, EXTERNAL_LIKE) !== undefined;
  }

  /** 项目列表，附顶层任务按状态计数，以及名字是否由外部系统决定。 */
  list(): ProjectWithCounts[] {
    const rows = this.db.prepare(`
      SELECT p.*,
        (SELECT COUNT(*) FROM tasks t WHERE t.project_id = p.id AND t.parent_id IS NULL AND t.status='todo')  AS todo,
        (SELECT COUNT(*) FROM tasks t WHERE t.project_id = p.id AND t.parent_id IS NULL AND t.status='doing') AS doing,
        (SELECT COUNT(*) FROM tasks t WHERE t.project_id = p.id AND t.parent_id IS NULL AND t.status='done')  AS done,
        EXISTS(SELECT 1 FROM tasks t WHERE t.project_id = p.id AND t.external_id LIKE @external)                AS external
      FROM projects p ORDER BY p.created_at`).all({ external: EXTERNAL_LIKE }) as CountRow[];
    return rows.map(({ todo, doing, done, external, ...p }) => ({ ...p, external: external === 1, counts: { todo, doing, done } }));
  }

  remove(id: string) { return this.db.prepare('DELETE FROM projects WHERE id = ?').run(id).changes > 0; }
}
