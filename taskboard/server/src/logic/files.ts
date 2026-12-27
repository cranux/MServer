/** 文件归属键：云效任务沿用 `yunxiao:<工作项 id>`（同步先下文件再建任务），本地任务用自己的 id。全项目只此一处定义。 */
export const ownerKey = (task: { id: string; external_id: string | null }): string => task.external_id ?? task.id;

/** 文件 id 是 21 位 nanoid；从裸 id、`/api/files/<id>`、公网地址或带扩展名的本机路径里取出来。 */
export function parseFileId(ref: string): string | undefined {
  const m = ref.trim().match(/([A-Za-z0-9_-]{21})(?:\.[A-Za-z0-9]+)?(?:[?#].*)?$/);
  return m?.[1];
}

/** publicUrl 由 config 规范化（无尾斜杠），这里只拼接。 */
export const fileUrl = (publicUrl: string, id: string): string => `${publicUrl}/api/files/${id}`;

/** 文件名里的扩展名（小写）；没有点、或点在末尾（`weird.`）都算没有。 */
export const suffixOf = (name: string): string | null => name.match(/\.([^.]+)$/)?.[1]?.toLowerCase() ?? null;

export const MAX_UPLOAD_BYTES = 50 * 1024 * 1024;
export const MAX_INLINE_IMAGE_BYTES = 5 * 1024 * 1024;
export const MAX_INLINE_TEXT_BYTES = 1024 * 1024;
/** 超限时给出原因（上传与内联读取共用同一口径），否则 undefined。 */
export const overLimit = (size: number, limit: number, what: string): string | undefined =>
  size > limit ? `${what} exceeds ${limit / 1024 / 1024} MB` : undefined;

export const MIME: Record<string, string> = {
  png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', bmp: 'image/bmp',
  svg: 'image/svg+xml', pdf: 'application/pdf', txt: 'text/plain; charset=utf-8', md: 'text/markdown; charset=utf-8',
  csv: 'text/csv; charset=utf-8', log: 'text/plain; charset=utf-8', json: 'application/json',
  mp4: 'video/mp4', webm: 'video/webm', mp3: 'audio/mpeg', wav: 'audio/wav',
  zip: 'application/zip', xmind: 'application/vnd.xmind.workbook',
};

const INLINE_IMAGE = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp']);
const TEXT = new Set(['txt', 'md', 'csv', 'json', 'log']);
/** AI 能直接消费的类型：图片走 image 块，文本走 text 块，其余只能给地址。 */
export function mediaKind(suffix: string | null | undefined): 'image' | 'text' | 'other' {
  const s = (suffix ?? '').toLowerCase();
  return INLINE_IMAGE.has(s) ? 'image' : TEXT.has(s) ? 'text' : 'other';
}
