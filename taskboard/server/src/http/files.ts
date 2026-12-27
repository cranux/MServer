import { createReadStream, openSync, readSync, closeSync, statSync } from 'node:fs';
import { Hono } from 'hono';
import { stream } from 'hono/streaming';
import type { Services } from '../service/index.js';
import { MIME, suffixOf } from '../logic/files.js';

/** 浏览器能直接呈现的，就让它在标签页里打开；其余交给下载。 */
const isInline = (suffix: string) => /^(png|jpe?g|gif|webp|bmp|pdf|txt|md|csv|log|json|mp4|webm|mp3|wav)$/i.test(suffix);

/** 元信息缺后缀时（云效偶尔取不到文件信息）按魔数判断，别把图片当二进制流发。 */
function sniff(path: string): string | undefined {
  const fd = openSync(path, 'r');
  const head = Buffer.alloc(12);
  try { readSync(fd, head, 0, 12, 0); } finally { closeSync(fd); }
  const hex = head.toString('hex');
  if (hex.startsWith('89504e47')) return 'png';
  if (hex.startsWith('ffd8ff')) return 'jpg';
  if (hex.startsWith('47494638')) return 'gif';
  if (hex.startsWith('25504446')) return 'pdf';
  if (head.subarray(0, 4).toString() === 'RIFF' && head.subarray(8, 12).toString() === 'WEBP') return 'webp';
  if (hex.startsWith('504b0304')) return 'zip';
  return undefined;
}

/**
 * 本地文件服务。id 是 21 位随机串，等同于不可猜的凭证 URL，
 * 因此不走 Bearer 鉴权——否则网页里的 <img> 根本没法带请求头。
 */
export function fileRoutes(s: Services) {
  const app = new Hono();
  app.get('/:id', c => {
    const meta = s.tasks.file(c.req.param('id'));
    const { path } = meta;
    const suffix = (meta.suffix ?? suffixOf(meta.name) ?? sniff(path) ?? '').toLowerCase();
    c.header('Content-Type', MIME[suffix] ?? 'application/octet-stream');
    c.header('Content-Length', String(statSync(path).size));
    c.header('Cache-Control', 'private, max-age=31536000, immutable');
    // 文件来自外部系统，禁掉脚本执行（尤其是 SVG），别让它拿到同源里的 token
    c.header('Content-Security-Policy', "sandbox; default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'");
    c.header('X-Content-Type-Options', 'nosniff');
    c.header('Content-Disposition', `${isInline(suffix) ? 'inline' : 'attachment'}; filename*=UTF-8''${encodeURIComponent(meta.name)}`);
    return stream(c, async out => { for await (const chunk of createReadStream(path)) await out.write(chunk as Uint8Array); });
  });
  return app;
}
