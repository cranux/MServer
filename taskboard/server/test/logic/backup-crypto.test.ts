import { describe, expect, it } from 'vitest';
import { BACKUP_HEADER_BYTES, backupFormat, chunkNonce, DEFAULT_BACKUP_KDF, encodeBackupHeader, parseBackupHeader } from '../../src/logic/backup-crypto.js';

const params = { ...DEFAULT_BACKUP_KDF, salt: Buffer.alloc(16, 1), noncePrefix: Buffer.alloc(7, 2) };

describe('backup encryption header', () => {
  it('round-trips a fixed-size header that starts with the TBBAK magic', () => {
    const header = encodeBackupHeader(params);
    expect(header).toHaveLength(BACKUP_HEADER_BYTES);
    expect(header.subarray(0, 5).toString('latin1')).toBe('TBBAK');
    expect(parseBackupHeader(header)).toEqual(params);
    expect(DEFAULT_BACKUP_KDF).toEqual({ log2N: 17, r: 8, p: 1, log2Chunk: 20 });
  });

  it.each([
    ['wrong magic', (h: Buffer) => { h[0] = 0x50; }],
    ['unknown version', (h: Buffer) => { h[5] = 2; }],
    ['unknown KDF', (h: Buffer) => { h[6] = 9; }],
    ['scrypt N too small', (h: Buffer) => { h[7] = 13; }],
    ['scrypt N too large', (h: Buffer) => { h[7] = 19; }],
    ['scrypt r out of range', (h: Buffer) => { h[8] = 0; }],
    ['scrypt r too large', (h: Buffer) => { h[8] = 9; }],
    ['scrypt p too large', (h: Buffer) => { h[9] = 3; }],
    ['chunk size out of range', (h: Buffer) => { h[10] = 25; }],
  ])('rejects %s', (_name, mutate) => {
    const header = encodeBackupHeader(params);
    mutate(header);
    expect(() => parseBackupHeader(header)).toThrow(/TaskBoard 备份/);
  });

  it('rejects a short header', () => {
    expect(() => parseBackupHeader(encodeBackupHeader(params).subarray(0, 20))).toThrow(/TaskBoard 备份/);
  });

  it('refuses to encode parameters outside the accepted range', () => {
    expect(() => encodeBackupHeader({ ...params, log2N: 30 })).toThrow();
    expect(() => encodeBackupHeader({ ...params, salt: Buffer.alloc(8) })).toThrow();
  });
});

describe('chunk nonces', () => {
  it('binds the chunk index and the final-chunk flag', () => {
    const prefix = Buffer.from('abcdefg');
    const nonce = chunkNonce(prefix, 258, true);
    expect(nonce).toHaveLength(12);
    expect(nonce.subarray(0, 7)).toEqual(prefix);
    expect(nonce.readUInt32BE(7)).toBe(258);
    expect(nonce[11]).toBe(1);
    expect(chunkNonce(prefix, 258, false)[11]).toBe(0);
  });
});

describe('backup format detection', () => {
  it('recognizes encrypted backups and plain ZIP archives by their first bytes', () => {
    expect(backupFormat(encodeBackupHeader(params))).toBe('encrypted');
    expect(backupFormat(Buffer.from('PK\x03\x04rest', 'latin1'))).toBe('zip');
    expect(backupFormat(Buffer.from('PK\x05\x06', 'latin1'))).toBe('zip');
    expect(backupFormat(Buffer.from('not a backup'))).toBeUndefined();
    expect(backupFormat(Buffer.alloc(0))).toBeUndefined();
  });
});
