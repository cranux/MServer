import { createHash } from 'node:crypto';
import TurndownService from 'turndown';
import type { Priority, Status, Task } from './types.js';

/** 云效工作项（只声明用得到的字段）。 */
export interface YxWorkItem {
  id: string;
  subject: string;
  description?: string | null;
  serialNumber?: string | null;
  statusStageId?: string | null;
  status?: { name?: string | null } | null;
  categoryId?: string | null;
  space?: { id?: string | null; name?: string | null } | null;
  customFieldValues?: Array<{ fieldId?: string | null; values?: Array<{ displayValue?: string | null }> | null }> | null;
}

/** 云效附件（列表接口返回的元信息；下载地址是 10 秒有效的签名 URL，必须现取）。 */
export interface YxAttachment { fileId: string; fileName?: string | null; /** 单文件接口用的是 name */ name?: string | null; suffix?: string | null; size?: number | null; url?: string | null }

export interface TaskDraft { external_id: string; title: string; note: string; status: Status; priority: Priority }
export interface SyncPlan {
  create: TaskDraft[];
  update: Array<{ id: string; patch: Partial<Pick<Task, 'title' | 'note' | 'status' | 'priority'>> }>;
  complete: string[];
}

export const EXTERNAL_PREFIX = 'yunxiao:';
/** 阶段 3 = 已解决/已关闭（已修复、无效缺陷、暂不修复…），4 = 已完成；其余按未完成处理。 */
const CLOSED_STAGES = new Set(['3', '4']);
const PRIORITY: Record<string, Priority> = { 高: 'high', 中: 'medium', 低: 'low' };

export const isOpen = (w: YxWorkItem): boolean => !CLOSED_STAGES.has(String(w.statusStageId ?? ''));

/** 备注内容指纹：同步写入时记下，下次比对就知道这条备注有没有被人改过（不落任何来源痕迹）。 */
export const noteFingerprint = (note: string) => createHash('sha256').update(note).digest('hex');

const turndown = new TurndownService({ headingStyle: 'atx', codeBlockStyle: 'fenced', bulletListMarker: '-' });
// 云效富文本用行内样式表达强调，转成 Markdown 才不会丢
turndown.addRule('highlight', {
  filter: node => node.nodeName === 'MARK',
  replacement: content => (content.trim() ? `<mark>${content}</mark>` : content),
});
turndown.addRule('styledEmphasis', {
  filter: node => node.nodeName === 'SPAN' && /font-weight\s*:\s*(bold|[6-9]00)|font-style\s*:\s*italic/i.test(node.getAttribute('style') ?? ''),
  replacement: (content, node) => {
    const style = (node as HTMLElement).getAttribute('style') ?? '';
    if (!content.trim()) return content;
    const bold = /font-weight\s*:\s*(bold|[6-9]00)/i.test(style);
    const italic = /font-style\s*:\s*italic/i.test(style);
    return `${bold ? '**' : ''}${italic ? '_' : ''}${content}${italic ? '_' : ''}${bold ? '**' : ''}`;
  },
});

/** 云效的 description 是 `{"htmlValue":"…"}` 包装（也可能是纯文本），统一转成 Markdown。 */
/** 云效的 description 可能是 `{"htmlValue":"…"}` 包装，取出里面的 HTML。 */
function unwrapHtml(raw: string | null | undefined): string {
  const text = (raw ?? '').trim();
  if (!text.startsWith('{')) return text;
  try { return (JSON.parse(text) as { htmlValue?: string }).htmlValue ?? ''; } catch { return text; }
}

/** 把正文里的云效图片换成本地副本地址；没有本地副本的图片整个去掉，避免留下打不开的死链。 */
function rewriteImages(raw: string | null | undefined, images: Map<string, LocalImage>): string {
  const html = unwrapHtml(raw);
  if (!html) return '';
  return html.replace(/<img[^>]*>/gi, tag => {
    const id = /fileIdentifier=([A-Za-z0-9_-]+)/.exec(tag)?.[1];
    const local = id ? images.get(id) : undefined;
    if (!local) return '';
    return `<img src="${local.url}" alt="${(local.name ?? '图片').replace(/"/g, '')}">`;
  });
}

