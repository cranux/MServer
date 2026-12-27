import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { backupFilename, type BackupConfig, type BackupConfigInput, type DropboxCredentials, type BackupRemote, type BackupSettingsRepository, type BackupState } from '../../src/logic/backup.js';
import { BackupService } from '../../src/service/backup.js';
import { decryptBackupFile } from '../../src/storage/backup-crypto.js';
import { BackupSettingsStore } from '../../src/storage/backup-settings.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb, type Db } from '../../src/store/db.js';
import { FileStore } from '../../src/store/files.js';
import { ProjectStore } from '../../src/store/projects.js';
import { TaskStore } from '../../src/store/tasks.js';

let db: Db;
let dir: string;
let blobs: ReturnType<typeof createBlobStore>;
let cfg: BackupConfig;
let state: BackupState;
let settings: BackupSettingsRepository;
let remote: BackupRemote;
let service: BackupService;
const ENCRYPTION = { password: 'test-backup-password', kdf: { log2N: 14, r: 8, p: 1, log2Chunk: 16 } };
/** 上传的是加密文件：解密到临时 ZIP 再检查内容。 */
async function plainZip(path: string): Promise<string> {
  const target = join(mkdtempSync(join(tmpdir(), 'tb-backup-plain-')), 'backup.zip');
  await decryptBackupFile(path, target, ENCRYPTION.password);
  return target;
}
beforeEach(() => {
  db = openDb(':memory:'); dir = mkdtempSync(join(tmpdir(), 'tb-backup-service-test-'));
  blobs = createBlobStore(dir);
  const project = new ProjectStore(db).insert('selected');
  new TaskStore(db).insert({ id: 'task', project_id: project.id, parent_id: null, title: 'original', note: '', status: 'todo', priority: 'medium', source: 'ai' });
  cfg = { provider: 'webdav', url: 'https://dav.example.com/', username: 'user', password: 'top-secret', refreshToken: 'refresh-secret', appKey: 'key', appSecret: 'app-secret', directory: 'TaskBoard', projectIds: [project.id], enabled: true, time: '03:00', instanceId: 'instance_A' };
  state = {};
  settings = {
    load: vi.fn(() => cfg),
    save: vi.fn((input: BackupConfigInput, credentials?: DropboxCredentials) => { cfg = { ...cfg, ...input, ...credentials }; return cfg; }),
    loadState: vi.fn(() => structuredClone(state)),
    saveState: vi.fn((next: BackupState) => { state = structuredClone(next); }),
  };
  remote = {
    upload: vi.fn(async () => {}),
    list: vi.fn(async () => vi.mocked(remote.upload).mock.calls.map(([name]) => name)),
    download: vi.fn(async () => {}),
    remove: vi.fn(async () => {}),
  };
  service = new BackupService(db, blobs, settings, () => remote, ENCRYPTION);
});
afterEach(() => { vi.useRealTimers(); db.close(); rmSync(dir, { recursive: true, force: true }); });
const input = (): BackupConfigInput => {
  const { instanceId: _instance, refreshToken: _refresh, appSecret: _secret, ...rest } = cfg;
  return rest;
};

