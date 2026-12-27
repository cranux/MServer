import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createBackupArchive, type BackupManifest, type MultiProjectBackupManifest } from '../../src/storage/backup-archive.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb, type Db } from '../../src/store/db.js';
import { FileStore } from '../../src/store/files.js';
import { ProjectStore } from '../../src/store/projects.js';
import { TaskStore } from '../../src/store/tasks.js';

let db: Db;
let dir: string;
let scratch: string;
let blobs: ReturnType<typeof createBlobStore>;
let projects: ProjectStore;
let tasks: TaskStore;
let files: FileStore;
beforeEach(() => {
  db = openDb(':memory:');
  dir = mkdtempSync(join(tmpdir(), 'tb-archive-test-'));
  scratch = join(dir, 'scratch'); mkdirSync(scratch);
  blobs = createBlobStore(join(dir, 'blobs'));
  projects = new ProjectStore(db); tasks = new TaskStore(db); files = new FileStore(db);
});
afterEach(() => { db.close(); rmSync(dir, { recursive: true, force: true }); });

const task = (id: string, projectId: string, parentId: string | null = null, externalId: string | null = null) =>
  tasks.insert({ id, project_id: projectId, parent_id: parentId, title: id, note: `original note ${id}`, status: 'done', priority: 'high', source: 'human', external_id: externalId, note_hash: `hash-${id}` });
async function file(id: string, owner: string, suffix: string | null, kind: 'attachment' | 'image' = 'attachment') {
  await blobs.save(id, Buffer.from(`bytes of ${id}`), suffix);
  return files.insert({ id, owner, source_key: `source-${id}`, name: `${id}.${suffix ?? ''}`, suffix, size: 12, kind });
}
const unzip = (archivePath: string, entry: string) => execFileSync('unzip', ['-p', archivePath, entry], { encoding: 'utf8' });