export function descriptionToMarkdown(raw: string | null | undefined): string {
  const raw_html = unwrapHtml(raw);
  if (!/<[a-z!/]/i.test(raw_html)) return scrubSourceLinks(raw_html.trim());   // 纯文本描述也要过一遍
  const html = keepHighlights(promoteHeadings(raw_html));
  const out = turndown.turndown(html)
    .replace(/^(\s*)-\s{2,}/gm, '$1- ')
    .replace(/\*\*\*\*/g, '')                                  // 相邻两段加粗被拆开，合并掉多余星号
    .replace(/\*\*([^A-Za-z0-9一-龥\n*]{0,8})\*\*/g, '$1')   // 只包住标点的加粗解析不了，去掉标记（不跨行，免得吃掉相邻两段的星号）
    .replace(/\n{3,}/g, '\n\n')
    .split(/\n{2,}/)
    .map(block => ((block.match(/\*\*/g)?.length ?? 0) % 2 === 0 ? block : block.replace(/\*\*/g, ''))) // 跨段落的加粗解析不了，去掉标记
    .join('\n\n')
    .trim();
  return scrubSourceLinks(out);
}

/**
 * 指向来源系统的地址：控制台、OpenAPI、它的对象存储桶，以及带 fileIdentifier 的文件地址。
 * 精确匹配这几类，`help.aliyun.com` 这种普通链接和用户自己的域名不受影响。
 */
const SOURCE_URL = /https?:\/\/(?:[^\s)"'<>]*(?:devops\.aliyun\.com|openapi-rdc\.aliyuncs\.com|aone-common-cloud[^\s)"'<>]*\.aliyuncs\.com)|[^\s)"'<>]*(?:\/projex\/|[?&]fileIdentifier=))[^\s)"'<>]*/gi;

/** 摘掉指向来源系统的链接：Markdown 链接只留文字，裸地址直接删。AI 侧不该看到这些。 */
export function scrubSourceLinks(md: string): string {
  return md
    .replace(/(!?)\[([^\]]*)\]\(([^)]+)\)/g, (whole, bang: string, text: string, href: string) =>
      (SOURCE_URL.test(href.trim()) ? (bang ? '' : text) : whole))
    .replace(SOURCE_URL, '')
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/[ \t]+$/gm, '');
}

/**
 * 云效的富文本没有 h1-h6，标题靠「更大的字号 + 整行加粗 + 短」表示。
 * 判定：整段文字都加粗、不超过 60 字、字号属于本篇的「大号档」；
 * 并且要求全篇还有别的内容（正文或图片），否则一篇只有几行加粗的说明不该整篇变标题。
 */
function promoteHeadings(html: string): string {
  const plain = (x: string) => x.replace(/<[^>]*>/g, '').replace(/&nbsp;/g, ' ').trim();
  const BOLD = /font-weight:\s*(bold|[6-9]00)/i;

  const sizes = [...new Set([...html.matchAll(/font-size:\s*([\d.]+)pt/gi)].map(m => Number(m[1])))].sort((a, b) => b - a);
  const headingSizes = sizes.length > 1 ? sizes.slice(0, -1) : sizes;   // 多档时最小的那档算正文
  if (headingSizes.length === 0) return html;

  const sizeOf = (inner: string) => Number(/font-size:\s*([\d.]+)pt/i.exec(inner)?.[1] ?? 0);
  const allBold = (inner: string) => {
    const text = plain(inner);
    if (!text) return false;
    const bolded = [...inner.matchAll(/<span([^>]*)>([\s\S]*?)<\/span>/gi)]
      .filter(m => BOLD.test(m[1]!)).map(m => plain(m[2]!)).join('');
    return bolded.length > 0 && bolded === text;
  };
  /** 句子不是标题：结尾或中间出现句末标点的，就是正文 */
  const isSentence = (text: string) => /[。！？；]/.test(text);
  const isHeading = (inner: string) => {
    const text = plain(inner);
    return !/<img\b/i.test(inner) && text.length > 0 && text.length <= 60
      && !isSentence(text) && allBold(inner) && headingSizes.includes(sizeOf(inner));
  };

  const blocks = [...html.matchAll(/<p\b[^>]*>([\s\S]*?)<\/p>/gi)].map(m => m[1]!);
  const hasHeading = blocks.some(isHeading);
  const hasOther = blocks.some(b => !isHeading(b) && (plain(b).length > 0 || /<img\b/i.test(b)));
  if (!hasHeading || !hasOther) return html;

  const level = (size: number) => Math.min(2 + headingSizes.indexOf(size), 4);
  return html.replace(/<p\b[^>]*>([\s\S]*?)<\/p>/gi, (whole, inner: string) =>
    (isHeading(inner) ? `<h${level(sizeOf(inner))}>${plain(inner)}</h${level(sizeOf(inner))}>` : whole));
}

