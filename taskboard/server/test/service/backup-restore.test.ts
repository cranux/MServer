import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BackupConfig, BackupRemote } from '../../src/logic/backup.js';
import { DownloadTooLargeError } from '../../src/integrations/backup.js';
import { backupFilename } from '../../src/logic/backup.js';
import { BackupService } from '../../src/service/backup.js';
import { BackupRestoreService } from '../../src/service/backup-restore.js';
import { EventBus } from '../../src/service/events.js';
import { FileService } from '../../src/service/files.js';
import { ProjectService } from '../../src/service/projects.js';
import { createBackupArchive } from '../../src/storage/backup-archive.js';
import { BackupSettingsStore } from '../../src/storage/backup-settings.js';
import { createBlobStore, type BlobStore } from '../../src/storage/blobs.js';
import { openDb, type Db } from '../../src/store/db.js';
import { FileStore } from '../../src/store/files.js';
import { ProjectStore } from '../../src/store/projects.js';
import { RestoreStore } from '../../src/store/restore.js';
import { TaskStore } from '../../src/store/tasks.js';

const PASSWORD = 'restore-test-password';
const KDF = { log2N: 14, r: 8, p: 1, log2Chunk: 16 };
let home: string; let temp: string; let db: Db; let blobs: BlobStore; let events: EventBus; let files: FileService;
let projects: ProjectService; let settings: BackupSettingsStore; let backup: BackupService; let restore: BackupRestoreService;
let now: number; let emitted: string[]; let listCalls: number;
const cloud = new Map<string, Buffer>();
const remote: BackupRemote = {
  upload: async (name, path) => { cloud.set(name, readFileSync(path)); },
  list: async () => { listCalls++; return [...cloud.keys()]; },
  download: async (name, path) => { writeFileSync(path, cloud.get(name)!, { flag: 'wx' }); },
  remove: async name => { cloud.delete(name); },
};
const restoreService = (password = PASSWORD, extra: Record<string, unknown> = {}) =>
  new BackupRestoreService({ db, blobs, settings, files, events, remoteFactory: () => remote, password, now: () => now, tempDirectory: temp, ...extra });

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), 'tb-restore-')); temp = join(home, 'tmp');
  mkdirSync(temp);
  db = openDb(':memory:'); blobs = createBlobStore(join(home, 'files')); events = new EventBus(); emitted = [];
  events.on(e => emitted.push(e.project_id));
  files = new FileService(new FileStore(db), blobs);
  projects = new ProjectService(new ProjectStore(db), events, new TaskStore(db), files);
  settings = new BackupSettingsStore(home);
  backup = new BackupService(db, blobs, settings, () => remote, { password: PASSWORD, kdf: KDF });
  now = Date.UTC(2026, 9, 10, 8, 0);
  restore = restoreService();
  cloud.clear(); listCalls = 0;
});
afterEach(() => { db.close(); rmSync(home, { recursive: true, force: true }); });

/** 项目：一个父任务 + 一个子任务 + 一个附件。 */
async function seed(name = 'Alpha') {
  const project = projects.create(name);
  const tasks = new TaskStore(db);
  tasks.insert({ id: 'parent-task', project_id: project.id, parent_id: null, title: 'Parent', note: 'see /api/files/attachment-id-000000000', status: 'doing', priority: 'high', source: 'human' });
  tasks.insert({ id: 'child-task', project_id: project.id, parent_id: 'parent-task', title: 'Child', note: '', status: 'todo', priority: 'low', source: 'ai' });
  await blobs.save('attachment-id-000000000', Buffer.from('original image'), 'png');
  new FileStore(db).insert({ id: 'attachment-id-000000000', owner: 'parent-task', source_key: 'k', name: 'shot.png', suffix: 'png', size: 14, kind: 'image' });
  return project;
}
function configure(projectIds: string[]) {
  backup.configure({ provider: 'webdav', url: 'https://dav.example.com/', username: 'u', password: 'p', appKey: '', directory: 'TaskBoard', projectIds, enabled: false, time: '03:00' });
}
async function backedUp(name = 'Alpha') {
  const project = await seed(name);
  configure([project.id]);
  const run = await backup.run();
  return { project, filename: run.filename! };
}
const snapshot = (projectId: string) => ({ project: new ProjectStore(db).getById(projectId), tasks: new TaskStore(db).listByProject(projectId) });
const stream = (bytes: Buffer) => new ReadableStream<Uint8Array>({ start(c) { c.enqueue(new Uint8Array(bytes)); c.close(); } });

