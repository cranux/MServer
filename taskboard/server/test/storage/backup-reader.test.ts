import { createWriteStream, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pipeline } from 'node:stream/promises';
import { ZipArchive } from 'archiver';
import { afterEach, describe, expect, it } from 'vitest';
import { createBackupArchive } from '../../src/storage/backup-archive.js';
import { openBackupZip } from '../../src/storage/backup-reader.js';
import { createBlobStore } from '../../src/storage/blobs.js';
import { openDb } from '../../src/store/db.js';
import { FileStore } from '../../src/store/files.js';
import { ProjectStore } from '../../src/store/projects.js';
import { TaskStore } from '../../src/store/tasks.js';

const dirs: string[] = [];
const dir = () => { const d = mkdtempSync(join(tmpdir(), 'tb-backup-reader-')); dirs.push(d); return d; };
afterEach(() => dirs.splice(0).forEach(d => rmSync(d, { recursive: true, force: true })));

async function zip(entries: Array<[string, string | Buffer]>): Promise<string> {
  const path = join(dir(), 'crafted.zip');
  const archive = new ZipArchive({ zlib: { level: 6 } });
  const writing = pipeline(archive, createWriteStream(path));
  for (const [name, content] of entries) archive.append(content, { name });
  await Promise.all([archive.finalize(), writing]);
  return path;
}

describe('backup ZIP reader', () => {
  it('reads the manifest and extracts listed attachments from a real backup archive', async () => {
    const db = openDb(':memory:');
    const blobs = createBlobStore(join(dir(), 'files'));
    const project = new ProjectStore(db).insert('selected');
    new TaskStore(db).insert({ id: 'task', project_id: project.id, parent_id: null, title: 't', note: '', status: 'todo', priority: 'medium', source: 'ai' });
    await blobs.save('attachment', Buffer.from('kept bytes'), 'txt');
    new FileStore(db).insert({ id: 'attachment', owner: 'task', source_key: 'attachment', name: 'a.txt', suffix: 'txt', size: 10, kind: 'attachment' });
    const archive = await createBackupArchive(db, blobs, [project.id]);
    try {
      const reader = await openBackupZip(archive.path);
      try {
        expect(reader.manifest).toMatchObject({ version: 1, project: { id: project.id }, files: [{ id: 'attachment', path: 'files/attachment.txt' }] });
        const target = join(dir(), 'out.txt');
        await reader.extract([{ path: 'files/attachment.txt', target }]);
        expect(readFileSync(target, 'utf8')).toBe('kept bytes');
      } finally { reader.close(); }
    } finally { archive.cleanup(); db.close(); }
  });

  it('rejects archives without a manifest, with duplicate entries, or with invalid JSON', async () => {
    await expect(openBackupZip(await zip([['README.txt', 'x']]))).rejects.toThrow('备份内容无效：缺少 manifest.json');
    await expect(openBackupZip(await zip([['manifest.json', '{}'], ['manifest.json', '{}']]))).rejects.toThrow('备份内容无效：ZIP 条目重复');
    await expect(openBackupZip(await zip([['manifest.json', '{not json']]))).rejects.toThrow('备份内容无效：manifest.json 无法解析');
  });

  it('rejects a manifest above the size limit and files that are not ZIP archives', async () => {
    await expect(openBackupZip(await zip([['manifest.json', JSON.stringify({ pad: 'x'.repeat(200) })]]), { maxManifestBytes: 100 })).rejects.toThrow('备份内容无效：manifest.json 过大');
    const junk = join(dir(), 'junk.zip'); writeFileSync(junk, 'PK\x03\x04 not really a zip');
    await expect(openBackupZip(junk)).rejects.toThrow('备份内容无效：ZIP 文件损坏');
  });

  it('extracts only listed entries, within the total limit, never over existing files', async () => {
    const reader = await openBackupZip(await zip([['manifest.json', '{}'], ['files/a.png', 'abcde']]));
    try {
      const out = dir();
      await expect(reader.extract([{ path: 'files/missing.png', target: join(out, 'm') }])).rejects.toThrow('备份内容无效：缺少附件 files/missing.png');
      await expect(reader.extract([{ path: 'files/a.png', target: join(out, 'b') }], 4)).rejects.toThrow('备份内容过大');
      expect(existsSync(join(out, 'b'))).toBe(false);
      // 云效附件记录的大小来自云效元数据，可能与实际字节不同：以包内实际内容为准，不做相等比较。
      await reader.extract([{ path: 'files/a.png', target: join(out, 'c') }]);
      expect(readFileSync(join(out, 'c'), 'utf8')).toBe('abcde');
      writeFileSync(join(out, 'exists'), 'keep');
      await expect(reader.extract([{ path: 'files/a.png', target: join(out, 'exists') }])).rejects.toThrow();
      expect(readFileSync(join(out, 'exists'), 'utf8')).toBe('keep');
    } finally { reader.close(); }
  });
});
