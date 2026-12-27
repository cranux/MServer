import { createHash } from 'node:crypto';
import Database from 'better-sqlite3';

export type Db = Database.Database;

/** 打开（或创建）数据库并建表；`':memory:'` 用于测试。 */
export function openDb(path: string): Db {
  const db = new Database(path);
  db.pragma('journal_mode = WAL');
  db.pragma('foreign_keys = ON');
  db.exec(`
    CREATE TABLE IF NOT EXISTS projects (
      id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE,
      created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
    );
    CREATE TABLE IF NOT EXISTS tasks (
      id TEXT PRIMARY KEY,
      project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
      parent_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
      title TEXT NOT NULL, note TEXT NOT NULL DEFAULT '',
      status TEXT NOT NULL CHECK (status IN ('todo','doing','done')),
      priority TEXT NOT NULL CHECK (priority IN ('high','medium','low')),
      source TEXT NOT NULL CHECK (source IN ('ai','human')),
      position INTEGER NOT NULL DEFAULT 0,
      created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
      updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
      completed_at TEXT,
      external_id TEXT,
      note_hash TEXT
    );
    CREATE INDEX IF NOT EXISTS tasks_project_parent ON tasks(project_id, parent_id, position);
    CREATE TABLE IF NOT EXISTS files (
      id TEXT PRIMARY KEY,
      owner TEXT NOT NULL,
      source_key TEXT NOT NULL,
      name TEXT NOT NULL,
      suffix TEXT,
      size INTEGER,
      kind TEXT NOT NULL CHECK (kind IN ('attachment','image')),
      created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
      UNIQUE (owner, source_key)
    );
    CREATE INDEX IF NOT EXISTS files_owner ON files(owner);
    CREATE TRIGGER IF NOT EXISTS tasks_one_level BEFORE INSERT ON tasks
      WHEN NEW.parent_id IS NOT NULL AND (SELECT parent_id FROM tasks WHERE id = NEW.parent_id) IS NOT NULL
      BEGIN SELECT RAISE(ABORT, 'subtasks can only be one level deep'); END;
  `);
  // 旧库补列（0.1 之前没有 external_id）——必须在建外部索引之前
  const cols = db.prepare('PRAGMA table_info(tasks)').all() as Array<{ name: string }>;
  if (!cols.some(c => c.name === 'external_id')) db.exec('ALTER TABLE tasks ADD COLUMN external_id TEXT');
  if (!cols.some(c => c.name === 'note_hash')) {
    db.exec('ALTER TABLE tasks ADD COLUMN note_hash TEXT');
    // 一次性回填：早期同步写的备注带有来源前缀，给它们打上指纹，下次同步就会换成干净内容
    const legacy = db.prepare("SELECT id, note FROM tasks WHERE external_id IS NOT NULL AND note LIKE '云效 · %'").all() as Array<{ id: string; note: string }>;
    const mark = db.prepare('UPDATE tasks SET note_hash = ? WHERE id = ?');
    for (const t of legacy) mark.run(createHash('sha256').update(t.note).digest('hex'), t.id);
  }
  db.exec('CREATE UNIQUE INDEX IF NOT EXISTS tasks_external ON tasks(external_id) WHERE external_id IS NOT NULL');
  return db;
}
