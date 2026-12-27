/**
 * `.tbbak` 加密备份格式（纯函数部分）：文件头编解码、参数范围、块 nonce、格式识别。
 * 布局见 docs/backup.md 的「文件格式」。
 */
export interface BackupKdfParams { log2N: number; r: number; p: number; log2Chunk: number }
export interface BackupHeader extends BackupKdfParams { salt: Buffer; noncePrefix: Buffer }

const MAGIC = Buffer.from('TBBAK', 'latin1');
const VERSION = 1;
const KDF_SCRYPT = 1;
export const SALT_BYTES = 16;
export const NONCE_PREFIX_BYTES = 7;
export const TAG_BYTES = 16;
export const BACKUP_HEADER_BYTES = MAGIC.length + 6 + SALT_BYTES + NONCE_PREFIX_BYTES;
export const DEFAULT_BACKUP_KDF: BackupKdfParams = { log2N: 17, r: 8, p: 1, log2Chunk: 20 };

// 文件头在认证之前就被读取：上限把一次密钥派生控制在约 256 MiB 内存、数秒 CPU 以内。
const RANGES: Record<keyof BackupKdfParams, [number, number]> = { log2N: [14, 18], r: [1, 8], p: [1, 2], log2Chunk: [12, 24] };
const invalid = (): never => { throw new Error('不是有效的 TaskBoard 备份文件'); };

function checkParams(value: BackupHeader): BackupHeader {
  for (const [key, [min, max]] of Object.entries(RANGES) as Array<[keyof BackupKdfParams, [number, number]]>) {
    if (!Number.isInteger(value[key]) || value[key] < min || value[key] > max) invalid();
  }
  if (value.salt.length !== SALT_BYTES || value.noncePrefix.length !== NONCE_PREFIX_BYTES) invalid();
  return value;
}

export function encodeBackupHeader(value: BackupHeader): Buffer {
  checkParams(value);
  return Buffer.concat([MAGIC, Buffer.from([VERSION, KDF_SCRYPT, value.log2N, value.r, value.p, value.log2Chunk]), value.salt, value.noncePrefix]);
}

export function parseBackupHeader(bytes: Buffer): BackupHeader {
  if (bytes.length < BACKUP_HEADER_BYTES || !bytes.subarray(0, MAGIC.length).equals(MAGIC)) return invalid();
  const at = MAGIC.length;
  if (bytes[at] !== VERSION || bytes[at + 1] !== KDF_SCRYPT) return invalid();
  const salt = Buffer.from(bytes.subarray(at + 6, at + 6 + SALT_BYTES));
  const noncePrefix = Buffer.from(bytes.subarray(at + 6 + SALT_BYTES, BACKUP_HEADER_BYTES));
  return checkParams({ log2N: bytes[at + 2]!, r: bytes[at + 3]!, p: bytes[at + 4]!, log2Chunk: bytes[at + 5]!, salt, noncePrefix });
}

/** 12 字节 GCM nonce = 随机前缀 ‖ 块序号 ‖ 是否最后一块：截断、调换块都会认证失败。 */
export function chunkNonce(prefix: Buffer, index: number, last: boolean): Buffer {
  const nonce = Buffer.alloc(12);
  prefix.copy(nonce, 0, 0, NONCE_PREFIX_BYTES);
  nonce.writeUInt32BE(index, NONCE_PREFIX_BYTES);
  nonce[11] = last ? 1 : 0;
  return nonce;
}

/** 按开头字节识别：加密备份或旧的明文 ZIP。 */
export function backupFormat(head: Buffer): 'encrypted' | 'zip' | undefined {
  if (head.length >= MAGIC.length && head.subarray(0, MAGIC.length).equals(MAGIC)) return 'encrypted';
  if (head.length >= 4 && head[0] === 0x50 && head[1] === 0x4b && (head[2] === 3 || head[2] === 5) && (head[3] === 4 || head[3] === 6)) return 'zip';
  return undefined;
}