describe('BackupService', () => {
  it('creates a single archive containing every selected project and records the canonical set', async () => {
    const selected = cfg.projectIds[0]!;
    const second = new ProjectStore(db).insert('second selected');
    const excluded = new ProjectStore(db).insert('excluded');
    new TaskStore(db).insert({ id: 'second-task', project_id: second.id, parent_id: null, title: 'second original', note: '', status: 'todo', priority: 'medium', source: 'ai' });
    new TaskStore(db).insert({ id: 'private-task', project_id: excluded.id, parent_id: null, title: 'private', note: '', status: 'todo', priority: 'medium', source: 'ai' });
    cfg.projectIds = [second.id, selected, second.id];
    const archives: Buffer[] = [];
    vi.mocked(remote.upload).mockImplementation(async (_name, path) => {
      archives.push(readFileSync(path));
      const zip = await plainZip(path);
      const manifest = JSON.parse(execFileSync('unzip', ['-p', zip, 'manifest.json'], { encoding: 'utf8' }));
      expect(manifest.version).toBe(2);
      expect(manifest.projects.map((project: { id: string }) => project.id)).toEqual([selected, second.id].sort());
      expect(manifest.tasks.map((task: { id: string }) => task.id).sort()).toEqual(['second-task', 'task']);
    });
    const result = await service.run();
    expect(archives).toHaveLength(1);
    expect(result.projectIds).toEqual([selected, second.id].sort());
    expect(result).not.toHaveProperty('projectId');
    expect(service.status().lastRun).toEqual(result);
  });
  it('uploads a usable ZIP, records success and cleans the temporary ZIP after upload', async () => {
    await blobs.save('attachment', Buffer.from('kept attachment'), 'txt');
    new FileStore(db).insert({ id: 'attachment', owner: 'task', source_key: 'source', name: 'attachment.txt', suffix: 'txt', size: 15, kind: 'attachment' });
    let uploadedPath = '';
    vi.mocked(remote.upload).mockImplementation(async (name, path) => {
      expect(name).toMatch(/^taskboard-instance_A-/);
      uploadedPath = path;
      expect(existsSync(path)).toBe(true);
      const zip = await plainZip(path);
      const manifest = JSON.parse(execFileSync('unzip', ['-p', zip, 'manifest.json'], { encoding: 'utf8' }));
      expect(manifest.project.id).toBe(cfg.projectIds[0]!);
      expect(manifest.tasks[0].id).toBe('task');
      expect(execFileSync('unzip', ['-p', zip, 'files/attachment.txt'], { encoding: 'utf8' })).toBe('kept attachment');
    });
    const result = await service.run();
    expect(result).toMatchObject({ status: 'success', projectIds: cfg.projectIds });
    expect(state.lastRun).toEqual(result);
    expect(service.status()).toMatchObject({ running: false, lastRun: result });
    expect(existsSync(uploadedPath)).toBe(false);
  });

  it('uploads only an encrypted .tbbak: no project, task or attachment text in the uploaded bytes', async () => {
    await blobs.save('attachment', Buffer.from('kept attachment'), 'txt');
    new FileStore(db).insert({ id: 'attachment', owner: 'task', source_key: 'source', name: 'attachment.txt', suffix: 'txt', size: 15, kind: 'attachment' });
    let uploaded = Buffer.alloc(0);
    vi.mocked(remote.upload).mockImplementation(async (name, path) => {
      expect(name).toMatch(/\.tbbak$/);
      uploaded = readFileSync(path);
    });
    await service.run();
    expect(uploaded.subarray(0, 5).toString('latin1')).toBe('TBBAK');
    for (const plain of ['original', 'selected', 'kept attachment', 'manifest.json']) expect(uploaded.includes(Buffer.from(plain))).toBe(false);
  });

  it('deletes the old plaintext ZIPs of this combination once the encrypted backup is confirmed', async () => {
    const plain = backupFilename(cfg, new Date('2026-01-01T03:00:00.000Z'), 'abcdefgh').replace(/\.tbbak$/, '.zip');
    const otherCombination = plain.replace(cfg.projectIds[0]!, 'other-project');
    vi.mocked(remote.list).mockImplementation(async () => [plain, otherCombination, ...vi.mocked(remote.upload).mock.calls.map(([name]) => name)]);
    await service.run();
    expect(vi.mocked(remote.remove).mock.calls).toEqual([[plain]]);
  });

  it('refuses to run without a backup password and uploads nothing', async () => {
    service = new BackupService(db, blobs, settings, () => remote, { password: '' });
    await expect(service.run()).rejects.toMatchObject({ code: 'VALIDATION', message: expect.stringContaining('backupPassword') });
    expect(remote.upload).not.toHaveBeenCalled();
  });

  it('allows saving a connection without projects while daily backup is off, but not running it', async () => {
    const status = service.configure({ ...input(), projectIds: [], enabled: false });
    expect(status.config?.projectIds).toEqual([]);
    await expect(service.run()).rejects.toMatchObject({ code: 'VALIDATION' });
    expect(remote.upload).not.toHaveBeenCalled();
  });

  it('keeps the latest three own ZIPs and ignores other prefixes, subdirectories and duplicate listing entries', async () => {
    const own = (day: number) => backupFilename(cfg, new Date(`2026-01-0${day}T03:00:00.000Z`), 'abcdefgh');
    const foreign = backupFilename({ ...cfg, instanceId: 'other-instance' }, new Date('2026-01-01T03:00:00.000Z'), 'abcdefgh');
    const foreignProject = backupFilename({ ...cfg, projectIds: ['other-project'] }, new Date('2026-01-01T03:00:00.000Z'), 'abcdefgh');
    vi.mocked(remote.list).mockImplementation(async () => [own(1), own(1), own(2), own(3), foreign, foreignProject, '../' + own(1), 'nested/' + own(1), own(1) + '.tmp', ...vi.mocked(remote.upload).mock.calls.map(([name]) => name)]);
    await service.run();
    expect(remote.remove).toHaveBeenCalledTimes(1);
    expect(remote.remove).toHaveBeenCalledWith(own(1));
    expect(vi.mocked(remote.upload).mock.invocationCallOrder[0]).toBeLessThan(vi.mocked(remote.list).mock.invocationCallOrder[0]!);
  });

  it('keeps all old backups when the cloud listing does not confirm the uploaded ZIP', async () => {
    const names = [1, 2, 3, 4].map(day => backupFilename(cfg, new Date(`2026-01-0${day}T03:00:00.000Z`), 'abcdefgh'));
    vi.mocked(remote.list).mockResolvedValue(names);
    await expect(service.run()).rejects.toMatchObject({ code: 'BACKUP_FAILED', status: 502 });
    expect(remote.remove).not.toHaveBeenCalled();
    expect(state.lastRun?.status).toBe('error');
  });

  it('does no retention on upload failure, cleans temporary files and records only a safe error message', async () => {
    let uploadedPath = '';
    vi.mocked(remote.upload).mockImplementation(async (_name, path) => {
      uploadedPath = path;
      throw new Error(`https://user:top-secret@host/?access_token=source-token refresh-secret app-secret private-source-token /private/data/config.json`);
    });
    await expect(service.run()).rejects.toMatchObject({ code: 'BACKUP_FAILED', status: 502 });
    expect(remote.list).not.toHaveBeenCalled(); expect(remote.remove).not.toHaveBeenCalled();
    expect(existsSync(uploadedPath)).toBe(false);
    expect(state.lastRun?.status).toBe('error');
    expect(JSON.stringify(service.status())).not.toMatch(/top-secret|source-token|refresh-secret|app-secret|private-source-token|private\/data/);
    expect(service.status().running).toBe(false);
  });

  it('does not upload if an attachment is missing and records the failure', async () => {
    new FileStore(db).insert({ id: 'missing', owner: 'task', source_key: 'source', name: 'missing.txt', suffix: 'txt', size: 1, kind: 'attachment' });
    await expect(service.run()).rejects.toMatchObject({ code: 'BACKUP_FAILED' });
    expect(remote.upload).not.toHaveBeenCalled(); expect(remote.remove).not.toHaveBeenCalled();
    expect(state.lastRun?.status).toBe('error');
  });

  it('cleans the ZIP and records a safe error if remote retention fails', async () => {
    vi.mocked(remote.list).mockImplementation(async () => [
      ...[1, 2, 3].map(day => backupFilename(cfg, new Date(`2026-01-0${day}T03:00:00.000Z`), 'abcdefgh')),
      ...vi.mocked(remote.upload).mock.calls.map(([name]) => name),
    ]);
    vi.mocked(remote.remove).mockRejectedValue(new Error('Authorization: Bearer private-retention-token'));
    await expect(service.run()).rejects.toMatchObject({ code: 'BACKUP_FAILED', status: 502 });
    expect(remote.remove).toHaveBeenCalledTimes(1);
    expect(existsSync(vi.mocked(remote.upload).mock.calls[0]![1])).toBe(false);
    expect(state.lastRun?.status).toBe('error');
    expect(JSON.stringify(state)).not.toContain('private-retention-token');
    expect(service.status().running).toBe(false);
  });

  it('rejects concurrent runs and configuration changes, then clears busy state', async () => {
    let release!: () => void;
    const waiting = new Promise<void>(resolve => { release = resolve; });
    vi.mocked(remote.upload).mockImplementation(async () => waiting);
    const running = service.run();
    expect(service.status().running).toBe(true);
    await expect(service.run()).rejects.toMatchObject({ code: 'BACKUP_BUSY', status: 409 });
    expect(() => service.configure(input())).toThrowError(expect.objectContaining({ code: 'BACKUP_BUSY', status: 409 }));
    release(); await running;
    expect(service.status().running).toBe(false);
    await service.run(); expect(remote.upload).toHaveBeenCalledTimes(2);
  });

  it('validates selected projects before saving and delegates unchanged secret preservation to settings', () => {
    expect(() => service.configure({ ...input(), projectIds: ['missing'] })).toThrowError(expect.objectContaining({ code: 'NOT_FOUND', status: 404 }));
    expect(settings.save).not.toHaveBeenCalled();
    const { password: _password, ...publicInput } = input();
    const status = service.configure(publicInput);
    expect(settings.save).toHaveBeenCalledWith(publicInput, undefined);
    expect(status.config?.hasPassword).toBe(true);
    expect(JSON.stringify(status)).not.toContain('top-secret');
    expect(status.timeZone).toBe(Intl.DateTimeFormat().resolvedOptions().timeZone);
    expect(status.nextRun).not.toBeNull();
  });
  it('validates an authorization snapshot without saving, then saves the Refresh token only through configure', () => {
    const dropbox: BackupConfigInput = { ...input(), provider: 'dropbox', url: '', username: '', password: undefined, appKey: 'public-key' };
    expect(() => service.validateConfiguration({ ...dropbox, projectIds: ['missing'] })).toThrowError(expect.objectContaining({ code: 'NOT_FOUND' }));
    expect(service.validateConfiguration(dropbox)).toEqual(cfg.projectIds);
    expect(settings.save).not.toHaveBeenCalled();
    const status = service.configure(dropbox, { refreshToken: 'pkce-refresh' });
    expect(settings.save).toHaveBeenCalledWith(dropbox, { refreshToken: 'pkce-refresh' });
    expect(status.config).toMatchObject({ provider: 'dropbox', hasRefreshToken: true });
    expect(JSON.stringify(status)).not.toContain('pkce-refresh');
  });
  it('rejects missing members and empty selections before changing saved settings', () => {
    expect(() => service.configure({ ...input(), projectIds: [cfg.projectIds[0]!, 'missing'] })).toThrowError(expect.objectContaining({ code: 'NOT_FOUND', status: 404 }));
    expect(() => service.configure({ ...input(), projectIds: [] })).toThrowError(expect.objectContaining({ code: 'VALIDATION', status: 400 }));
    expect(service.status().config?.projectIds).toEqual(cfg.projectIds);
    expect(settings.save).not.toHaveBeenCalled();
  });

  it('permits disabling a deleted saved set but rejects changing or enabling that missing selection', () => {
    const first = cfg.projectIds[0]!;
    const second = new ProjectStore(db).insert('second');
    cfg.projectIds = [first, second.id].sort();
    new ProjectStore(db).remove(second.id);
    expect(service.configure({ ...input(), projectIds: [second.id, first, first], enabled: false }).config?.enabled).toBe(false);
    expect(() => service.configure({ ...input(), projectIds: [second.id], enabled: false })).toThrowError(expect.objectContaining({ code: 'NOT_FOUND' }));
    expect(() => service.configure({ ...input(), enabled: true })).toThrowError(expect.objectContaining({ code: 'NOT_FOUND' }));
  });

  it('fails the whole backup when any selected project is missing', async () => {
    cfg.projectIds.push('missing');
    await expect(service.run()).rejects.toMatchObject({ code: 'BACKUP_FAILED', status: 502 });
    expect(state.lastRun?.projectIds).toEqual([...cfg.projectIds].sort());
    expect(state.lastRun?.status).toBe('error');
    expect(remote.upload).not.toHaveBeenCalled();
    expect(remote.remove).not.toHaveBeenCalled();
  });

  it('requires configuration before creating an archive', async () => {
    vi.mocked(settings.load).mockReturnValue(null);
    expect(service.status()).toMatchObject({ config: null, nextRun: null });
    await expect(service.run()).rejects.toMatchObject({ code: 'VALIDATION', status: 400 });
    expect(remote.upload).not.toHaveBeenCalled();
    expect(service.status().running).toBe(false);
  });
});

