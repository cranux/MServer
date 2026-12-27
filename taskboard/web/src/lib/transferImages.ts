/** 剪贴板 / 拖放数据里用得到的部分（DataTransfer 的子集，测试里可直接伪造）。 */
export interface Transfer { files: ArrayLike<File>; getData(format: string): string }

const DATA_URL = /^data:image\/([\w.+-]+);base64,([A-Za-z0-9+/=\s]+)$/i;
const IMG_SRC = /<img\b[^>]*?\bsrc\s*=\s*(["'])\s*(data:image\/[^"']+?)\s*\1/gi;
const EXT: Record<string, string> = { jpeg: 'jpg', 'svg+xml': 'svg' };

export const isImage = (file: File) => file.type.startsWith('image/');

/** `data:image/…;base64,…` 还原成图片文件；不是这种地址或内容解不开就返回 undefined。 */
export function dataUrlToFile(url: string): File | undefined {
  const m = url.trim().match(DATA_URL);
  if (!m) return undefined;
  const type = m[1]!.toLowerCase();
  let binary: string;
  try { binary = atob(m[2]!.replace(/\s/g, '')); } catch { return undefined; } // 长度不对的 base64 不是图片
  return new File([Uint8Array.from(binary, c => c.charCodeAt(0))], `image.${EXT[type] ?? type}`, { type: `image/${type}` });
}

/**
 * 剪贴板 / 拖放里要上传的图片，以及其余文字还要不要照常粘贴。
 * 有图片文件（截图、Finder、浏览器「复制图片」）就只取文件；没有时从 HTML 的 <img> 或纯文本里取 data: 地址还原成文件
 * —— 飞书、微信、部分网页和截图工具复制图片只给这种。
 */
export function transferImages(data: Transfer | null): { images: File[]; keepText: boolean } {
  if (!data) return { images: [], keepText: true };
  const files = Array.from(data.files).filter(isImage);
  if (files.length) return { images: files, keepText: false };
  const text = data.getData('text/plain').trim();
  const textIsImage = DATA_URL.test(text);
  const urls = new Set([...data.getData('text/html').matchAll(IMG_SRC)].map(m => m[2]!));
  if (textIsImage) urls.add(text);
  const images = [...urls].map(dataUrlToFile).filter((f): f is File => f !== undefined);
  return { images, keepText: text !== '' && !textIsImage };
}
