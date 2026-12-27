import { createHash } from 'node:crypto';

const AUTHORIZE_URL = 'https://www.dropbox.com/oauth2/authorize';
const TOKEN_URL = 'https://api.dropboxapi.com/oauth2/token';
const REQUEST_TIMEOUT = 30_000;
export const DROPBOX_SCOPES = 'files.content.write files.content.read files.metadata.read';

/** Dropbox 只接受 HTTPS 回调，本机调试例外。 */
export function isDropboxRedirectUri(uri: string): boolean {
  try {
    const url = new URL(uri);
    return url.protocol === 'https:' || (url.protocol === 'http:' && ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname));
  } catch { return false; }
}

/** 离线授权（token_access_type=offline）才会返回长期 Refresh token；PKCE 不需要 App secret。 */
export function dropboxAuthorizationUrl(input: { appKey: string; redirectUri: string; state: string; codeVerifier: string }): string {
  const url = new URL(AUTHORIZE_URL);
  url.search = new URLSearchParams({
    client_id: input.appKey, response_type: 'code', token_access_type: 'offline', redirect_uri: input.redirectUri,
    state: input.state, code_challenge: createHash('sha256').update(input.codeVerifier).digest('base64url'),
    code_challenge_method: 'S256', scope: DROPBOX_SCOPES,
  }).toString();
  return url.href;
}

/** 用授权码换长期 Refresh token。错误信息固定，不带 Dropbox 返回的内容（可能含授权码）。 */
export async function exchangeDropboxCode(
  input: { appKey: string; code: string; codeVerifier: string; redirectUri: string },
  fetcher: typeof fetch = fetch,
): Promise<{ refreshToken: string }> {
  let response: Response;
  try {
    response = await fetcher(TOKEN_URL, {
      method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams({
        grant_type: 'authorization_code', code: input.code, client_id: input.appKey,
        code_verifier: input.codeVerifier, redirect_uri: input.redirectUri,
      }).toString(),
      redirect: 'error', signal: AbortSignal.timeout(REQUEST_TIMEOUT),
    });
  } catch { throw new Error('Dropbox token exchange failed'); }
  if (!response.ok) {
    await response.body?.cancel().catch(() => {});
    throw new Error(`Dropbox token exchange HTTP ${response.status}`);
  }
  let data: unknown;
  try { data = await response.json(); } catch { throw new Error('Dropbox token exchange invalid response'); }
  const refreshToken = (data as { refresh_token?: unknown } | null)?.refresh_token;
  if (typeof refreshToken !== 'string' || !/^[!-~]{1,4096}$/.test(refreshToken)) throw new Error('Dropbox token exchange invalid response');
  return { refreshToken };
}