describe('listing cloud backups', () => {
  const thrown = (fn: () => unknown) => { try { fn(); } catch (error) { return error; } };

  it('shows nothing until the user reads the cloud folder, and showing never touches the cloud', async () => {
    configure([(await seed()).id]);
    expect(restore.listRemote()).toEqual({ backups: null, listedAt: null });
    expect(listCalls).toBe(0);
  });

  it('reads encrypted TaskBoard backups on request, newest first, and remembers them across restarts', async () => {
    configure([(await seed()).id]);
    const own = backupFilename(settings.load()!, new Date('2026-10-01T03:00:00.000Z'), 'abcdefgh');
    const foreign = 'taskboard-other-host-set.abc-20261005T120000000Z-12345678.tbbak';
    for (const name of [own, foreign, 'unrelated.zip']) cloud.set(name, Buffer.from('x'));
    const expected = {
      listedAt: '2026-10-10T08:00:00.000Z',
      backups: [{ name: foreign, createdAt: '2026-10-05T12:00:00.000Z', local: false }, { name: own, createdAt: '2026-10-01T03:00:00.000Z', local: true }],
    };
    expect(await restore.refreshRemote()).toEqual(expected);
    expect(restoreService().listRemote()).toEqual(expected);
    expect(listCalls).toBe(1);
  });

  it('a successful backup updates the remembered list from its own listing, without the backups it removed', async () => {
    const project = await seed();
    configure([project.id]);
    const old = [1, 2, 3].map(day => backupFilename(settings.load()!, new Date(`2026-10-0${day}T03:00:00.000Z`), 'abcdefgh'));
    for (const name of old) cloud.set(name, Buffer.from('x'));
    const { filename } = await backup.run().then(run => ({ filename: run.filename! }));
    expect(listCalls).toBe(1);
    expect(restore.listRemote().backups?.map(b => b.name)).toEqual([filename, old[2], old[1]]);
  });

  it('forgets the list when the cloud folder changes and keeps it when a read fails', async () => {
    await backedUp();
    const remembered = restore.listRemote();
    expect(remembered.backups).toHaveLength(1);
    const failing = restoreService(PASSWORD, { remoteFactory: () => ({ ...remote, list: async () => { throw new Error('Authorization: Bearer private-token'); } }) });
    await expect(failing.refreshRemote()).rejects.toMatchObject({ code: 'BACKUP_FAILED', status: 502, message: expect.not.stringContaining('private-token') });
    expect(restore.listRemote()).toEqual(remembered);
    backup.configure({ provider: 'webdav', url: 'https://dav.example.com/', username: 'u', password: 'p', appKey: '', directory: 'Other', projectIds: [], enabled: false, time: '03:00' });
    expect(restore.listRemote()).toEqual({ backups: null, listedAt: null });
  });

  it('requires a configured cloud', async () => {
    expect(thrown(() => restore.listRemote())).toMatchObject({ code: 'VALIDATION' });
    await expect(restore.refreshRemote()).rejects.toMatchObject({ code: 'VALIDATION' });
  });
});

