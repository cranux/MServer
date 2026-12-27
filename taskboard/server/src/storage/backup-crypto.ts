import { createCipheriv, createDecipheriv, randomBytes, scrypt as scryptCallback, type ScryptOptions } from 'node:crypto';
import { open, rm, type FileHandle } from 'node:fs/promises';
import { BACKUP_HEADER_BYTES, chunkNonce, DEFAULT_BACKUP_KDF, encodeBackupHeader, NONCE_PREFIX_BYTES, parseBackupHeader, SALT_BYTES, TAG_BYTES, type BackupHeader, type BackupKdfParams } from '../logic/backup-crypto.js';

/** GCM 分不清「密码错」和「文件被改」，两种情况只给同一个结论。 */
export class BackupDecryptError extends Error {
  constructor() { super('无法解密：密码不对或文件已损坏'); this.name = 'BackupDecryptError'; }
}

function deriveKey(password: string, header: BackupHeader): Promise<Buffer> {
  const N = 2 ** header.log2N;
  // Node 默认 32 MiB 上限不够 N=2^17；scrypt 约占 128·N·r 字节。
  const options: ScryptOptions = { N, r: header.r, p: header.p, maxmem: 256 * N * header.r };
  return new Promise((resolve, reject) => scryptCallback(password, header.salt, 32, options, (error, key) => error ? reject(error) : resolve(key)));
}

async function readExactly(file: FileHandle, buffer: Buffer, length: number, position: number): Promise<void> {
  let done = 0;
  while (done < length) {
    const { bytesRead } = await file.read(buffer, done, length - done, position + done);
    if (!bytesRead) throw new Error('Backup file changed while reading');
    done += bytesRead;
  }
}

/** 新建（0600、不覆盖）输出文件并写入；任何失败都删掉半成品。 */
async function writeNew(target: string, write: (output: FileHandle) => Promise<void>): Promise<void> {
  const output = await open(target, 'wx', 0o600);
  try {
    await write(output);
    await output.close();
  } catch (error) {
    await output.close().catch(() => {});
    await rm(target, { force: true });
    throw error;
  }
}

/** ZIP → `.tbbak`：按块 AES-256-GCM，块 nonce 绑定序号与「最后一块」标记，文件头作为附加认证数据。 */
export async function encryptBackupFile(source: string, target: string, password: string, kdf: BackupKdfParams = DEFAULT_BACKUP_KDF): Promise<void> {
  const header: BackupHeader = { ...kdf, salt: randomBytes(SALT_BYTES), noncePrefix: randomBytes(NONCE_PREFIX_BYTES) };
  const headerBytes = encodeBackupHeader(header);
  const key = await deriveKey(password, header);
  const chunk = 2 ** header.log2Chunk;
  const input = await open(source, 'r');
  try {
    const size = (await input.stat()).size;
    const count = Math.max(1, Math.ceil(size / chunk));
    await writeNew(target, async output => {
      await output.write(headerBytes);
      const buffer = Buffer.allocUnsafe(chunk);
      for (let index = 0; index < count; index++) {
        const length = Math.min(chunk, size - index * chunk);
        await readExactly(input, buffer, length, index * chunk);
        const cipher = createCipheriv('aes-256-gcm', key, chunkNonce(header.noncePrefix, index, index === count - 1));
        cipher.setAAD(headerBytes);
        await output.write(Buffer.concat([cipher.update(buffer.subarray(0, length)), cipher.final(), cipher.getAuthTag()]));
      }
    });
  } finally { await input.close(); }
}

/** `.tbbak` → ZIP：逐块认证后才写出；失败时不留下任何明文。 */
export async function decryptBackupFile(source: string, target: string, password: string): Promise<void> {
  const input = await open(source, 'r');
  try {
    const size = (await input.stat()).size;
    const headerBytes = Buffer.alloc(BACKUP_HEADER_BYTES);
    const { bytesRead } = await input.read(headerBytes, 0, BACKUP_HEADER_BYTES, 0);
    const header = parseBackupHeader(headerBytes.subarray(0, bytesRead));
    const block = 2 ** header.log2Chunk + TAG_BYTES;
    const body = size - BACKUP_HEADER_BYTES;
    const count = Math.ceil(body / block);
    const lastLength = body - (count - 1) * block;
    if (body < TAG_BYTES || lastLength < TAG_BYTES) throw new BackupDecryptError();
    const key = await deriveKey(password, header);
    await writeNew(target, async output => {
      const buffer = Buffer.allocUnsafe(block);
      for (let index = 0; index < count; index++) {
        const last = index === count - 1;
        const length = last ? lastLength : block;
        await readExactly(input, buffer, length, BACKUP_HEADER_BYTES + index * block);
        const decipher = createDecipheriv('aes-256-gcm', key, chunkNonce(header.noncePrefix, index, last));
        decipher.setAAD(headerBytes);
        decipher.setAuthTag(buffer.subarray(length - TAG_BYTES, length));
        let plain: Buffer;
        try { plain = Buffer.concat([decipher.update(buffer.subarray(0, length - TAG_BYTES)), decipher.final()]); }
        catch { throw new BackupDecryptError(); }
        await output.write(plain);
      }
    });
  } finally { await input.close(); }
}