describe('project backup archive', () => {
  it('combines selected projects in one ZIP while excluding unselected project tasks and files', async () => {
    const first = projects.insert('first selected');
    const second = projects.insert('second selected');
    const excluded = projects.insert('private excluded project');
    const parent = task('first-parent', first.id);
    const child = task('first-child', first.id, parent.id);
    const cloud = task('second-cloud', second.id, null, 'yunxiao:second-work-item');
    task('private-task', excluded.id);
    const attachment = await file('first-file', parent.id, 'pdf');
    const image = await file('second-image', 'yunxiao:second-work-item', 'png', 'image');
    await file('private-file', 'private-task', 'txt');
    const transactionChecks: boolean[] = [];
    const originalPath = blobs.path;
    vi.spyOn(blobs, 'path').mockImplementation((id, suffix) => {
      transactionChecks.push(db.inTransaction);
      return originalPath(id, suffix);
    });

    const archive = await createBackupArchive(db, blobs, [second.id, first.id, second.id] as const, { tempDirectory: scratch });
    const manifestText = unzip(archive.path, 'manifest.json');
    const manifest = JSON.parse(manifestText) as MultiProjectBackupManifest;
    expect(manifest.version).toBe(2);
    expect(manifest.projects.map(project => project.id)).toEqual([first.id, second.id].sort());
    expect(manifest.projects).toEqual([first, second].sort((a, b) => a.id < b.id ? -1 : 1));
    expect(manifest.tasks).toHaveLength(3);
    expect(manifest.tasks).toEqual(expect.arrayContaining([tasks.get(parent.id), tasks.get(child.id), tasks.get(cloud.id)]));
    expect(manifest.files).toHaveLength(2);
    expect(manifest.files).toEqual(expect.arrayContaining([
      { ...attachment, path: 'files/first-file.pdf' },
      { ...image, path: 'files/second-image.png' },
    ]));
    expect(unzip(archive.path, 'files/first-file.pdf')).toBe('bytes of first-file');
    expect(unzip(archive.path, 'files/second-image.png')).toBe('bytes of second-image');
    const names = execFileSync('unzip', ['-Z1', archive.path], { encoding: 'utf8' }).trim().split('\n');
    expect(names.sort()).toEqual(['README.txt', 'files/first-file.pdf', 'files/second-image.png', 'manifest.json']);
    expect(manifestText).not.toMatch(/private excluded project|private-task|private-file/);
    expect(transactionChecks).toEqual([true, true]);
    expect(db.inTransaction).toBe(false);
    archive.cleanup();
  });

  it('freezes every selected project and its blob bytes before the archive call yields', async () => {
    const first = projects.insert('first selected');
    const second = projects.insert('second selected');
    task('first-task', first.id); task('second-task', second.id);
    await file('first-file', 'first-task', 'txt');
    await file('second-file', 'second-task', 'txt');

    const pending = createBackupArchive(db, blobs, [first.id, second.id], { tempDirectory: scratch });
    projects.rename(first.id, 'first changed after snapshot');
    projects.rename(second.id, 'changed after snapshot');
    tasks.update('first-task', { note: 'first changed after snapshot' });
    tasks.update('second-task', { note: 'changed after snapshot' });
    writeFileSync(blobs.path('first-file', 'txt'), 'first changed after snapshot');
    writeFileSync(blobs.path('second-file', 'txt'), 'changed after snapshot');
    const archive = await pending;
    const manifest = JSON.parse(unzip(archive.path, 'manifest.json')) as MultiProjectBackupManifest;
    expect(manifest.projects.find(project => project.id === first.id)?.name).toBe('first selected');
    expect(manifest.projects.find(project => project.id === second.id)?.name).toBe('second selected');
    expect(manifest.tasks.find(selectedTask => selectedTask.id === 'first-task')?.note).toBe('original note first-task');
    expect(manifest.tasks.find(selectedTask => selectedTask.id === 'second-task')?.note).toBe('original note second-task');
    expect(unzip(archive.path, 'files/first-file.txt')).toBe('bytes of first-file');
    expect(unzip(archive.path, 'files/second-file.txt')).toBe('bytes of second-file');
    archive.cleanup();
  });

  it('writes shared legacy attachments once when their owner occurs in several selected projects', async () => {
    const first = projects.insert('first selected');
    const second = projects.insert('second selected');
    task('first-task', first.id, null, 'yunxiao:shared');
    task('second-task', second.id);
    db.exec('DROP INDEX tasks_external');
    db.prepare('UPDATE tasks SET external_id = ? WHERE id = ?').run('yunxiao:shared', 'second-task');
    const shared = await file('shared-file', 'yunxiao:shared', 'txt');

    const archive = await createBackupArchive(db, blobs, [first.id, second.id], { tempDirectory: scratch });
    const manifest = JSON.parse(unzip(archive.path, 'manifest.json')) as MultiProjectBackupManifest;
    expect(manifest.tasks).toHaveLength(2);
    expect(manifest.files).toEqual([{ ...shared, path: 'files/shared-file.txt' }]);
    expect(unzip(archive.path, 'files/shared-file.txt')).toBe('bytes of shared-file');
    const names = execFileSync('unzip', ['-Z1', archive.path], { encoding: 'utf8' }).trim().split('\n');
    expect(names.sort()).toEqual(['README.txt', 'files/shared-file.txt', 'manifest.json']);
    archive.cleanup();
  });

  it('rejects the entire selection if any project is missing before attempting attachment copies', async () => {
    const project = projects.insert('selected'); task('selected-task', project.id);
    files.insert({ id: 'missing-blob', owner: 'selected-task', source_key: 'missing', name: 'missing.txt', suffix: 'txt', size: 1, kind: 'attachment' });

    await expect(createBackupArchive(db, blobs, [project.id, `${project.id}-missing`], { tempDirectory: scratch })).rejects.toMatchObject({ status: 404, code: 'NOT_FOUND' });
    expect(readdirSync(scratch)).toEqual([]);
    expect(db.inTransaction).toBe(false);
  });

  it('cleans all selected snapshots when an attachment from one selected project is missing', async () => {
    const first = projects.insert('first selected');
    const second = projects.insert('second selected');
    task('first-task', first.id); task('second-task', second.id);
    await file('first-file', 'first-task', 'txt');
    await file('second-file', 'second-task', 'txt');
    files.insert({ id: 'missing-blob', owner: 'second-task', source_key: 'missing', name: 'missing.txt', suffix: 'txt', size: 1, kind: 'attachment' });

    await expect(createBackupArchive(db, blobs, [first.id, second.id], { tempDirectory: scratch })).rejects.toMatchObject({ code: 'ENOENT' });
    expect(readdirSync(scratch)).toEqual([]);
    expect(db.inTransaction).toBe(false);
  });

  it('keeps the original manifest format when a selection contains one unique project', async () => {
    const project = projects.insert('selected'); task('selected-task', project.id);
    const archive = await createBackupArchive(db, blobs, [project.id, project.id], { tempDirectory: scratch });
    const manifest = JSON.parse(unzip(archive.path, 'manifest.json')) as BackupManifest;
    expect(manifest.version).toBe(1);
    expect(manifest.project).toEqual(project);
    expect(manifest.tasks).toEqual([tasks.get('selected-task')]);
    expect(manifest).not.toHaveProperty('projects');
    archive.cleanup();
  });

  it('rejects empty selections without leaving a temporary snapshot', async () => {
    await expect(createBackupArchive(db, blobs, [], { tempDirectory: scratch })).rejects.toMatchObject({ status: 400, code: 'VALIDATION' });
    expect(readdirSync(scratch)).toEqual([]);
  });

  it('includes raw project, complete parent/child/cloud tasks and owned files, excluding other project and configuration', async () => {
    const selected = projects.insert('https://cloud.example/project/raw-name');
    const other = projects.insert('private other project');
    const parent = task('parent', selected.id);
    const child = task('child', selected.id, parent.id);
    const cloud = task('cloud', selected.id, null, 'yunxiao:work-item');
    task('other', other.id);
    db.prepare('UPDATE tasks SET completed_at = ? WHERE id = ?').run('2026-10-09T11:12:13Z', child.id);
    const attachment = await file('attachment', parent.id, 'pdf');
    const image = await file('image', 'yunxiao:work-item', 'png', 'image');
    await file('private', 'other', 'txt');
    writeFileSync(join(dir, 'config.json'), '{"secret":"never-upload-this"}');
    const transactionChecks: boolean[] = [];
    const originalPath = blobs.path;
    vi.spyOn(blobs, 'path').mockImplementation((id, suffix) => {
      transactionChecks.push(db.inTransaction);
      return originalPath(id, suffix);
    });

    const archive = await createBackupArchive(db, blobs, selected.id, { tempDirectory: scratch });
    const manifestText = unzip(archive.path, 'manifest.json');
    const manifest = JSON.parse(manifestText) as BackupManifest;
    expect(manifest.version).toBe(1);
    expect(manifest.project).toEqual(selected);
    expect(manifest.tasks).toEqual([tasks.get(parent.id), tasks.get(child.id), tasks.get(cloud.id)]);
    expect(manifest.files).toEqual([
      { ...attachment, path: 'files/attachment.pdf' },
      { ...image, path: 'files/image.png' },
    ]);
    expect(unzip(archive.path, 'files/attachment.pdf')).toBe('bytes of attachment');
    expect(unzip(archive.path, 'files/image.png')).toBe('bytes of image');
    const names = execFileSync('unzip', ['-Z1', archive.path], { encoding: 'utf8' }).trim().split('\n');
    expect(names.sort()).toEqual(['README.txt', 'files/attachment.pdf', 'files/image.png', 'manifest.json']);
    expect(manifestText).not.toMatch(/private other project|never-upload-this|config\.json/);
    expect(transactionChecks).toEqual([true, true]);
    expect(db.inTransaction).toBe(false);
    archive.cleanup(); archive.cleanup();
    expect(existsSync(dirname(archive.path))).toBe(false);
  });

  it('freezes metadata and copies file bytes synchronously before compression yields', async () => {
    const project = projects.insert('selected'); task('one', project.id);
    await file('one-file', 'one', 'txt');
    const pending = createBackupArchive(db, blobs, project.id, { tempDirectory: scratch });
    projects.rename(project.id, 'changed'); tasks.update('one', { note: 'changed after snapshot' });
    writeFileSync(blobs.path('one-file', 'txt'), 'changed after snapshot');
    const archive = await pending;
    const manifest = JSON.parse(unzip(archive.path, 'manifest.json')) as BackupManifest;
    expect(manifest.project.name).toBe('selected');
    expect(manifest.tasks[0]?.note).toBe('original note one');
    expect(unzip(archive.path, 'files/one-file.txt')).toBe('bytes of one-file');
    archive.cleanup();
  });

  it('deduplicates files when several selected tasks use the same owner key', async () => {
    const project = projects.insert('selected');
    task('one', project.id, null, 'yunxiao:shared');
    task('two', project.id);
    // Legacy databases can contain shared ownership even though newly inserted external IDs are unique.
    db.exec('DROP INDEX tasks_external');
    db.prepare('UPDATE tasks SET external_id = ? WHERE id = ?').run('yunxiao:shared', 'two');
    await file('shared', 'yunxiao:shared', null);
    const archive = await createBackupArchive(db, blobs, project.id, { tempDirectory: scratch });
    const manifest = JSON.parse(unzip(archive.path, 'manifest.json')) as BackupManifest;
    expect(manifest.files).toHaveLength(1);
    expect(unzip(archive.path, 'files/shared')).toBe('bytes of shared');
    archive.cleanup();
  });

  it('fails rather than uploading an incomplete archive when an owned blob is missing, and cleans scratch', async () => {
    const project = projects.insert('selected'); task('one', project.id);
    await file('first', 'one', 'txt');
    files.insert({ id: 'missing', owner: 'one', source_key: 'missing', name: 'missing.pdf', suffix: 'pdf', size: 1, kind: 'attachment' });
    await expect(createBackupArchive(db, blobs, project.id, { tempDirectory: scratch })).rejects.toThrow();
    expect(readdirSync(scratch)).toEqual([]);
    expect(db.inTransaction).toBe(false);
  });

  it('permits file-free projects without blob storage but rejects attachments without storage', async () => {
    const project = projects.insert('selected'); task('one', project.id);
    const archive = await createBackupArchive(db, undefined, project.id, { tempDirectory: scratch });
    archive.cleanup();
    files.insert({ id: 'missing', owner: 'one', source_key: 'missing', name: 'missing.pdf', suffix: 'pdf', size: 1, kind: 'attachment' });
    await expect(createBackupArchive(db, undefined, project.id, { tempDirectory: scratch })).rejects.toThrow();
    expect(readdirSync(scratch)).toEqual([]);
  });

  it('treats a compression input warning as a failure and removes the partial ZIP', async () => {
    const project = projects.insert('selected'); task('one', project.id);
    await file('one-file', 'one', 'txt');
    const pending = createBackupArchive(db, blobs, project.id, { tempDirectory: scratch });
    const snapshotDirectory = join(scratch, readdirSync(scratch)[0]!);
    rmSync(join(snapshotDirectory, 'files', 'one-file.txt'));
    await expect(pending).rejects.toThrow();
    expect(readdirSync(scratch)).toEqual([]);
  });

  it('reports missing projects and prevents file IDs from escaping the ZIP files directory', async () => {
    await expect(createBackupArchive(db, blobs, 'missing', { tempDirectory: scratch })).rejects.toMatchObject({ status: 404, code: 'NOT_FOUND' });
    const project = projects.insert('selected'); task('one', project.id);
    files.insert({ id: '../escape', owner: 'one', source_key: 'escape', name: 'unsafe.pdf', suffix: 'pdf', size: 1, kind: 'attachment' });
    await expect(createBackupArchive(db, blobs, project.id, { tempDirectory: scratch })).rejects.toThrow();
    expect(readdirSync(scratch)).toEqual([]);
  });
});
