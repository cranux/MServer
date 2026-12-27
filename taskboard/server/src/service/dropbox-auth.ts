import { randomBytes } from 'node:crypto';
import { dropboxAuthorizationUrl, exchangeDropboxCode, isDropboxRedirectUri } from '../integrations/dropbox-oauth.js';
import type { BackupConfigInput } from '../logic/backup.js';
import type { BackupService } from './backup.js';
import { AppError } from './errors.js';

const TTL = 10 * 60_000;
const MAX_PENDING = 20;

export interface DropboxAuthorization { authorizationUrl: string; redirectUri: string; expiresAt: string }
/** 回调结果以固定枚举交给浏览器，不携带 Dropbox 返回的任何文本。 */
export type DropboxAuthOutcome = 'connected' | 'denied' | 'expired' | 'failed';
interface Pending { input: BackupConfigInput; codeVerifier: string; redirectUri: string; expiresAt: number }

/** PKCE 离线授权：state 一次性、十分钟有效；换到的 Refresh token 只交给备份设置保存。 */
export class DropboxAuthService {
  private pending = new Map<string, Pending>();

  constructor(
    private backup: Pick<BackupService, 'validateConfiguration' | 'configure'>,
    private fetcher: typeof fetch = fetch,
    private now: () => number = Date.now,
  ) {}

  start(input: BackupConfigInput, redirectUri: string): DropboxAuthorization {
    if (input.provider !== 'dropbox') throw AppError.validation('只有 Dropbox 需要授权');
    if (!isDropboxRedirectUri(redirectUri)) throw AppError.validation('Dropbox 回调地址必须是 HTTPS 或 localhost：请用 http://localhost 打开 TaskBoard，或配置 publicUrl');
    this.backup.validateConfiguration(input);
    this.prune();
    while (this.pending.size >= MAX_PENDING) this.pending.delete(this.pending.keys().next().value!);
    const state = randomBytes(32).toString('base64url');
    const codeVerifier = randomBytes(64).toString('base64url');
    const expiresAt = this.now() + TTL;
    // 保存发起时的设置快照：回调时原样落盘，不受之后表单改动影响。
    this.pending.set(state, { input: structuredClone(input), codeVerifier, redirectUri, expiresAt });
    return {
      authorizationUrl: dropboxAuthorizationUrl({ appKey: input.appKey, redirectUri, state, codeVerifier }),
      redirectUri, expiresAt: new Date(expiresAt).toISOString(),
    };
  }

  async complete(query: { state?: string; code?: string; error?: string }, redirectUri: string): Promise<DropboxAuthOutcome> {
    this.prune();
    const entry = query.state ? this.pending.get(query.state) : undefined;
    if (!entry) return 'expired';
    // 先消费再异步换取，同一回调不能并发重放。
    this.pending.delete(query.state!);
    if (query.error) return 'denied';
    if (!query.code || entry.redirectUri !== redirectUri) return 'failed';
    try {
      const { refreshToken } = await exchangeDropboxCode({ appKey: entry.input.appKey, code: query.code, codeVerifier: entry.codeVerifier, redirectUri }, this.fetcher);
      this.backup.configure(entry.input, { refreshToken });
      return 'connected';
    } catch {
      // 换取或保存失败都只给固定结果：原始错误可能含授权码或凭据。已有设置保持不变。
      return 'failed';
    }
  }

  private prune(): void {
    const now = this.now();
    for (const [state, entry] of this.pending) if (entry.expiresAt <= now) this.pending.delete(state);
  }
}