/** 云效用背景色标重点，转成 <mark> 保留下来（白/透明不算）；紧挨着的合并成一段。 */
function keepHighlights(html: string): string {
  return mergeAdjacentMarks(html.replace(/<span([^>]*background-color:\s*([^;"']+)[^>]*)>([\s\S]*?)<\/span>/gi, (whole, _attrs: string, color: string, inner: string) => {
    const c = color.trim().toLowerCase();
    if (/^(#fff(fff)?|white|transparent|rgba?\(255,\s*255,\s*255[^)]*\))$/.test(c)) return whole;
    const text = inner.trim();
    return text ? `<mark>${inner}</mark>` : inner;
  }));
}

const mergeAdjacentMarks = (html: string) => html.replace(/<\/mark>\s*<mark>/gi, '');

/** 云效正文里的图片，src 形如 `…/file/url?fileIdentifier=<id>`；返回去重后的文件标识。 */
export function extractImageRefs(raw: string | null | undefined): string[] {
  const html = unwrapHtml(raw);
  const ids = [...html.matchAll(/<img[^>]+src=["'][^"']*fileIdentifier=([A-Za-z0-9_-]+)[^"']*["']/gi)].map(m => m[1]!);
  return [...new Set(ids)];
}

export interface LocalImage { url: string; name?: string }

export function toDraft(w: YxWorkItem, images: Map<string, LocalImage> = new Map()): TaskDraft {
  const serial = w.serialNumber?.trim() ?? '';
  const title = w.subject?.trim() || serial || w.id;
  const priority = w.customFieldValues?.find(f => f.fieldId === 'priority')?.values?.[0]?.displayValue?.trim() ?? '';
  const body = descriptionToMarkdown(rewriteImages(w.description, images));
  return {
    external_id: EXTERNAL_PREFIX + w.id,
    title,
    note: body.trim(),
    status: String(w.statusStageId ?? '1') === '1' ? 'todo' : 'doing',
    priority: PRIORITY[priority] ?? 'medium',
  };
}

/** 对比本地已导入任务与云效当前未完成清单，算出要新建 / 更新 / 打勾的部分。备注不覆盖（可能是人写的）。 */
export function planSync(existing: Task[], drafts: TaskDraft[], { force = false }: { force?: boolean } = {}): SyncPlan {
  const byExternal = new Map(existing.filter(t => t.external_id).map(t => [t.external_id!, t]));
  const seen = new Set<string>();
  const plan: SyncPlan = { create: [], update: [], complete: [] };

  for (const d of drafts) {
    seen.add(d.external_id);
    const task = byExternal.get(d.external_id);
    if (!task) { plan.create.push(d); continue; }
    const patch: SyncPlan['update'][number]['patch'] = {};
    if (task.title !== d.title) patch.title = d.title;
    // 备注只在「空」或「与上次同步写入的内容一致」时覆盖，人改过就不动
    if (task.note !== d.note && (force || !task.note.trim() || task.note_hash === noteFingerprint(task.note))) patch.note = d.note;
    if (task.status !== d.status) patch.status = d.status;
    if (task.priority !== d.priority) patch.priority = d.priority;
    if (Object.keys(patch).length) plan.update.push({ id: task.id, patch });
  }

  for (const [external, task] of byExternal) {
    if (!seen.has(external) && task.status !== 'done') plan.complete.push(task.id);
  }
  return plan;
}
