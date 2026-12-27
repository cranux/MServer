import { open as openFile, rm } from 'node:fs/promises';
import type { Readable } from 'node:stream';
import { Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import yauzl, { type Entry, type ZipFile } from 'yauzl';
import { MAX_MANIFEST_BYTES, MAX_RESTORE_BYTES } from '../logic/backup-restore.js';

export interface ExtractRequest { path: string; target: string }
export interface BackupZipReader {
  /** manifest.json 解析后的原始值，交给 logic 校验 */
  manifest: unknown;
  /** 只解出列出的条目；总量不超过上限，实际字节须与条目头一致；目标文件必须不存在。 */
  extract(requests: readonly ExtractRequest[], limit?: number): Promise<void>;
  close(): void;
}

const invalid = (reason: string) => new Error(`备份内容无效：${reason}`);

function openZip(path: string): Promise<ZipFile> {
  return new Promise((resolve, reject) => yauzl.open(path, { lazyEntries: true, autoClose: false, validateEntrySizes: true }, (error, zip) => error || !zip ? reject(invalid('ZIP 文件损坏')) : resolve(zip)));
}
function readEntries(zip: ZipFile): Promise<Map<string, Entry>> {
  return new Promise((resolve, reject) => {
    const entries = new Map<string, Entry>();
    zip.on('entry', (entry: Entry) => {
      if (entries.has(entry.fileName)) { reject(invalid('ZIP 条目重复')); return; }
      entries.set(entry.fileName, entry);
      zip.readEntry();
    });
    zip.on('end', () => resolve(entries));
    zip.on('error', () => reject(invalid('ZIP 文件损坏')));
    zip.readEntry();
  });
}
function openEntry(zip: ZipFile, entry: Entry): Promise<Readable> {
  return new Promise((resolve, reject) => zip.openReadStream(entry, (error, stream) => error || !stream ? reject(invalid('ZIP 文件损坏')) : resolve(stream)));
}
/** 实际字节数再核对一次：不依赖条目头里声明的大小。 */
function counter(limit: number, onLimit: () => Error) {
  let seen = 0;
  return new Transform({
    transform(chunk: Buffer, _encoding, done) {
      seen += chunk.length;
      done(seen > limit ? onLimit() : null, chunk);
    },
  });
}

/** 打开备份 ZIP 并读出 manifest.json。从不按包里的路径写盘。 */
export async function openBackupZip(path: string, options: { maxManifestBytes?: number } = {}): Promise<BackupZipReader> {
  const maxManifest = options.maxManifestBytes ?? MAX_MANIFEST_BYTES;
  const zip = await openZip(path);
  try {
    const entries = await readEntries(zip);
    const manifestEntry = entries.get('manifest.json');
    if (!manifestEntry) throw invalid('缺少 manifest.json');
    if (manifestEntry.uncompressedSize > maxManifest) throw invalid('manifest.json 过大');
    const chunks: Buffer[] = [];
    try {
      await pipeline(await openEntry(zip, manifestEntry), counter(maxManifest, () => invalid('manifest.json 过大')), async function* (source: AsyncIterable<Buffer>) {
        for await (const chunk of source) chunks.push(chunk);
      });
    } catch (error) {
      throw error instanceof Error && error.message.startsWith('备份内容无效') ? error : invalid('ZIP 文件损坏');
    }
    let manifest: unknown;
    try { manifest = JSON.parse(Buffer.concat(chunks).toString('utf8')); } catch { throw invalid('manifest.json 无法解析'); }

    return {
      manifest,
      async extract(requests, limit = MAX_RESTORE_BYTES) {
        let total = 0;
        for (const request of requests) {
          const entry = entries.get(request.path);
          if (!entry) throw invalid(`缺少附件 ${request.path}`);
          // 不与 manifest 记录的 size 比较：云效附件的 size 来自云效元数据，未必等于实际字节。
          total += entry.uncompressedSize;
          if (total > limit) throw new Error('备份内容过大');
        }
        for (const request of requests) {
          const entry = entries.get(request.path)!;
          const output = await openFile(request.target, 'wx', 0o600);
          try {
            await pipeline(await openEntry(zip, entry), counter(entry.uncompressedSize, () => invalid('附件大小不符')), output.createWriteStream());
          } catch (error) {
            await output.close().catch(() => {});
            await rm(request.target, { force: true });
            throw error instanceof Error && error.message.startsWith('备份内容无效') ? error : invalid('ZIP 文件损坏');
          }
        }
      },
      close: () => zip.close(),
    };
  } catch (error) {
    zip.close();
    throw error;
  }
}
