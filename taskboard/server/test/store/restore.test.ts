import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { Task } from '../../src/logic/types.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb, type Db } from '../../src/store/db.js';
import { FileStore, type StoredFile } from '../../src/store/files.js';
import { ProjectStore } from '../../src/store/projects.js';
import { RestoreStore } from '../../src/store/restore.js';
import { TaskStore } from '../../src/store/tasks.js';

let db: Db;
beforeEach(() => { db = openDb(':memory:'); });
afterEach(() => db.close());

const T = '2026-01-01T00:00:00.000Z';
const task = (id: string, projectId: string, extra: Partial<Task> = {}): Task => ({
  id, project_id: projectId, parent_id: null, title: `task ${id}`, note: `note ${id}`, status: 'doing', priority: 'high', source: 'ai',
  position: 7, created_at: T, updated_at: T, completed_at: null, external_id: null, note_hash: null, ...extra,
});
const file = (id: string, owner: string): StoredFile => ({ id, owner, source_key: `src-${id}`, name: `${id}.png`, suffix: 'png', size: 3, kind: 'image', created_at: T });
const insertTask = (t: Task) => new TaskStore(db).insert(t);

describe('RestoreStore.conflicts', () => {
  it('reports task ids, Yunxiao links and files that belong to other projects only', () => {
    const own = new ProjectStore(db).insert('own');
    const other = new ProjectStore(db).insert('other');
    insertTask(task('mine', own.id));
    insertTask(task('theirs', other.id, { external_id: 'yunxiao:1' }));
    new FileStore(db).insert(file('mine-file', 'mine'));
    new FileStore(db).insert(file('their-file', 'yunxiao:1'));
    const store = new RestoreStore(db);
    expect(store.conflicts(own.id, [task('mine', own.id), task('new', own.id)], [file('mine-file', 'mine')])).toEqual({ taskIds: [], externalIds: [], fileIds: [] });
    expect(store.conflicts(own.id, [task('theirs', own.id), task('x', own.id, { external_id: 'yunxiao:1' })], [file('their-file', 'x')]))
      .toEqual({ taskIds: ['theirs'], externalIds: ['yunxiao:1'], fileIds: ['their-file'] });
  });

  it('reports existing file rows that a restored task would own, unless they belong to this project', () => {
    const own = new ProjectStore(db).insert('own');
    insertTask(task('mine', own.id));
    new FileStore(db).insert(file('mine-file', 'mine'));
    // Left behind by an interrupted Yunxiao sync: files are downloaded before the task exists.
    new FileStore(db).insert(file('orphan-file', 'yunxiao:7'));
    const store = new RestoreStore(db);
    expect(store.conflicts(own.id, [task('mine', own.id), task('t7', own.id, { external_id: 'yunxiao:7' })], []))
      .toEqual({ taskIds: [], externalIds: [], fileIds: ['orphan-file'] });
  });
});

describe('RestoreStore.replace', () => {
  it('replaces a project with the backup state, keeping every original field, and returns the removed file rows', () => {
    const project = new ProjectStore(db).insert('current name');
    insertTask(task('kept', project.id));
    insertTask(task('added-later', project.id));
    new FileStore(db).insert(file('later-file', 'added-later'));
    new FileStore(db).insert(file('kept-file', 'kept'));
    const parent = task('kept', project.id, { title: 'from backup', position: 3, completed_at: T, status: 'done', external_id: 'yunxiao:5', note_hash: 'h' });
    const child = task('child', project.id, { parent_id: 'kept', position: 1 });
    const removed = new RestoreStore(db).replace([{
      project: { id: project.id, name: 'backup name', created_at: T },
      tasks: [child, parent],
      files: [file('kept-file', 'yunxiao:5'), file('child-file', 'child')],
    }]);
    expect(removed.map(f => f.id).sort()).toEqual(['kept-file', 'later-file']);
    expect(new ProjectStore(db).getById(project.id)).toEqual({ id: project.id, name: 'backup name', created_at: T });
    const tasks = new TaskStore(db).listByProject(project.id);
    expect(tasks.map(t => t.id).sort()).toEqual(['child', 'kept']);
    expect(new TaskStore(db).get('kept')).toEqual(parent);
    expect(new TaskStore(db).get('child')).toEqual(child);
    expect(new FileStore(db).listByOwner('yunxiao:5')).toEqual([file('kept-file', 'yunxiao:5')]);
    expect(new FileStore(db).get('later-file')).toBeUndefined();
  });

  it('creates missing projects and rolls back every change when any insert fails', () => {
    const existing = new ProjectStore(db).insert('existing');
    insertTask(task('existing-task', existing.id));
    const store = new RestoreStore(db);
    expect(() => store.replace([
      { project: { id: existing.id, name: 'renamed', created_at: T }, tasks: [], files: [] },
      { project: { id: 'NEW', name: 'new', created_at: T }, tasks: [task('a', 'NEW'), task('a', 'NEW')], files: [] },
    ])).toThrow();
    expect(new ProjectStore(db).getById(existing.id)?.name).toBe('existing');
    expect(new TaskStore(db).get('existing-task')).toBeDefined();
    expect(new ProjectStore(db).getById('NEW')).toBeUndefined();
    store.replace([{ project: { id: 'NEW', name: 'new', created_at: T }, tasks: [task('a', 'NEW')], files: [] }]);
    expect(new TaskStore(db).listByProject('NEW')).toHaveLength(1);
  });

  it('swaps names between projects restored together', () => {
    const a = new ProjectStore(db).insert('A');
    const b = new ProjectStore(db).insert('B');
    new RestoreStore(db).replace([
      { project: { ...a, name: 'B' }, tasks: [], files: [] },
      { project: { ...b, name: 'A' }, tasks: [], files: [] },
    ]);
    expect(new ProjectStore(db).getById(a.id)?.name).toBe('B');
    expect(new ProjectStore(db).getById(b.id)?.name).toBe('A');
  });
});

describe('BlobStore.adopt', () => {
  const dirs: string[] = [];
  afterEach(() => dirs.splice(0).forEach(d => rmSync(d, { recursive: true, force: true })));
  it('copies a restored file into place under its id and suffix', () => {
    const home = mkdtempSync(join(tmpdir(), 'tb-adopt-')); dirs.push(home);
    const blobs = createBlobStore(join(home, 'files'));
    writeFileSync(join(home, 'source'), 'restored bytes');
    blobs.adopt('file-id', 'PNG', join(home, 'source'));
    expect(blobs.exists('file-id', 'png')).toBe(true);
    expect(readFileSync(blobs.path('file-id', 'png'), 'utf8')).toBe('restored bytes');
    expect(readFileSync(join(home, 'source'), 'utf8')).toBe('restored bytes');
  });
});
