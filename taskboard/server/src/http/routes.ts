import { Hono, type Context } from 'hono';
import { bodyLimit } from 'hono/body-limit';
import { streamSSE } from 'hono/streaming';
import { z } from 'zod';
import { MAX_UPLOAD_BYTES } from '../logic/files.js';
import { backupConfigSchema, type BackupStatus } from '../logic/backup.js';
import { restoreApplySchema, restoreRemoteSchema } from '../logic/backup-restore.js';
import { createTaskSchema, fileKindSchema, moveTaskSchema, projectNameSchema, updateTaskSchema } from '../logic/types.js';
import { AppError } from '../service/errors.js';
import type { Services } from '../service/index.js';
import { dropboxCallbackRedirect, dropboxRedirectUri } from './dropbox-callback.js';

async function body<T>(c: Context, schema: z.ZodType<T>): Promise<T> {
  const raw = await c.req.json().catch(() => { throw AppError.validation('invalid JSON body'); });
  const r = schema.safeParse(raw);
  if (!r.success) throw AppError.validation(z.prettifyError(r.error));
  return r.data;
}

export function apiRoutes(s: Services, options: { publicUrl?: string } = {}) {
  const api = new Hono();

  const backup = () => {
    if (!s.backup) throw AppError.validation('本实例未启用备份功能');
    return s.backup;
  };
  // 回调地址取决于访问来源，由这一层补进状态，供网页提示在 Dropbox 登记。
  const backupStatus = (c: Context, status: BackupStatus) => ({ ...status, dropboxRedirectUri: dropboxRedirectUri(c.req.url, options.publicUrl) });
  api.get('/backup', c => c.json(backupStatus(c, backup().status())));
  api.put('/backup', async c => c.json(backupStatus(c, backup().configure(await body(c, backupConfigSchema)))));
  api.post('/backup/run', async c => c.json(await backup().run()));
  const restore = () => {
    if (!s.backupRestore) throw AppError.validation('本实例未启用备份功能');
    return s.backupRestore;
  };
  // 列表只读服务端记住的结果；重新列云盘目录只走刷新，由用户点击触发。
  api.get('/backup/restore/remote', c => c.json(restore().listRemote()));
  api.post('/backup/restore/remote/refresh', async c => c.json(await restore().refreshRemote()));
  api.post('/backup/restore/remote', async c => c.json(await restore().prepareRemote((await body(c, restoreRemoteSchema)).name)));
  // 请求体就是备份文件本身，流式写入临时目录，不整块读进内存。
  api.post('/backup/restore/upload', async c => c.json(await restore().prepareUpload(c.req.raw.body)));
  api.post('/backup/restore/:session/apply', async c => c.json(await restore().apply(c.req.param('session'), (await body(c, restoreApplySchema)).projectIds)));
  api.delete('/backup/restore/:session', c => { restore().discard(c.req.param('session')); return c.body(null, 204); });
  const dropboxAuth = () => {
    if (!s.dropboxAuth) throw AppError.validation('本实例未启用 Dropbox 授权');
    return s.dropboxAuth;
  };
  api.post('/backup/dropbox/authorize', async c => {
    c.header('Cache-Control', 'no-store');
    return c.json(dropboxAuth().start(await body(c, backupConfigSchema), dropboxRedirectUri(c.req.url, options.publicUrl)));
  });
  // 唯一免 Bearer 的备份路径（见 app.ts）：靠一次性 state + PKCE verifier 保护。
  api.get('/backup/dropbox/callback', async c => {
    const redirectUri = dropboxRedirectUri(c.req.url, options.publicUrl);
    const outcome = s.dropboxAuth
      ? await s.dropboxAuth.complete({ state: c.req.query('state'), code: c.req.query('code'), error: c.req.query('error') }, redirectUri)
      : 'failed';
    return dropboxCallbackRedirect(c, redirectUri, outcome);
  });

  api.get('/projects', c => c.json(s.projects.list()));
  api.post('/projects', async c => c.json(s.projects.create((await body(c, projectNameSchema)).name), 201));
  api.patch('/projects/:id', async c => c.json(s.projects.rename(c.req.param('id'), (await body(c, projectNameSchema)).name)));
  api.delete('/projects/:id', c => { s.projects.remove(c.req.param('id')); return c.body(null, 204); });
  api.get('/projects/:id/tasks', c => c.json(s.tasks.tree(s.projects.get(c.req.param('id')).id)));

  api.post('/tasks', async c => c.json(s.tasks.create(await body(c, createTaskSchema)), 201));
  api.patch('/tasks/:id', async c => c.json(s.tasks.update(c.req.param('id'), await body(c, updateTaskSchema))));
  api.post('/tasks/:id/move', async c => { s.tasks.move(c.req.param('id'), await body(c, moveTaskSchema)); return c.body(null, 204); });
  api.delete('/tasks/:id', c => { s.tasks.remove(c.req.param('id')); return c.body(null, 204); });

  // 任务文件：列表 / 上传（multipart：file 必填，kind=attachment|image）/ 删除。给网页的形态不带服务器路径。
  const publicFile = (f: { id: string; name: string; size: number | null; url: string }) => ({ id: f.id, name: f.name, size: f.size, url: f.url });
  api.get('/tasks/:id/files', c => c.json(s.tasks.detail(c.req.param('id')).attachments.map(publicFile)));
  api.post('/tasks/:id/files',
    bodyLimit({ maxSize: MAX_UPLOAD_BYTES, onError: c => c.json({ error: { code: 'PAYLOAD_TOO_LARGE', message: `file exceeds ${MAX_UPLOAD_BYTES / 1024 / 1024} MB` } }, 413) }),
    async c => {
      const form = await c.req.parseBody();
      const file = form['file'];
      if (!(file instanceof File)) throw AppError.validation('multipart field "file" is required');
      const kind = fileKindSchema.optional().safeParse(form['kind']);
      if (!kind.success) throw AppError.validation('kind must be attachment or image');
      const stored = await s.tasks.attach(c.req.param('id'), { name: file.name, bytes: new Uint8Array(await file.arrayBuffer()), kind: kind.data });
      return c.json(publicFile(stored), 201);
    });
  api.delete('/tasks/:id/files/:fid', c => { s.tasks.detach(c.req.param('id'), c.req.param('fid')); return c.body(null, 204); });

  api.get('/integrations', c => c.json({ yunxiao: { configured: Boolean(s.yunxiao), spaces: s.yunxiaoSpaces ?? [] } }));
  const yunxiao = () => {
    if (!s.yunxiao) throw AppError.validation('未配置云效：在 ~/.taskboard/config.json 里填 yunxiao.token 与 yunxiao.org');
    return s.yunxiao;
  };
  api.get('/integrations/yunxiao/projects', async c => c.json(await yunxiao().listSpaces()));
  api.post('/integrations/yunxiao/sync', async c => {
    const raw = await c.req.json().catch(() => ({}));
    const body = raw as { spaces?: unknown; force?: unknown };
    const spaces = Array.isArray(body.spaces) ? (body.spaces as string[]) : undefined;
    return c.json(await yunxiao().sync(spaces, { force: body.force === true }));
  });

  api.get('/events', c => streamSSE(c, async stream => {
    const off = s.events.on(e => { void stream.writeSSE({ data: JSON.stringify(e) }); });
    stream.onAbort(off);
    await stream.writeSSE({ event: 'ready', data: '{}' });
    while (!stream.aborted) {
      await stream.sleep(15000);
      if (!stream.aborted) await stream.writeSSE({ event: 'ping', data: '' });
    }
  }));

  return api;
}
