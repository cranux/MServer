import { Hono } from 'hono';
import { HTTPException } from 'hono/http-exception';
import { serveStatic } from '@hono/node-server/serve-static';
import { AppError } from '../service/errors.js';
import type { Services } from '../service/index.js';
import { auth } from './auth.js';
import { fileRoutes } from './files.js';
import { apiRoutes } from './routes.js';
import { DROPBOX_CALLBACK_PATH } from './dropbox-callback.js';

export interface AppOptions {
  services: Services;
  /** 网页与 REST 的 token */
  token: string;
  /** MCP 的 token；不传则退回用 token（测试用） */
  mcpToken?: string;
  /** 相对 cwd 的静态目录（web/dist） */
  staticDir?: string;
  /** 外部网页地址；Dropbox 回调固定使用此地址的 origin。 */
  publicUrl?: string;
  mcp?: Hono;
}

export function createApp({ services, token, mcpToken, staticDir, publicUrl, mcp }: AppOptions) {
  const app = new Hono();
  app.onError((err, c) => {
    if (err instanceof HTTPException) return err.getResponse();
    if (err instanceof AppError) return c.json({ error: { code: err.code, message: err.message } }, err.status);
    console.error(err);
    return c.json({ error: { code: 'INTERNAL', message: 'internal error' } }, 500);
  });
  // /api/files/<21 位随机 id> 是凭证 URL：网页里的 <img> 带不了请求头，所以不走 Bearer
  const bearer = auth(token);
  app.use('/api/*', (c, next) => {
    const oauthCallback = c.req.method === 'GET' && c.req.path === DROPBOX_CALLBACK_PATH;
    return c.req.path.startsWith('/api/files/') || oauthCallback ? next() : bearer(c, next);
  });
  app.route('/api/files', fileRoutes(services));
  app.route('/api', apiRoutes(services, { publicUrl }));
  if (mcp) { app.use('/mcp', auth(mcpToken ?? token)); app.route('/mcp', mcp); }
  if (staticDir) {
    app.use('/*', serveStatic({ root: staticDir }));
    app.get('*', serveStatic({ root: staticDir, path: 'index.html' }));
  }
  return app;
}