describe('restoring from the cloud', () => {
  it('brings back a deleted project with original ids, fields, subtasks and attachments', async () => {
    const { project, filename } = await backedUp();
    const before = snapshot(project.id);
    projects.remove(project.id);
    expect(blobs.exists('attachment-id-000000000', 'png')).toBe(false);
    const preview = await restore.prepareRemote(filename);
    expect(preview).toMatchObject({ encrypted: true, projects: [{ id: project.id, name: 'Alpha', finalName: 'Alpha', action: 'create', tasks: 2, files: 1 }] });
    emitted = [];
    const result = await restore.apply(preview.session, [project.id]);
    expect(result).toEqual({ projects: [{ id: project.id, name: 'Alpha', action: 'create' }] });
    expect(snapshot(project.id)).toEqual(before);
    expect(readFileSync(blobs.path('attachment-id-000000000', 'png'), 'utf8')).toBe('original image');
    expect(new FileStore(db).get('attachment-id-000000000')?.owner).toBe('parent-task');
    expect(emitted).toEqual([project.id]);
    expect(readdirSync(temp)).toEqual([]);
  });

  it('overwrites a project: later tasks and attachments disappear, the backup name returns', async () => {
    const { project, filename } = await backedUp();
    const before = snapshot(project.id);
    projects.rename(project.id, 'Renamed');
    new TaskStore(db).insert({ id: 'later', project_id: project.id, parent_id: null, title: 'Later', note: '', status: 'todo', priority: 'medium', source: 'human' });
    await blobs.save('later-file-00000000000', Buffer.from('later'), 'txt');
    new FileStore(db).insert({ id: 'later-file-00000000000', owner: 'later', source_key: 'later', name: 'l.txt', suffix: 'txt', size: 5, kind: 'attachment' });
    const preview = await restore.prepareRemote(filename);
    expect(preview.projects[0]).toMatchObject({ action: 'overwrite', finalName: 'Alpha' });
    await restore.apply(preview.session, [project.id]);
    expect(snapshot(project.id)).toEqual(before);
    expect(blobs.exists('later-file-00000000000', 'txt')).toBe(false);
    expect(new FileStore(db).get('later-file-00000000000')).toBeUndefined();
    expect(readFileSync(blobs.path('attachment-id-000000000', 'png'), 'utf8')).toBe('original image');
  });

  it('renames a restored project whose name is now used by another project', async () => {
    const { project, filename } = await backedUp();
    projects.remove(project.id);
    projects.create('Alpha');
    const preview = await restore.prepareRemote(filename);
    expect(preview.projects[0]).toMatchObject({ action: 'create', finalName: 'Alpha（恢复）' });
    await restore.apply(preview.session, [project.id]);
    expect(new ProjectStore(db).getById(project.id)?.name).toBe('Alpha（恢复）');
  });

  it('refuses unencrypted content from the cloud, even under an encrypted backup name', async () => {
    const { project, filename } = await backedUp();
    const archive = await createBackupArchive(db, blobs, [project.id]);
    cloud.set(filename, readFileSync(archive.path)); archive.cleanup();
    await expect(restore.prepareRemote(filename)).rejects.toMatchObject({ code: 'VALIDATION', message: expect.stringContaining('加密') });
    expect(readdirSync(temp)).toEqual([]);
  });

  it('reports a cloud backup above the size limit as too large', async () => {
    const { filename } = await backedUp();
    let limit: number | undefined;
    const big = restoreService(PASSWORD, { maxBackupBytes: 1234, remoteFactory: () => ({ ...remote, download: async (_name: string, _path: string, max?: number) => { limit = max; throw new DownloadTooLargeError(); } }) });
    await expect(big.prepareRemote(filename)).rejects.toMatchObject({ code: 'PAYLOAD_TOO_LARGE', status: 413 });
    expect(limit).toBe(1234);
  });

  it('only downloads names that look like TaskBoard backups and reports download failures safely', async () => {
    await backedUp();
    await expect(restore.prepareRemote('../config.json')).rejects.toMatchObject({ code: 'VALIDATION' });
    const failing = restoreService(PASSWORD, { remoteFactory: () => ({ ...remote, download: async () => { throw new Error('secret-password https://u:p@host'); } }) });
    const error = await failing.prepareRemote([...cloud.keys()][0]!).catch(e => e);
    expect(error).toMatchObject({ code: 'BACKUP_FAILED', status: 502 });
    expect(error.message).not.toContain('secret-password');
    expect(readdirSync(temp)).toEqual([]);
  });
});

describe('restoring an uploaded file', () => {
  it('accepts an encrypted backup file', async () => {
    const { project, filename } = await backedUp();
    projects.remove(project.id);
    const preview = await restore.prepareUpload(stream(cloud.get(filename)!));
    await restore.apply(preview.session, [project.id]);
    expect(new TaskStore(db).listByProject(project.id)).toHaveLength(2);
  });

  it('accepts a legacy plaintext ZIP', async () => {
    const project = await seed();
    const archive = await createBackupArchive(db, blobs, [project.id]);
    const bytes = readFileSync(archive.path); archive.cleanup();
    projects.remove(project.id);
    const preview = await restore.prepareUpload(stream(bytes));
    expect(preview.encrypted).toBe(false);
    await restore.apply(preview.session, [project.id]);
    expect(new ProjectStore(db).getById(project.id)?.name).toBe('Alpha');
  });

  it('rejects files that are not backups, oversized uploads and a wrong password without keeping temporary files', async () => {
    await expect(restore.prepareUpload(stream(Buffer.from('hello')))).rejects.toMatchObject({ code: 'VALIDATION', message: '不是有效的 TaskBoard 备份文件' });
    await expect(restoreService(PASSWORD, { maxBackupBytes: 3 }).prepareUpload(stream(Buffer.from('hello')))).rejects.toMatchObject({ code: 'PAYLOAD_TOO_LARGE', status: 413 });
    const { filename } = await backedUp();
    await expect(restoreService('another-password-xyz').prepareUpload(stream(cloud.get(filename)!))).rejects.toMatchObject({ code: 'VALIDATION', message: expect.stringContaining('backupPassword') });
    expect(readdirSync(temp)).toEqual([]);
  });
});