describe('persistent daily scheduling', () => {
  it('does not run the same project set again when the selection is reordered or duplicated', async () => {
    const first = cfg.projectIds[0]!;
    const second = new ProjectStore(db).insert('second');
    cfg.projectIds = [first, second.id];
    await service.tick(new Date(2026, 9, 10, 3, 0));
    expect(state.lastRun?.status).toBe('success');
    const claim = state.lastScheduledKey;
    cfg.projectIds = [second.id, first, second.id];
    service = new BackupService(db, blobs, settings, () => remote, ENCRYPTION);
    await service.tick(new Date(2026, 9, 10, 4, 0));
    expect(state.lastScheduledKey).toBe(claim);
    expect(remote.upload).toHaveBeenCalledTimes(1);
    expect(state.lastRun?.projectIds).toEqual([first, second.id].sort());
  });

  it('keeps a legacy singleton daily claim after configuration and state migration', async () => {
    const settingsHome = join(dir, 'legacy-settings');
    const diskSettings = new BackupSettingsStore(settingsHome);
    diskSettings.save(input());
    diskSettings.saveState({ lastScheduledKey: `2026-10-10:03:00:${cfg.projectIds[0]!}` });
    service = new BackupService(db, blobs, new BackupSettingsStore(settingsHome), () => remote, ENCRYPTION);
    await service.tick(new Date(2026, 9, 10, 4, 0));
    expect(remote.upload).not.toHaveBeenCalled();
    expect(service.status().config?.projectIds).toEqual(cfg.projectIds);
  });
  it('persists the daily claim on disk across new settings and service instances', async () => {
    const settingsHome = join(dir, 'settings');
    const diskSettings = new BackupSettingsStore(settingsHome);
    diskSettings.save(input());
    service = new BackupService(db, blobs, diskSettings, () => remote, ENCRYPTION);
    await service.tick(new Date(2026, 9, 10, 4, 0));
    service = new BackupService(db, blobs, new BackupSettingsStore(settingsHome), () => remote, ENCRYPTION);
    await service.tick(new Date(2026, 9, 10, 5, 0));
    expect(remote.upload).toHaveBeenCalledTimes(1);
    expect(service.status().lastRun?.status).toBe('success');
    const savedState = readFileSync(join(settingsHome, 'backup-state.json'), 'utf8');
    expect(savedState).toContain(`2026-10-10:03:00:${cfg.projectIds[0]!}`);
    expect(savedState).not.toMatch(/top-secret|source-token|refresh-secret|app-secret/);
  });

  it('runs after the chosen local HH:mm, persists the claim before uploading and does not repeat after restart', async () => {
    cfg.time = '21:15';
    await service.tick(new Date(2026, 9, 10, 21, 14)); expect(remote.upload).not.toHaveBeenCalled();
    vi.mocked(remote.upload).mockImplementation(async () => {
      expect(state.lastScheduledKey).toBe(`2026-10-10:21:15:${cfg.projectIds[0]!}`);
    });
    await service.tick(new Date(2026, 9, 10, 22, 0));
    expect(remote.upload).toHaveBeenCalledTimes(1);
    service = new BackupService(db, blobs, settings, () => remote, ENCRYPTION);
    await service.tick(new Date(2026, 9, 10, 23, 59));
    expect(remote.upload).toHaveBeenCalledTimes(1);
    await service.tick(new Date(2026, 9, 11, 21, 15));
    expect(remote.upload).toHaveBeenCalledTimes(2);
  });

  it('does not retry failed automatic runs on the same day, while allowing manual retry', async () => {
    vi.mocked(remote.upload).mockRejectedValueOnce(new Error('failed'));
    await expect(service.tick(new Date(2026, 9, 10, 3, 0))).resolves.toBeUndefined();
    expect(state.lastRun?.status).toBe('error');
    service = new BackupService(db, blobs, settings, () => remote, ENCRYPTION);
    await service.tick(new Date(2026, 9, 10, 4, 0));
    expect(remote.upload).toHaveBeenCalledTimes(1);
    await service.run(); expect(remote.upload).toHaveBeenCalledTimes(2);
    expect(state.lastScheduledKey).toBe(`2026-10-10:03:00:${cfg.projectIds[0]!}`);
  });

  it('a manual run does not consume the daily schedule and a busy tick leaves the claim available', async () => {
    let release!: () => void;
    const waiting = new Promise<void>(resolve => { release = resolve; });
    vi.mocked(remote.upload).mockImplementationOnce(async () => waiting);
    const running = service.run();
    await service.tick(new Date(2026, 9, 10, 4, 0));
    expect(state.lastScheduledKey).toBeUndefined();
    release(); await running;
    expect(state.lastScheduledKey).toBeUndefined();
    await service.tick(new Date(2026, 9, 10, 4, 0));
    expect(remote.upload).toHaveBeenCalledTimes(2);
    expect(state.lastScheduledKey).toBe(`2026-10-10:03:00:${cfg.projectIds[0]!}`);
  });

  it('does not overlap scheduler ticks or run disabled schedules', async () => {
    cfg.enabled = false;
    await service.tick(new Date(2026, 9, 10, 4, 0)); expect(remote.upload).not.toHaveBeenCalled();
    cfg.enabled = true;
    await Promise.all([service.tick(new Date(2026, 9, 10, 4, 0)), service.tick(new Date(2026, 9, 10, 4, 0))]);
    expect(remote.upload).toHaveBeenCalledTimes(1);
  });
});
