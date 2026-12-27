import type { FileKind } from '../logic/types.js';
import type { Db } from './db.js';

export type { FileKind };
export interface StoredFile {
  id: string;
  /** 归属键，见 `logic/files.ts` 的 `ownerKey`：云效任务是 `yunxiao:<工作项 id>`，本地任务是任务 id */
  owner: string;
  /** 来源方的文件标识，用于查重 */
  source_key: string;
  name: string;
  suffix: string | null;
  size: number | null;
  kind: FileKind;
  created_at: string;
}

export class FileStore {
  constructor(private db: Db) {}

  insert(f: Omit<StoredFile, 'created_at'>): StoredFile {
    this.db.prepare(`INSERT INTO files (id, owner, source_key, name, suffix, size, kind)
      VALUES (@id, @owner, @source_key, @name, @suffix, @size, @kind)`).run(f);
    return this.get(f.id)!;
  }

  updateMeta(id: string, meta: Pick<StoredFile, 'name' | 'suffix' | 'size'>) {
    this.db.prepare('UPDATE files SET name = @name, suffix = @suffix, size = @size WHERE id = @id').run({ ...meta, id });
    return this.get(id)!;
  }

  remove(id: string): boolean { return this.db.prepare('DELETE FROM files WHERE id = ?').run(id).changes > 0; }

  get(id: string) { return this.db.prepare('SELECT * FROM files WHERE id = ?').get(id) as StoredFile | undefined; }
  listByOwner(owner: string) { return this.db.prepare('SELECT * FROM files WHERE owner = ? ORDER BY created_at, rowid').all(owner) as StoredFile[]; }
  findBySource(owner: string, sourceKey: string) {
    return this.db.prepare('SELECT * FROM files WHERE owner = ? AND source_key = ?').get(owner, sourceKey) as StoredFile | undefined;
  }
}
