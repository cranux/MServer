import { randomBytes } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, statSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';

export interface BlobStore {
  save(id: string, bytes: Uint8Array, suffix?: string | null): Promise<void>;
  /** 落地路径；带扩展名，方便本机的工具（编辑器 / AI 的读文件能力）直接打开 */
  path(id: string, suffix?: string | null): string;
  exists(id: string, suffix?: string | null): boolean;
  read(id: string, suffix?: string | null): Buffer;
  size(id: string, suffix?: string | null): number;
  /** 补扩展名：老数据存的是纯 id */
  rename(id: string, suffix: string): void;
  /** 恢复：把本机已有文件复制到位（先写临时名再改名，不留半截文件）。 */
  adopt(id: string, suffix: string | null, sourcePath: string): void;
  /** 删掉落地文件（带后缀与纯 id 两种名字都清）；不存在时静默，其他磁盘错误只记日志——库已提交，不能回滚 */
  delete(id: string, suffix?: string | null): void;
}

/** 本地文件存储：附件与图片的字节都落在 ~/.taskboard/files 下，按文件 id 命名。 */
export function createBlobStore(dir: string): BlobStore {
  mkdirSync(dir, { recursive: true });
  const clean = (suffix?: string | null) => (suffix ?? '').replace(/^\.+/, '').replace(/[^A-Za-z0-9]/g, '').toLowerCase();
  const named = (id: string, suffix?: string | null) => {
    const ext = clean(suffix);
    return join(dir, ext ? `${id}.${ext}` : id);
  };
  /** 先看带扩展名的，再退回纯 id（老数据） */
  const path = (id: string, suffix?: string | null) => {
    const withExt = named(id, suffix);
    return existsSync(withExt) || !existsSync(join(dir, id)) ? withExt : join(dir, id);
  };
  return {
    path,
    exists: (id, suffix) => existsSync(named(id, suffix)) || existsSync(join(dir, id)),
    read: (id, suffix) => readFileSync(path(id, suffix)),
    size: (id, suffix) => statSync(path(id, suffix)).size,
    save: async (id, bytes, suffix) => { await writeFile(named(id, suffix), bytes); },
    delete: (id, suffix) => {
      for (const p of [named(id, suffix), join(dir, id)]) {
        try { rmSync(p, { force: true }); } catch (e) { console.warn(`[blobs] could not delete ${p}: ${e instanceof Error ? e.message : e}`); }
      }
    },
    adopt: (id, suffix, sourcePath) => {
      const target = named(id, suffix);
      const temp = `${target}.${randomBytes(6).toString('hex')}.tmp`;
      try { copyFileSync(sourcePath, temp); renameSync(temp, target); } finally { rmSync(temp, { force: true }); }
    },
    rename: (id, suffix) => {
      const bare = join(dir, id);
      const target = named(id, suffix);
      if (existsSync(bare) && !existsSync(target)) renameSync(bare, target);
    },
  };
}
