import { describe, expect, it } from 'vitest';
import { dataUrlToFile, transferImages, type Transfer } from './transferImages';

const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
const DATA = `data:image/png;base64,${PNG}`;
const transfer = (data: Record<string, string>, files: File[] = []): Transfer => ({ files, getData: format => data[format] ?? '' });

describe('dataUrlToFile', () => {
  it('还原字节、类型和带扩展名的文件名', async () => {
    const file = dataUrlToFile(DATA)!;
    expect(file.name).toBe('image.png');
    expect(file.type).toBe('image/png');
    expect(new Uint8Array(await file.arrayBuffer()).slice(1, 4)).toEqual(new TextEncoder().encode('PNG'));
  });

  it('jpeg / svg+xml 用常见扩展名', () => {
    expect(dataUrlToFile(`data:image/jpeg;base64,${PNG}`)?.name).toBe('image.jpg');
    expect(dataUrlToFile(`data:image/svg+xml;base64,${PNG}`)?.name).toBe('image.svg');
  });

  it('不是 base64 图片地址、或 base64 解不开都不算', () => {
    expect(dataUrlToFile('https://example.com/a.png')).toBeUndefined();
    expect(dataUrlToFile('data:text/plain;base64,aGk=')).toBeUndefined();
    expect(dataUrlToFile('data:image/png;base64,abcde')).toBeUndefined();
  });
});

describe('transferImages', () => {
  it('有图片文件只取文件，其余内容不再粘贴', () => {
    const shot = new File(['x'], 'image.png', { type: 'image/png' });
    const r = transferImages(transfer({ 'text/plain': 'shot.png', 'text/html': `<img src="${DATA}">` }, [shot]));
    expect(r.images).toEqual([shot]);
    expect(r.keepText).toBe(false);
  });

  it('非图片文件不算，也不挡住 HTML 里的图', () => {
    const pdf = new File(['x'], 'a.pdf', { type: 'application/pdf' });
    expect(transferImages(transfer({ 'text/html': `<img src="${DATA}">` }, [pdf])).images).toHaveLength(1);
  });

  it('飞书 / 微信 / 网页复制：只有 HTML 里的 data: 图 → 还原成文件，整个接管', () => {
    const r = transferImages(transfer({ 'text/html': `<meta charset="utf-8"><img alt="x" src='${DATA}' width="20">` }));
    expect(r.images.map(f => f.type)).toEqual(['image/png']);
    expect(r.keepText).toBe(false);
  });

  it('纯文本本身就是 data: 地址 → 当图片，不把 base64 贴成文字', () => {
    const r = transferImages(transfer({ 'text/plain': `  ${DATA}\n` }));
    expect(r.images).toHaveLength(1);
    expect(r.keepText).toBe(false);
  });

  it('图文混排：图片取出来上传，文字照常粘贴；同一张图只传一次', () => {
    const r = transferImages(transfer({ 'text/plain': '步骤一\n步骤二', 'text/html': `<p>步骤一</p><img src="${DATA}"><p>步骤二</p><img src="${DATA}">` }));
    expect(r.images).toHaveLength(1);
    expect(r.keepText).toBe(true);
  });

  it('普通文字、网络图片地址、空数据都没有要上传的图', () => {
    expect(transferImages(transfer({ 'text/plain': 'hello', 'text/html': '<img src="https://e.com/a.png">' }))).toEqual({ images: [], keepText: true });
    expect(transferImages(null)).toEqual({ images: [], keepText: true });
  });
});
