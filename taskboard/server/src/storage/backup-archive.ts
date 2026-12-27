import { copyFileSync, createWriteStream, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pipeline } from 'node:stream/promises';
import { ZipArchive } from 'archiver';
import { backupFileEntry } from '../logic/backup.js';
import type { Project, Task } from '../logic/types.js';
import { AppError } from '../service/errors.js';
import { BackupStore } from '../store/backup.js';
import type { Db } from '../store/db.js';
import type { StoredFile } from '../store/files.js';
import type { BlobStore } from './blobs.js';

export interface BackupManifest {
  version: 1;
  createdAt: string;
  project: Project;
  tasks: Task[];
  files: Array<StoredFile & { path: string }>;
}
export interface MultiProjectBackupManifest {
  version: 2;
  createdAt: string;
  projects: Project[];
  tasks: Task[];
  files: Array<StoredFile & { path: string }>;
}
type ArchiveManifest = BackupManifest | MultiProjectBackupManifest;
export interface BackupArchive { path: string; cleanup(): void }
export interface BackupArchiveOptions { tempDirectory?: string; createdAt?: Date }

function fileEntry(file: StoredFile): string {
  const entry = backupFileEntry(file);
  if (!entry) throw AppError.validation('备份附件标识无效');
  return entry;
}

function restoreReadme(version: ArchiveManifest['version']): string {
  const projectRows = version === 1 ? 'the original project row' : 'the selected project rows in projects';
  return `TaskBoard project backup — manifest version ${version}

manifest.json contains ${projectRows}, every selected-project task
(including child tasks), and owned attachment/image metadata. Each file's path
points to its bytes within this ZIP. Each task's project_id identifies its project.
Preserve project IDs, task IDs, parent_id, external_id,
file IDs and owner keys together when restoring the project into TaskBoard.
Task notes may reference local /api/files/<id> URLs; the corresponding file IDs
are preserved. This archive contains no runtime database or server configuration.
A restore interface is not included in this release.
`;
}

async function writeZip(path: string, snapshotDir: string, manifest: ArchiveManifest): Promise<void> {
  const archive = new ZipArchive({ zlib: { level: 6 } });
  const output = createWriteStream(path, { flags: 'wx', mode: 0o600 });
  // Archiver normally treats missing input files as warnings; incomplete backups must fail.
  archive.on('warning', error => archive.destroy(error));
  const writing = pipeline(archive, output);
  archive.append(JSON.stringify(manifest, null, 2) + '\n', { name: 'manifest.json' });
  archive.append(restoreReadme(manifest.version), { name: 'README.txt' });
  for (const file of manifest.files) archive.file(join(snapshotDir, file.path), { name: file.path });
  try {
    await Promise.all([archive.finalize(), writing]);
  } catch (error) {
    archive.abort(); archive.destroy(); output.destroy();
    // Wait for file handles to close before removing the temporary directory.
    await writing.catch(() => {});
    throw error;
  }
}

/** Capture metadata and blob bytes before the first asynchronous compression step. */
export async function createBackupArchive(db: Db, blobs: BlobStore | undefined, projectIds: string | readonly string[], options: BackupArchiveOptions = {}): Promise<BackupArchive> {
  const selectedIds = [...new Set(typeof projectIds === 'string' ? [projectIds] : projectIds)].sort();
  if (!selectedIds.length) throw AppError.validation('请选择备份项目');
  const snapshotDir = mkdtempSync(join(options.tempDirectory ?? tmpdir(), 'taskboard-backup-'));
  const cleanup = () => rmSync(snapshotDir, { recursive: true, force: true });
  try {
    const manifest = new BackupStore(db).captureMany<ArchiveManifest>(selectedIds, snapshot => {
      const copiedFiles = snapshot.files.map(file => ({ ...file, path: fileEntry(file) }));
      if (copiedFiles.length) mkdirSync(join(snapshotDir, 'files'));
      for (const file of copiedFiles) {
        if (!blobs) throw AppError.validation('备份附件需要配置本机文件存储');
        copyFileSync(blobs.path(file.id, file.suffix), join(snapshotDir, file.path));
      }
      const metadata = { createdAt: (options.createdAt ?? new Date()).toISOString(), tasks: snapshot.tasks, files: copiedFiles };
      return snapshot.projects.length === 1
        ? { version: 1, ...metadata, project: snapshot.projects[0]! }
        : { version: 2, ...metadata, projects: snapshot.projects };
    });
    if (!manifest) throw AppError.notFound('project');
    const path = join(snapshotDir, 'backup.zip');
    await writeZip(path, snapshotDir, manifest);
    return { path, cleanup };
  } catch (error) {
    cleanup();
    throw error;
  }
}
