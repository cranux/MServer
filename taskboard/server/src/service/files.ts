import { nanoid } from 'nanoid';
import { MAX_INLINE_IMAGE_BYTES, MAX_INLINE_TEXT_BYTES, MAX_UPLOAD_BYTES, MIME, mediaKind, overLimit, ownerKey, parseFileId, suffixOf } from '../logic/files.js';
import type { FileKind } from '../logic/types.js';
import type { BlobStore } from '../storage/blobs.js';
import type { FileStore, StoredFile } from '../store/files.js';
import { AppError } from './errors.js';

type Owner = { id: string; external_id: string | null };
export type LocatedFile = StoredFile & { path: string };
/** 给 AI 读的内容：只有图片与文本两种，其余类型在这里就被拦下。 */
export type FileContent = { id: string; name: string; kind: 'image' | 'text'; mime: string; bytes: Buffer };
const INLINE_LIMIT = { image: MAX_INLINE_IMAGE_BYTES, text: MAX_INLINE_TEXT_BYTES } as const;

/**
 * 任务文件的业务层：归属、上传、删除、回收、给 AI 读内容。
 * 只经 FileStore / BlobStore 出入；事件由调用方（任务 / 项目服务）发。
 */
export class FileService {
  constructor(private store: FileStore, private blobs?: BlobStore) {}

  listFor(task: Owner): StoredFile[] { return this.store.listByOwner(ownerKey(task)); }

  /** 行 + 落地路径；行或磁盘文件缺一个都算没有。 */
  find(id: string): LocatedFile | undefined { const f = this.store.get(id); return f && this.locate(f); }
  locate(f: StoredFile): LocatedFile | undefined {
    return this.blobs?.exists(f.id, f.suffix) ? { ...f, path: this.blobs.path(f.id, f.suffix) } : undefined;
  }
  file(id: string): LocatedFile {
    const f = this.find(id);
    if (!f) throw AppError.notFound('file');
    return f;
  }

  /** 按 id / 地址 / 路径读出内容：图片 ≤5MB、文本 ≤1MB，其余类型报错。 */
  read(ref: string): FileContent {
    const f = this.file(parseFileId(ref) ?? '');
    const suffix = f.suffix ?? suffixOf(f.name) ?? '';
    const kind = mediaKind(suffix);
    if (kind === 'other') throw AppError.validation(`"${f.name}" is not an image or text file`);
    const tooBig = overLimit(this.blobs!.size(f.id, f.suffix), INLINE_LIMIT[kind], `"${f.name}"`);
    if (tooBig) throw AppError.validation(tooBig);
    return { id: f.id, name: f.name, kind, mime: MIME[suffix] ?? 'application/octet-stream', bytes: this.blobs!.read(f.id, f.suffix) };
  }

  /** 上传：限大小 → 字节落盘 → 记录归属；写库失败就收回刚落盘的 blob。 */
  async attach(task: Owner, input: { name: string; bytes: Uint8Array; kind?: FileKind }): Promise<StoredFile> {
    if (!this.blobs) throw AppError.validation('file storage is not configured');
    const tooBig = overLimit(input.bytes.byteLength, MAX_UPLOAD_BYTES, 'file');
    if (tooBig) throw AppError.validation(tooBig);
    const id = nanoid();
    const suffix = suffixOf(input.name);
    await this.blobs.save(id, input.bytes, suffix);
    try {
      return this.store.insert({ id, owner: ownerKey(task), source_key: id, name: input.name, suffix, size: input.bytes.byteLength, kind: input.kind ?? 'attachment' });
    } catch (e) { this.blobs.delete(id, suffix); throw e; }
  }

  /** 删除一个文件；只认属于该任务的。 */
  detach(task: Owner, fileId: string): void {
    const f = this.store.get(fileId);
    if (!f || f.owner !== ownerKey(task)) throw AppError.notFound('file');
    this.store.remove(fileId);
    this.blobs?.delete(fileId, f.suffix);
  }

  /** 回收第一步：删掉这些任务的 files 行（在调用方事务内），返回被删的行给 purge。 */
  forget(tasks: Owner[]): StoredFile[] {
    const owned = tasks.flatMap(t => this.listFor(t));
    owned.forEach(f => this.store.remove(f.id));
    return owned;
  }
  /** 回收第二步：事务提交后清磁盘。 */
  purge(files: StoredFile[]): void { files.forEach(f => this.blobs?.delete(f.id, f.suffix)); }
}
