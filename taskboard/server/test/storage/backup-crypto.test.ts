import { randomBytes } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { BACKUP_HEADER_BYTES, parseBackupHeader, TAG_BYTES } from '../../src/logic/backup-crypto.js';
import { BackupDecryptError, decryptBackupFile, encryptBackupFile } from '../../src/storage/backup-crypto.js';

const FAST = { log2N: 14, r: 8, p: 1, log2Chunk: 12 };
const CHUNK = 4096;
const PASSWORD = 'correct-horse-battery';
const dirs: string[] = [];
const dir = () => { const d = mkdtempSync(join(tmpdir(), 'tb-backup-crypto-')); dirs.push(d); return d; };
afterEach(() => dirs.splice(0).forEach(d => rmSync(d, { recursive: true, force: true })));

async function encrypted(plain: Buffer, kdf: typeof FAST | 'default' = FAST) {
  const d = dir();
  writeFileSync(join(d, 'plain.zip'), plain);
  if (kdf === 'default') await encryptBackupFile(join(d, 'plain.zip'), join(d, 'backup.tbbak'), PASSWORD);
  else await encryptBackupFile(join(d, 'plain.zip'), join(d, 'backup.tbbak'), PASSWORD, kdf);
  return { d, path: join(d, 'backup.tbbak'), bytes: readFileSync(join(d, 'backup.tbbak')) };
}
async function decrypt(bytes: Buffer, password = PASSWORD) {
  const d = dir();
  writeFileSync(join(d, 'in.tbbak'), bytes);
  try {
    await decryptBackupFile(join(d, 'in.tbbak'), join(d, 'out.zip'), password);
  } catch (error) {
    // A failed decryption never leaves partial plaintext behind.
    expect(existsSync(join(d, 'out.zip'))).toBe(false);
    throw error;
  }
  return readFileSync(join(d, 'out.zip'));
}
const expectBroken = (bytes: Buffer) => expect(decrypt(bytes)).rejects.toBeInstanceOf(BackupDecryptError);

describe('encrypted backup files', () => {
  it.each([0, 1, CHUNK - 1, CHUNK, CHUNK * 2, CHUNK * 3 + 1234])('round-trips %i bytes', async size => {
    const plain = randomBytes(size);
    const { bytes } = await encrypted(plain);
    const chunks = Math.max(1, Math.ceil(size / CHUNK));
    expect(bytes.length).toBe(BACKUP_HEADER_BYTES + size + chunks * TAG_BYTES);
    expect(await decrypt(bytes)).toEqual(plain);
  });

  it('hides the plaintext and uses a fresh salt and nonce for every file', async () => {
    const plain = Buffer.from('manifest.json secret task title '.repeat(200));
    const one = await encrypted(plain);
    const two = await encrypted(plain);
    expect(one.bytes.includes(Buffer.from('secret task title'))).toBe(false);
    expect(parseBackupHeader(one.bytes).salt).not.toEqual(parseBackupHeader(two.bytes).salt);
    expect(one.bytes.subarray(BACKUP_HEADER_BYTES)).not.toEqual(two.bytes.subarray(BACKUP_HEADER_BYTES));
  });

  it('uses the strong default key derivation when no parameters are given', async () => {
    const { bytes } = await encrypted(Buffer.from('default parameters'), 'default');
    expect(parseBackupHeader(bytes)).toMatchObject({ log2N: 17, r: 8, p: 1, log2Chunk: 20 });
    expect((await decrypt(bytes)).toString()).toBe('default parameters');
  });

  it('rejects a wrong password without writing any output', async () => {
    const { bytes } = await encrypted(randomBytes(CHUNK * 2));
    await expect(decrypt(bytes, 'wrong-password-123')).rejects.toThrow('无法解密：密码不对或文件已损坏');
  });

  it('detects truncation at a chunk boundary and inside a chunk', async () => {
    const { bytes } = await encrypted(randomBytes(CHUNK * 3));
    await expectBroken(bytes.subarray(0, bytes.length - (CHUNK + TAG_BYTES)));
    await expectBroken(bytes.subarray(0, bytes.length - 100));
    await expectBroken(bytes.subarray(0, BACKUP_HEADER_BYTES));
  });

  it('detects appended data, flipped bits, swapped chunks and a modified header', async () => {
    const { bytes } = await encrypted(randomBytes(CHUNK * 2 + 10));
    await expectBroken(Buffer.concat([bytes, Buffer.from('x')]));
    const flipped = Buffer.from(bytes); flipped[BACKUP_HEADER_BYTES + 5]! ^= 1; await expectBroken(flipped);
    const block = CHUNK + TAG_BYTES;
    const first = bytes.subarray(BACKUP_HEADER_BYTES, BACKUP_HEADER_BYTES + block);
    const second = bytes.subarray(BACKUP_HEADER_BYTES + block, BACKUP_HEADER_BYTES + 2 * block);
    await expectBroken(Buffer.concat([bytes.subarray(0, BACKUP_HEADER_BYTES), second, first, bytes.subarray(BACKUP_HEADER_BYTES + 2 * block)]));
    const salted = Buffer.from(bytes); salted[12]! ^= 1; await expectBroken(salted);
  });

  it('rejects files that are not TaskBoard backups', async () => {
    await expect(decrypt(Buffer.from('PK\x03\x04 plain zip', 'latin1'))).rejects.toThrow('不是有效的 TaskBoard 备份文件');
  });

  it('refuses to overwrite an existing output file', async () => {
    const { d, path } = await encrypted(Buffer.from('data'));
    writeFileSync(join(d, 'exists.zip'), 'keep');
    await expect(decryptBackupFile(path, join(d, 'exists.zip'), PASSWORD)).rejects.toThrow();
    expect(readFileSync(join(d, 'exists.zip'), 'utf8')).toBe('keep');
  });
});
