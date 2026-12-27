import { describe, expect, it } from 'vitest';
import { fileUrl, MAX_INLINE_IMAGE_BYTES, MAX_UPLOAD_BYTES, mediaKind, MIME, overLimit, ownerKey, parseFileId, suffixOf } from '../../src/logic/files.js';

describe('ownerKey', () => {
  it('云效任务用 external_id，本地任务用自己的 id', () => {
    expect(ownerKey({ id: 't1', external_id: 'yunxiao:w1' })).toBe('yunxiao:w1');
    expect(ownerKey({ id: 't1', external_id: null })).toBe('t1');
  });
});

describe('parseFileId', () => {
  const id = 'V1StGXR8_Z5jdHi6B-myT';
  it('认 id / 相对地址 / 公网地址 / 本机路径', () => {
    expect(parseFileId(id)).toBe(id);
    expect(parseFileId(`/api/files/${id}`)).toBe(id);
    expect(parseFileId(`https://tb.example.com/api/files/${id}`)).toBe(id);
    expect(parseFileId(`/srv/tb/data/files/${id}.png`)).toBe(id);
  });
  it('不是 21 位随机串就取不到', () => {
    expect(parseFileId('short')).toBeUndefined();
    expect(parseFileId('/api/files/')).toBeUndefined();
  });
});

describe('fileUrl', () => {
  it('publicUrl 已由 config 规范化，这里只拼接', () => {
    expect(fileUrl('https://tb.example.com', 'abc')).toBe('https://tb.example.com/api/files/abc');
  });
});

describe('suffixOf', () => {
  it('取小写扩展名；没有点或点在末尾都算没有', () => {
    expect(suffixOf('Shot.PNG')).toBe('png');
    expect(suffixOf('a.tar.gz')).toBe('gz');
    expect(suffixOf('README')).toBeNull();
    expect(suffixOf('weird.')).toBeNull();
  });
});

describe('overLimit', () => {
  it('超限给原因，否则 undefined', () => {
    expect(overLimit(MAX_UPLOAD_BYTES, MAX_UPLOAD_BYTES, 'file')).toBeUndefined();
    expect(overLimit(MAX_UPLOAD_BYTES + 1, MAX_UPLOAD_BYTES, 'file')).toBe('file exceeds 50 MB');
    expect(overLimit(MAX_INLINE_IMAGE_BYTES + 1, MAX_INLINE_IMAGE_BYTES, '"a.png"')).toBe('"a.png" exceeds 5 MB');
  });
});

describe('mediaKind', () => {
  it('图片 / 文本 / 其他', () => {
    expect(mediaKind('png')).toBe('image'); expect(mediaKind('JPG')).toBe('image'); expect(mediaKind('webp')).toBe('image');
    expect(mediaKind('md')).toBe('text'); expect(mediaKind('csv')).toBe('text'); expect(mediaKind('json')).toBe('text');
    expect(mediaKind('zip')).toBe('other'); expect(mediaKind(null)).toBe('other'); expect(mediaKind('svg')).toBe('other');
  });
  it('MIME 表覆盖图片与文本', () => {
    expect(MIME.png).toBe('image/png'); expect(MIME.md).toContain('text/markdown');
  });
});