describe('applying a restore', () => {
  it('refuses blocked projects and selections outside the backup', async () => {
    const { project, filename } = await backedUp();
    projects.remove(project.id);
    const other = projects.create('Other');
    new TaskStore(db).insert({ id: 'parent-task', project_id: other.id, parent_id: null, title: 'taken', note: '', status: 'todo', priority: 'medium', source: 'human' });
    const preview = await restore.prepareRemote(filename);
    expect(preview.projects[0]!.blocked).toContain('1 个任务已属于其他项目');
    await expect(restore.apply(preview.session, [project.id])).rejects.toMatchObject({ code: 'VALIDATION' });
    await expect(restore.apply(preview.session, ['not-in-backup'])).rejects.toMatchObject({ code: 'VALIDATION' });
    expect(new ProjectStore(db).getById(project.id)).toBeUndefined();
  });

  it('blocks a project whose restored tasks would take over existing file rows', async () => {
    const { project, filename } = await backedUp();
    projects.remove(project.id);
    new FileStore(db).insert({ id: 'orphan-file-0000000000', owner: 'parent-task', source_key: 'k', name: 'o.png', suffix: 'png', size: 1, kind: 'image' });
    const preview = await restore.prepareRemote(filename);
    expect(preview.projects[0]!.blocked).toContain('附件');
  });

  it('rolls back the database and removes newly written attachments when the write fails, then allows a retry', async () => {
    const { project, filename } = await backedUp();
    projects.remove(project.id);
    const preview = await restore.prepareRemote(filename);
    const replace = vi.spyOn(RestoreStore.prototype, 'replace').mockImplementationOnce(() => { throw new Error('disk I/O error'); });
    await expect(restore.apply(preview.session, [project.id])).rejects.toMatchObject({ code: 'RESTORE_FAILED' });
    expect(new ProjectStore(db).getById(project.id)).toBeUndefined();
    expect(blobs.exists('attachment-id-000000000', 'png')).toBe(false);
    replace.mockRestore();
    await restore.apply(preview.session, [project.id]);
    expect(new TaskStore(db).listByProject(project.id)).toHaveLength(2);
    expect(blobs.exists('attachment-id-000000000', 'png')).toBe(true);
  });

  it('clears leftover decrypted files from a previous run when it starts', () => {
    mkdirSync(join(temp, 'taskboard-restore-stale'));
    writeFileSync(join(temp, 'taskboard-restore-stale', 'backup.zip'), 'decrypted');
    restoreService();
    expect(readdirSync(temp)).toEqual([]);
  });

  it('prepares one backup at a time', async () => {
    const { filename } = await backedUp();
    const first = restore.prepareRemote(filename);
    await expect(restore.prepareRemote(filename)).rejects.toMatchObject({ code: 'BACKUP_BUSY', status: 409 });
    await first;
  });

  it('expires previews after 30 minutes and removes their files', async () => {
    const { project, filename } = await backedUp();
    const preview = await restore.prepareRemote(filename);
    now += 30 * 60_000;
    await expect(restore.apply(preview.session, [project.id])).rejects.toMatchObject({ code: 'NOT_FOUND', status: 404 });
    expect(readdirSync(temp)).toEqual([]);
  });

  it('discards a preview on request and keeps at most three previews', async () => {
    const { filename } = await backedUp();
    const first = await restore.prepareRemote(filename);
    restore.discard(first.session);
    expect(readdirSync(temp)).toEqual([]);
    const sessions = [];
    for (let i = 0; i < 4; i++) sessions.push(await restore.prepareRemote(filename));
    expect(readdirSync(temp)).toHaveLength(3);
    await expect(restore.apply(sessions[0]!.session, ['x'])).rejects.toMatchObject({ code: 'NOT_FOUND' });
  });

  it('runs one restore at a time', async () => {
    const { project, filename } = await backedUp();
    const one = await restore.prepareRemote(filename);
    const two = await restore.prepareRemote(filename);
    const running = restore.apply(one.session, [project.id]);
    await expect(restore.apply(two.session, [project.id])).rejects.toMatchObject({ code: 'BACKUP_BUSY', status: 409 });
    await running;
    expect(existsSync(join(temp))).toBe(true);
  });

  it('does not touch disk files of projects that were not selected', async () => {
    const { project, filename } = await backedUp();
    const spy = vi.spyOn(blobs, 'delete');
    const preview = await restore.prepareRemote(filename);
    await restore.apply(preview.session, [project.id]);
    expect(spy).not.toHaveBeenCalled();
  });
});
