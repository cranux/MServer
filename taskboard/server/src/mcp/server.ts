import { existsSync, readFileSync, statSync } from 'node:fs';
import { basename, resolve, sep } from 'node:path';
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { z } from 'zod';
import { fileUrl, MAX_INLINE_IMAGE_BYTES, MAX_INLINE_TEXT_BYTES, MAX_UPLOAD_BYTES, overLimit, parseFileId } from '../logic/files.js';
import { formatSearchForAI, formatTasksForAI, moreHint, noProjectHint } from '../logic/format.js';
import { fileKindSchema, prioritySchema, statusSchema, updateTaskSchema } from '../logic/types.js';
import type { FileContent } from '../service/files.js';
import type { Services } from '../service/index.js';
import type { TaskFile } from '../service/tasks.js';

const ok = (data: unknown) => ({ content: [{ type: 'text' as const, text: typeof data === 'string' ? data : JSON.stringify(data, null, 2) }] });
const fail = (e: unknown) => ({ isError: true, content: [{ type: 'text' as const, text: e instanceof Error ? e.message : String(e) }] });
const run = (fn: () => unknown) => { try { return ok(clean(fn())); } catch (e) { return fail(e); } };
const runAsync = async (fn: () => Promise<unknown>) => { try { return ok(clean(await fn())); } catch (e) { return fail(e); } };

const FILE_REF = /\/api\/files\/([A-Za-z0-9_-]{6,})/g;

/** 只有内部字段（来源标识、备注指纹、文件归属）不该出现在给 AI 的输出里。 */
const INTERNAL = new Set(['external_id', 'note_hash', 'owner', 'source_key']);
function clean<T>(value: T): T {
  if (Array.isArray(value)) return value.map(clean) as T;
  if (value && typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).filter(([k]) => !INTERNAL.has(k)).map(([k, v]) => [k, clean(v)])) as T;
  }
  return value;
}

export interface McpOptions {
  /** 填了 → 文件引用给公网地址（AI 用 read_file 看）；不填 → 本机绝对路径（AI 直接读文件），并提供 upload_file */
  publicUrl?: string;
  /** 数据目录（config.json / 库 / 文件）；本机模式的 upload_file 拒绝挂载这里面的文件 */
  dataDir?: string;
}

