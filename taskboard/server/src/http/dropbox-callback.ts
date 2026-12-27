import type { Context } from 'hono';
import type { DropboxAuthOutcome } from '../service/dropbox-auth.js';

export const DROPBOX_CALLBACK_PATH = '/api/backup/dropbox/callback';

export function dropboxRedirectUri(requestUrl: string, publicUrl?: string): string {
  const origin = new URL(publicUrl ?? requestUrl).origin;
  return new URL(DROPBOX_CALLBACK_PATH, origin).href;
}

/** 回到看板并打开备份设置；地址里只有固定结果，授权码和凭据都留在服务端。 */
export function dropboxCallbackRedirect(c: Context, redirectUri: string, outcome: DropboxAuthOutcome) {
  c.header('Cache-Control', 'no-store');
  c.header('Referrer-Policy', 'no-referrer');
  return c.redirect(new URL(`/?backup=dropbox-${outcome}`, redirectUri).href, 303);
}
