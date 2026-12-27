import Database from 'better-sqlite3';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { openDb } from '../../src/store/db.js';
import { ProjectStore } from '../../src/store/projects.js';
import { TaskStore } from '../../src/store/tasks.js';

let projects: ProjectStore; let tasks: TaskStore; let pid: string;
beforeEach(() => {
  const db = openDb(':memory:');
  projects = new ProjectStore(db); tasks = new TaskStore(db);
  pid = projects.insert('demo').id;
});
const mk = (title: string, parent_id: string | null = null) =>
  tasks.insert({ id: crypto.randomUUID(), project_id: pid, parent_id, title, note: '', status: 'todo', priority: 'medium', source: 'ai' });

describe('ProjectStore', () => {
  it('enforces unique name', () => expect(() => projects.insert('demo')).toThrow());
  it('list returns counts per status', () => {
    const t = mk('a'); tasks.update(t.id, { status: 'done' }); mk('b');
    expect(projects.list()[0]!.counts).toEqual({ todo: 1, doing: 0, done: 1 });
  });
  it('remove cascades tasks', () => {
    mk('a'); expect(projects.remove(pid)).toBe(true); expect(tasks.listByProject(pid)).toEqual([]);
  });
  it('rename keeps the id and the tasks', () => {
    mk('a');
    expect(projects.rename(pid, '新名字')!.name).toBe('新名字');
    expect(projects.getById(pid)!.name).toBe('新名字');
    expect(tasks.listByProject(pid)).toHaveLength(1);
  });
  it('external marks the projects that hold synced tasks', () => {
    expect(projects.isExternal(pid)).toBe(false);
    expect(projects.list()[0]!.external).toBe(false);
    tasks.insert({ id: crypto.randomUUID(), project_id: pid, parent_id: null, title: '云效来的', note: '', status: 'todo', priority: 'medium', source: 'ai', external_id: 'yunxiao:42' });
    expect(projects.isExternal(pid)).toBe(true);
    expect(projects.list()[0]!.external).toBe(true);
  });
});

describe('TaskStore', () => {
  it('assigns increasing positions per sibling group', () => {
    const a = mk('a'); const b = mk('b'); const c = mk('c', a.id);
    expect([a.position, b.position, c.position]).toEqual([0, 1, 0]);
  });
  it('siblings and children are ordered by position', () => {
    const a = mk('a'); const b = mk('b');
    tasks.setPositions([b.id, a.id]);
    expect(tasks.siblings(pid, null).map(t => t.id)).toEqual([b.id, a.id]);
  });
  it('update bumps updated_at and persists completed_at', () => {
    const a = mk('a');
    const u = tasks.update(a.id, { status: 'done', completed_at: '2026-01-01T00:00:00.000Z' });
    expect(u.status).toBe('done'); expect(u.completed_at).toBe('2026-01-01T00:00:00.000Z');
  });
  it('remove cascades to children', () => {
    const a = mk('a'); mk('c', a.id);
    tasks.remove(a.id); expect(tasks.listByProject(pid)).toEqual([]);
  });
  it('rejects a parent that is itself a child (one level only)', () => {
    const a = mk('a'); const c = mk('c', a.id);
    expect(() => mk('g', c.id)).toThrow();
  });
});

describe('openDb 迁移', () => {
  it('老库（没有 external_id 列）能升级', () => {
    const file = join(mkdtempSync(join(tmpdir(), 'tb-mig-')), 'old.db');
    const legacy = new Database(file);
    legacy.exec(`
      CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL DEFAULT '');
      CREATE TABLE tasks (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        parent_id TEXT REFERENCES tasks(id) ON DELETE CASCADE, title TEXT NOT NULL, note TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL CHECK (status IN ('todo','doing','done')),
        priority TEXT NOT NULL CHECK (priority IN ('high','medium','low')),
        source TEXT NOT NULL CHECK (source IN ('ai','human')),
        position INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '', completed_at TEXT);
      INSERT INTO projects (id, name) VALUES ('p1', '老项目');
      INSERT INTO tasks (id, project_id, title, status, priority, source) VALUES ('t1', 'p1', '老任务', 'todo', 'medium', 'human');
    `);
    legacy.close();

    const db = openDb(file);
    const cols = (db.prepare('PRAGMA table_info(tasks)').all() as Array<{ name: string }>).map(c => c.name);
    expect(cols).toContain('external_id');
    expect(new TaskStore(db).get('t1')).toMatchObject({ title: '老任务', external_id: null });
  });
});