/** 每个工具 = 一行调 Service；错误以 isError 文本返回给 AI。 */
export function createMcpServer(s: Services, { publicUrl, dataDir }: McpOptions = {}) {
  const server = new McpServer({ name: 'taskboard', version: '0.2.0' });
  const remote = Boolean(publicUrl);

  /** 一个文件在当前模式下给 AI 的引用：公网地址或本机路径。 */
  const refOf = (id: string): string | undefined => {
    const f = s.tasks.findFile(id);
    return f && (remote ? fileUrl(publicUrl!, id) : f.path);
  };
  /** 库里存 `/api/files/<id>`（网页用），给 AI 时换成当前模式的引用。 */
  const localizeNote = (note: string) => note.replace(FILE_REF, (whole, id: string) => refOf(id) ?? whole);
  /** 反向：AI 写回带路径 / 公网地址的正文时，存成网页能用的相对地址（只认库里有的文件 id）。 */
  const delocalizeNote = (note: string) => note.replace(/\]\(([^)]+)\)/g, (whole, target: string) => {
    const id = parseFileId(target);
    return id && s.tasks.findFile(id) ? `](/api/files/${id})` : whole;
  });
  /** 内容 → MCP 块：图片给 image 块，文本给 text 块。 */
  const block = (f: FileContent) => f.kind === 'image'
    ? { type: 'image' as const, data: f.bytes.toString('base64'), mimeType: f.mime }
    : { type: 'text' as const, text: f.bytes.toString('utf8') };
  /** 附件形态：远程给公网地址；本机额外给路径（AI 可直接读）。 */
  const shapeFile = ({ id, name, size, url, path }: TaskFile) => (remote ? { id, name, size, url: fileUrl(publicUrl!, id) } : { id, name, size, url, path });

  const howToView = remote
    ? 'each image target is a URL on this TaskBoard server — call `read_file` with it to see the screenshot'
    : 'each image target is a local file path on this machine, so read that file to see the screenshot';

  server.registerTool('list_projects', {
    description: 'List all projects with todo/doing/done counts.',
    inputSchema: z.object({}),
  }, () => run(() => s.projects.list()));

  server.registerTool('list_tasks', {
    description: 'List tasks of a project as a readable outline (ids, priority, subtask progress). Filter by status, priority or top-level only. Lists at most `limit` top-level tasks (default 50) and says how many are left. A name that does not exist lists the projects that do, and creates nothing.',
    inputSchema: z.object({
      project: z.string().describe('Project name'),
      status: statusSchema.optional().describe('Only tasks in this status'),
      priority: prioritySchema.optional().describe('Only tasks with this priority'),
      top_level_only: z.boolean().optional().describe('Drop subtasks (their progress is still shown on the parent)'),
      limit: z.number().int().min(1).max(200).optional().describe('Max top-level tasks to list; default 50'),
    }),
  }, ({ project, status, priority, top_level_only, limit = 50 }) => run(() => {
    const p = s.projects.getByName(project);
    if (!p) return noProjectHint(project, s.projects.list().map(x => x.name));
    const tree = s.tasks.tree(p.id)
      .filter(t => !status || t.status === status)
      .filter(t => !priority || t.priority === priority);
    const shown = tree.slice(0, limit);
    return formatTasksForAI(p.name, top_level_only ? shown.map(t => ({ ...t, children: [] })) : shown)
      + moreHint(shown.length, tree.length, p.name);
  }));

  server.registerTool('search_tasks', {
    description: 'Search tasks by title or note across all projects (case-insensitive substring). Use it to find a task whose id or project you no longer know. Returns matching tasks with their project, and for a subtask its parent title.',
    inputSchema: z.object({
      query: z.string().min(1).max(200).describe('Substring to look for in titles and notes'),
      project: z.string().optional().describe('Limit to one project name (a name that does not exist yields no matches)'),
      limit: z.number().int().min(1).max(100).optional().describe('Max matches; default 20'),
    }),
  }, ({ query, project, limit = 20 }) => run(() => {
    const scoped = project ? s.projects.getByName(project) : undefined;
    if (project && !scoped) return '(no matches)';
    return formatSearchForAI(s.tasks.find(query, scoped?.id ?? null, limit));
  }));

  server.registerTool('get_task', {
    description: `Read one task in full. \`note\` is the whole description as Markdown with its images inline at the point they appear — ${howToView}; much of the meaning often lives in those images. \`attachments\` lists the separate files (documents, archives).`,
    inputSchema: z.object({ id: z.string() }),
  }, ({ id }) => run(() => {
    const { images: _images, attachments, ...task } = s.tasks.detail(id);
    return { ...task, note: localizeNote(task.note), attachments: attachments.map(shapeFile) };
  }));

  server.registerTool('read_file', {
    description: `Read a file that belongs to a task. Pass the file id or the target you saw in \`get_task\`. Images (png/jpg/gif/webp, up to ${MAX_INLINE_IMAGE_BYTES / 1024 / 1024} MB) come back as an image you can look at; text files (txt/md/csv/json/log, up to ${MAX_INLINE_TEXT_BYTES / 1024 / 1024} MB) as text. Other types cannot be read here.`,
    inputSchema: z.object({ file: z.string().describe('File id, or the URL/path shown by get_task') }),
  }, ({ file }) => {
    try { return { content: [block(s.tasks.readFile(file))] }; }
    catch (e) {
      // 读不成（类型 / 大小）时把当前模式下的地址一并给出，AI 还能下载
      const where = refOf(parseFileId(file) ?? '');
      return fail(where && e instanceof Error ? `${e.message}; download it from ${where}` : e);
    }
  });

  // 只在本机模式提供：远程时 MCP token 绝不能变成服务器文件读取权。本机模式也不许挂数据目录里的文件（config.json / 库）。
  if (!remote) server.registerTool('upload_file', {
    description: 'Attach a file from this machine\'s disk to a task (absolute path). Use kind=image for screenshots you want shown inline; otherwise it is listed as an attachment. Fails if the path does not exist.',
    inputSchema: z.object({ task_id: z.string(), path: z.string().describe('Absolute path on this machine'), kind: fileKindSchema.optional() }),
  }, ({ task_id, path, kind }) => runAsync(async () => {
    const abs = resolve(path);
    const home = dataDir && resolve(dataDir);
    if (home && (abs === home || abs.startsWith(home + sep))) throw new Error('files inside the TaskBoard data directory cannot be attached');
    if (!existsSync(abs)) throw new Error(`no such file on the TaskBoard server: ${path}`);
    const tooBig = overLimit(statSync(abs).size, MAX_UPLOAD_BYTES, 'file');
    if (tooBig) throw new Error(tooBig);
    return shapeFile(await s.tasks.attach(task_id, { name: basename(abs), bytes: readFileSync(abs), kind }));
  }));

  server.registerTool('create_tasks', {
    description: 'Create one or more tasks in a project (project is created automatically if missing). Use parent_id to add subtasks (one level only). Tasks start as todo.',
    inputSchema: z.object({
      project: z.string().describe('Project name'),
      tasks: z.array(z.object({
        title: z.string().min(1),
        note: z.string().optional(),
        priority: prioritySchema.optional().describe('default medium'),
        parent_id: z.string().optional().describe('Make this a subtask of an existing task'),
      })).min(1),
    }),
  }, ({ project, tasks }) => run(() => s.tasks.createMany(project, tasks.map(t =>
    ({ ...t, note: t.note === undefined ? undefined : delocalizeNote(t.note), source: 'ai' as const })))));

  server.registerTool('update_task', {
    description: 'Update title, note, status or priority of a task. A parent with subtasks derives its status from them: update the subtasks instead (setting a parent to done completes all its subtasks).',
    inputSchema: updateTaskSchema.extend({ id: z.string() }),
  }, ({ id, ...patch }) => run(() => s.tasks.update(id,
    patch.note === undefined ? patch : { ...patch, note: delocalizeNote(patch.note) })));

  server.registerTool('complete_task', {
    description: 'Mark a task as done (✅). For a parent task this also completes all its subtasks.',
    inputSchema: z.object({ id: z.string() }),
  }, ({ id }) => run(() => s.tasks.update(id, { status: 'done' })));

  server.registerTool('delete_task', {
    description: 'Delete a task and its subtasks.',
    inputSchema: z.object({ id: z.string() }),
  }, ({ id }) => run(() => { s.tasks.remove(id); return { ok: true }; }));

  return server;
}
