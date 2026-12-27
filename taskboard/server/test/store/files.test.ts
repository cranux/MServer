import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { openDb } from '../../src/store/db.js';
import { FileStore } from '../../src/store/files.js';
import { createBlobStore } from '../../src/storage/blobs.js';

let files: FileStore;
beforeEach(() => { files = new FileStore(openDb(':memory:')); });
const rec = (over: Partial<Parameters<FileStore['insert']>[0]> = {}) =>
  files.insert({ id: 'f1', owner: 'yunxiao:w1', source_key: 'abc', name: '图.png', suffix: 'png', size: 100, kind: 'image', ...over });

describe('FileStore', () => {
  it('按 owner 列出，按来源查重', () => {
    rec(); rec({ id: 'f2', source_key: 'def', name: '稿.xmind', kind: 'attachment' });
    expect(files.listByOwner('yunxiao:w1').map(f => f.id)).toEqual(['f1', 'f2']);
    expect(files.findBySource('yunxiao:w1', 'abc')?.id).toBe('f1');
    expect(files.findBySource('yunxiao:w1', '没有')).toBeUndefined();
  });
  it('同一 owner 下 source_key 唯一', () => {
    rec();
    expect(() => rec({ id: 'f9' })).toThrow();
  });
  it('按 id 取单个', () => { rec(); expect(files.get('f1')?.name).toBe('图.png'); });
});

describe('createBlobStore', () => {
  it('写入后能读回，路径按 id', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'tb-blob-'));
    const blobs = createBlobStore(dir);
    await blobs.save('abc', Buffer.from('hello'));
    expect(blobs.exists('abc')).toBe(true);
    expect(readFileSync(blobs.path('abc'), 'utf8')).toBe('hello');
    expect(blobs.exists('nope')).toBe(false);
  });
});

describe('FileStore.remove', () => {
  it('删掉后取不到，返回是否删到', () => {
    rec();
    expect(files.remove('f1')).toBe(true);
    expect(files.get('f1')).toBeUndefined();
    expect(files.remove('f1')).toBe(false);
  });
});

describe('createBlobStore.delete', () => {
  it('删带后缀与纯 id 两种落地名，不存在时静默', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'tb-blob-'));
    const blobs = createBlobStore(dir);
    await blobs.save('abc', Buffer.from('x'), 'png');
    await blobs.save('old', Buffer.from('y'));
    blobs.delete('abc', 'png'); blobs.delete('old'); blobs.delete('nope', 'png');
    expect(blobs.exists('abc', 'png')).toBe(false);
    expect(blobs.exists('old')).toBe(false);
  });
});

describe('createBlobStore.read / size', () => {
  it('按 id 读回字节与大小', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'tb-blob-'));
    const blobs = createBlobStore(dir);
    await blobs.save('abc', Buffer.from('hello'), 'txt');
    expect(blobs.read('abc', 'txt').toString()).toBe('hello');
    expect(blobs.size('abc', 'txt')).toBe(5);
  });
});
