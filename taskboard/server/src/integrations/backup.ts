import { createReadStream } from 'node:fs';
import { open, rm, stat } from 'node:fs/promises';
import { Readable, Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import type { ReadableStream as WebReadableStream } from 'node:stream/web';
import { XMLParser, XMLValidator } from 'fast-xml-parser';
import type { BackupConfig, BackupRemote } from '../logic/backup.js';

const REQUEST_TIMEOUT = 120_000;
const UPLOAD_TIMEOUT = 15 * 60_000;
const DROPBOX_SIMPLE_LIMIT = 150 * 1024 * 1024;
const DROPBOX_CHUNK_SIZE = 8 * 1024 * 1024;
const DAV_PROPFIND = '<?xml version="1.0" encoding="UTF-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/></d:prop></d:propfind>';
type ProviderLabel = 'WebDAV' | 'Dropbox';
type JsonObject = Record<string, unknown>;

function object(value: unknown): JsonObject | undefined {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as JsonObject : undefined;
}
function array(value: unknown): unknown[] { return value === undefined ? [] : Array.isArray(value) ? value : [value]; }
function invalidResponse(provider: ProviderLabel): never { throw new Error(`${provider} invalid response`); }
function validateFilename(name: string): void {
  // These operations only accept local archive names. Remote hrefs never reach DELETE.
  if (!/^[A-Za-z0-9](?:[A-Za-z0-9._-]{0,253}[A-Za-z0-9])?$/.test(name) || name.includes('..')) {
    throw new Error('Invalid backup filename');
  }
}
function listedFilename(name: string): boolean {
  return name.length > 0 && name !== '.' && name !== '..' && !/[\/\\\x00-\x1f\x7f]/.test(name);
}
function directoryComponents(directory: string): string[] {
  if (/[\\\x00-\x1f\x7f]/.test(directory)) throw new Error('Invalid backup directory');
  const parts = directory.split('/').filter(Boolean);
  if (parts.some(part => part === '.' || part === '..')) throw new Error('Invalid backup directory');
  return parts;
}

async function request(provider: ProviderLabel, fetcher: typeof fetch, url: string | URL, init: RequestInit, upload = false): Promise<Response> {
  try {
    return await fetcher(url, { ...init, redirect: 'error', signal: AbortSignal.timeout(upload ? UPLOAD_TIMEOUT : REQUEST_TIMEOUT) });
  } catch {
    // Native fetch errors may contain a URL, auth details or server diagnostics.
    throw new Error(`${provider} request failed`);
  }
}
async function httpError(provider: ProviderLabel, response: Response): Promise<never> {
  await response.body?.cancel().catch(() => {});
  throw new Error(`${provider} HTTP ${response.status}`);
}
async function readJson(provider: ProviderLabel, response: Response): Promise<unknown> {
  try { return await response.json(); } catch { return invalidResponse(provider); }
}
async function archiveSize(provider: ProviderLabel, filePath: string): Promise<number> {
  try {
    const info = await stat(filePath);
    if (!info.isFile()) throw new Error();
    return info.size;
  } catch { throw new Error(`${provider} archive read failed`); }
}

/** 云盘文件超过调用方给的大小上限。 */
export class DownloadTooLargeError extends Error {
  constructor() { super('Backup download too large'); this.name = 'DownloadTooLargeError'; }
}

/** 响应体写入新建的本地文件（不覆盖已有文件）；超限或中途失败都删掉半成品。 */
async function saveBody(provider: ProviderLabel, response: Response, filePath: string, maxBytes = Infinity): Promise<void> {
  const file = await open(filePath, 'wx', 0o600);
  let seen = 0;
  const limit = new Transform({
    transform(chunk: Buffer, _encoding, done) { seen += chunk.length; done(seen > maxBytes ? new DownloadTooLargeError() : null, chunk); },
  });
  try {
    if (!response.body) throw new Error();
    await pipeline(Readable.fromWeb(response.body as WebReadableStream<Uint8Array>), limit, file.createWriteStream());
  } catch (error) {
    await file.close().catch(() => {});
    await rm(filePath, { force: true });
    if (error instanceof DownloadTooLargeError) throw error;
    throw new Error(`${provider} download failed`);
  }
}

export function createBackupRemote(config: BackupConfig, fetcher: typeof fetch = fetch): BackupRemote {
  const parts = directoryComponents(config.directory);
  if (config.provider === 'dropbox') return createDropbox(config, parts, fetcher);
  if (config.provider === 'webdav' || config.provider === 'jianguoyun') return createWebDAV(config, parts, fetcher);
  throw new Error('Invalid backup provider');
}

function createWebDAV(config: BackupConfig, parts: string[], fetcher: typeof fetch): BackupRemote {
  let base: URL;
  try {
    base = new URL(config.provider === 'jianguoyun' ? 'https://dav.jianguoyun.com/dav/' : config.url);
    if (base.protocol !== 'https:' || base.username || base.password || base.search || base.hash || !decodedPath(base.pathname)) throw new Error();
    if (!base.pathname.endsWith('/')) base.pathname += '/';
  } catch { throw new Error('WebDAV invalid URL'); }
  const folders: URL[] = [];
  let directory = base;
  for (const part of parts) {
    directory = new URL(`${encodeURIComponent(part)}/`, directory);
    folders.push(directory);
  }
  const auth = `Basic ${Buffer.from(`${config.username}:${config.password}`).toString('base64')}`;
  const dav = (url: URL, method: string, extra: RequestInit = {}, upload = false) => request('WebDAV', fetcher, url, {
    ...extra, method, headers: { Authorization: auth, ...extra.headers },
  }, upload);

  async function propfind(url: URL, depth: '0' | '1'): Promise<JsonObject[]> {
    const response = await dav(url, 'PROPFIND', {
      headers: { Depth: depth, 'Content-Type': 'application/xml; charset=utf-8' }, body: DAV_PROPFIND,
    });
    if (response.status !== 207) return httpError('WebDAV', response);
    let source: string;
    try { source = await response.text(); } catch { return invalidResponse('WebDAV'); }
    if (/<!DOCTYPE|<!ENTITY/i.test(source) || XMLValidator.validate(source) !== true) return invalidResponse('WebDAV');
    let parsed: unknown;
    try { parsed = new XMLParser({ removeNSPrefix: true, ignoreAttributes: true, parseTagValue: false }).parse(source); }
    catch { return invalidResponse('WebDAV'); }
    const multistatus = object(parsed)?.multistatus;
    // An empty multistatus is a legitimate empty collection.
    if (multistatus === '') return [];
    const root = object(multistatus);
    if (!root) return invalidResponse('WebDAV');
    return array(root.response).map(value => {
      const entry = object(value);
      if (!entry) return invalidResponse('WebDAV');
      return entry;
    });
  }

  let ready: Promise<void> | undefined;
  function ensureDirectory(): Promise<void> {
    ready ??= (async () => {
      for (const folder of folders) {
        const response = await dav(folder, 'MKCOL');
        if (response.status === 201) { await response.body?.cancel().catch(() => {}); continue; }
        if (response.status !== 405) return httpError('WebDAV', response);
        await response.body?.cancel().catch(() => {});
        const entries = await propfind(folder, '0');
        if (!entries.some(entry => hrefPath(entry.href, folder)?.join('/') === decodedPath(folder.pathname)?.join('/') && resourceType(entry) === 'collection')) {
          throw new Error('WebDAV directory unavailable');
        }
      }
    })().catch(error => { ready = undefined; throw error; });
    return ready;
  }

  return {
    async upload(name, filePath) {
      validateFilename(name);
      const size = await archiveSize('WebDAV', filePath);
      await ensureDirectory();
      const stream = createReadStream(filePath);
      try {
        const response = await dav(new URL(encodeURIComponent(name), directory), 'PUT', {
          headers: { 'Content-Type': 'application/zip', 'Content-Length': String(size) },
          body: stream as unknown as BodyInit, duplex: 'half',
        } as RequestInit, true);
        if (![200, 201, 204].includes(response.status)) return httpError('WebDAV', response);
        await response.body?.cancel().catch(() => {});
      } finally { stream.destroy(); }
    },
    async list() {
      await ensureDirectory();
      const parent = decodedPath(directory.pathname)!;
      const names = new Set<string>();
      for (const entry of await propfind(directory, '1')) {
        if (resourceType(entry) !== 'file' || typeof entry.href !== 'string' || entry.href.endsWith('/')) continue;
        const path = hrefPath(entry.href, directory);
        if (!path || path.length !== parent.length + 1 || parent.some((part, index) => part !== path[index])) continue;
        const name = path.at(-1)!;
        if (listedFilename(name)) names.add(name);
      }
      return [...names];
    },
    async download(name, filePath, maxBytes) {
      validateFilename(name);
      const response = await dav(new URL(encodeURIComponent(name), directory), 'GET', {}, true);
      if (response.status !== 200) return httpError('WebDAV', response);
      await saveBody('WebDAV', response, filePath, maxBytes);
    },
    async remove(name) {
      validateFilename(name);
      const response = await dav(new URL(encodeURIComponent(name), directory), 'DELETE');
      if (![200, 202, 204].includes(response.status)) return httpError('WebDAV', response);
      await response.body?.cancel().catch(() => {});
    },
  };
}

function decodedPath(pathname: string): string[] | undefined {
  try {
    const raw = pathname.split('/');
    if (raw[0] === '') raw.shift();
    if (raw.at(-1) === '') raw.pop();
    const parts = raw.map(part => decodeURIComponent(part));
    return parts.every(part => part !== '' && part !== '.' && part !== '..' && !/[\/\\\x00-\x1f\x7f]/.test(part)) ? parts : undefined;
  } catch { return undefined; }
}
function hrefPath(href: unknown, directory: URL): string[] | undefined {
  if (typeof href !== 'string' || !href || /[\\\x00-\x1f\x7f]/.test(href)) return undefined;
  try {
    // URL resolves dot segments before exposing pathname. Reject them before resolution.
    if (href.split('/').some(part => {
      const decoded = decodeURIComponent(part);
      return decoded === '.' || decoded === '..' || /[\/\\\x00-\x1f\x7f]/.test(decoded);
    })) return undefined;
    const url = new URL(href, directory);
    if (url.origin !== directory.origin || url.username || url.password || url.search || url.hash) return undefined;
    return decodedPath(url.pathname);
  } catch { return undefined; }
}
function successfulStatus(value: unknown): boolean {
  return typeof value === 'string' && /^HTTP\/\d(?:\.\d)?\s+2\d\d(?:\s|$)/i.test(value);
}
function resourceType(entry: JsonObject): 'file' | 'collection' | undefined {
  if (entry.status !== undefined && !successfulStatus(entry.status)) return undefined;
  for (const value of array(entry.propstat)) {
    const propstat = object(value);
    if (!propstat || !successfulStatus(propstat.status)) continue;
    const prop = object(propstat.prop);
    if (!prop || !Object.hasOwn(prop, 'resourcetype')) continue;
    const type = prop.resourcetype;
    const typeObject = object(type);
    if (typeObject && Object.hasOwn(typeObject, 'collection')) return 'collection';
    if (type === '' || (typeObject && Object.keys(typeObject).length === 0)) return 'file';
  }
  return undefined;
}

function asciiJson(value: unknown): string {
  // Dropbox-API-Arg is an HTTP header; escape UTF-16 code units, including surrogate pairs.
  return JSON.stringify(value).replace(/[\u007f-\uffff]/g, char => `\\u${char.charCodeAt(0).toString(16).padStart(4, '0')}`);
}
function dropboxPath(metadata: JsonObject): string | undefined {
  return typeof metadata.path_display === 'string' ? metadata.path_display : typeof metadata.path_lower === 'string' ? metadata.path_lower : undefined;
}
function sameDropboxPath(a: string | undefined, b: string): boolean { return a?.toLowerCase() === b.toLowerCase(); }
function checkMetadata(value: unknown, path: string, kind: 'folder' | 'file', requireTag = false): JsonObject {
  const metadata = object(value);
  if (!metadata || typeof metadata.id !== 'string' || typeof metadata.name !== 'string' ||
      !sameDropboxPath(dropboxPath(metadata), path) || metadata.name.toLowerCase() !== path.split('/').at(-1)?.toLowerCase() ||
      ((requireTag || metadata['.tag'] !== undefined) && metadata['.tag'] !== kind)) return invalidResponse('Dropbox');
  return metadata;
}

function createDropbox(config: BackupConfig, parts: string[], fetcher: typeof fetch): BackupRemote {
  const directory = parts.length ? `/${parts.join('/')}` : '';
  let cachedToken: { token: string; expiresAt: number } | undefined;

  async function bearer(): Promise<string> {
    if (cachedToken && cachedToken.expiresAt > Date.now()) return cachedToken.token;
    // 只持有长期 Refresh token；短期 Access token 每次按需换取，只留在内存。
    if (!config.refreshToken || !config.appKey) throw new Error('Dropbox invalid credentials');
    const form: Record<string, string> = { grant_type: 'refresh_token', refresh_token: config.refreshToken, client_id: config.appKey };
    // PKCE 授权无需 App secret；旧版手动授权的凭据在重新连接前继续带上。
    if (config.appSecret) form.client_secret = config.appSecret;
    const response = await request('Dropbox', fetcher, 'https://api.dropboxapi.com/oauth2/token', {
      method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams(form).toString(),
    });
    if (!response.ok) return httpError('Dropbox', response);
    const data = object(await readJson('Dropbox', response));
    if (!data || typeof data.access_token !== 'string' || !/^[!-~]+$/.test(data.access_token) ||
        typeof data.expires_in !== 'number' || !Number.isFinite(data.expires_in) || data.expires_in <= 0 ||
        typeof data.token_type !== 'string' || data.token_type.toLowerCase() !== 'bearer') return invalidResponse('Dropbox');
    cachedToken = { token: data.access_token, expiresAt: Date.now() + Math.max(0, data.expires_in - 60) * 1000 };
    return cachedToken.token;
  }
  async function rpcResponse(endpoint: string, payload: unknown): Promise<Response> {
    return request('Dropbox', fetcher, `https://api.dropboxapi.com/2/${endpoint}`, {
      method: 'POST', headers: { Authorization: `Bearer ${await bearer()}`, 'Content-Type': 'application/json' }, body: JSON.stringify(payload),
    });
  }
  async function rpc(endpoint: string, payload: unknown): Promise<unknown> {
    const response = await rpcResponse(endpoint, payload);
    if (!response.ok) return httpError('Dropbox', response);
    return readJson('Dropbox', response);
  }
  async function content(endpoint: string, payload: unknown, bytes: BodyInit, length: number, streaming = false): Promise<unknown> {
    const response = await request('Dropbox', fetcher, `https://content.dropboxapi.com/2/files/${endpoint}`, {
      method: 'POST', headers: {
        Authorization: `Bearer ${await bearer()}`, 'Content-Type': 'application/octet-stream',
        'Dropbox-API-Arg': asciiJson(payload), 'Content-Length': String(length),
      }, body: bytes, ...(streaming ? { duplex: 'half' } : {}),
    } as RequestInit, true);
    if (!response.ok) return httpError('Dropbox', response);
    return readJson('Dropbox', response);
  }

  let ready: Promise<void> | undefined;
  function ensureDirectory(): Promise<void> {
    ready ??= (async () => {
      let path = '';
      for (const part of parts) {
        path += `/${part}`;
        const response = await rpcResponse('files/create_folder_v2', { path, autorename: false });
        if (response.ok) {
          const data = object(await readJson('Dropbox', response));
          checkMetadata(data?.metadata, path, 'folder');
        } else if (response.status === 409) {
          const data = object(await readJson('Dropbox', response));
          const error = object(data?.error);
          const pathError = object(error?.path);
          if (error?.['.tag'] !== 'path' || pathError?.['.tag'] !== 'conflict' || object(pathError.conflict)?.['.tag'] !== 'folder') {
            throw new Error('Dropbox HTTP 409');
          }
          checkMetadata(await rpc('files/get_metadata', { path }), path, 'folder', true);
        } else return httpError('Dropbox', response);
      }
    })().catch(error => { ready = undefined; throw error; });
    return ready;
  }

  return {
    async upload(name, filePath) {
      validateFilename(name);
      const size = await archiveSize('Dropbox', filePath);
      await ensureDirectory();
      const path = `${directory}/${name}`;
      const commit = { path, mode: 'add', autorename: false, mute: true, strict_conflict: true };
      if (size <= DROPBOX_SIMPLE_LIMIT) {
        const stream = createReadStream(filePath);
        try { checkMetadata(await content('upload', commit, stream as unknown as BodyInit, size, true), path, 'file'); }
        finally { stream.destroy(); }
        return;
      }
      const file = await open(filePath, 'r').catch(() => { throw new Error('Dropbox archive read failed'); });
      try {
        const buffer = Buffer.allocUnsafe(DROPBOX_CHUNK_SIZE);
        let offset = 0;
        let sessionId: string | undefined;
        while (offset < size) {
          const length = Math.min(buffer.byteLength, size - offset);
          let read = 0;
          while (read < length) {
            const { bytesRead } = await file.read(buffer, read, length - read, offset + read).catch(() => { throw new Error('Dropbox archive read failed'); });
            if (!bytesRead) throw new Error('Dropbox archive read failed');
            read += bytesRead;
          }
          const chunk = buffer.subarray(0, length);
          if (!sessionId) {
            const data = object(await content('upload_session/start', { close: false }, chunk, length));
            if (!data || typeof data.session_id !== 'string' || !data.session_id) return invalidResponse('Dropbox');
            sessionId = data.session_id;
          } else {
            const cursor = { session_id: sessionId, offset };
            if (offset + length === size) {
              checkMetadata(await content('upload_session/finish', { cursor, commit }, chunk, length), path, 'file');
            } else {
              const data = await content('upload_session/append_v2', { cursor, close: false }, chunk, length);
              if (data !== null) return invalidResponse('Dropbox');
            }
          }
          offset += length;
        }
      } finally { await file.close(); }
    },
    async list() {
      await ensureDirectory();
      const names = new Set<string>();
      const cursors = new Set<string>();
      let data = await rpc('files/list_folder', { path: directory, recursive: false, include_deleted: false });
      for (;;) {
        const page = object(data);
        if (!page || !Array.isArray(page.entries) || typeof page.has_more !== 'boolean' || typeof page.cursor !== 'string' || !page.cursor) return invalidResponse('Dropbox');
        for (const value of page.entries) {
          const entry = object(value);
          if (!entry || typeof entry['.tag'] !== 'string') return invalidResponse('Dropbox');
          if (entry['.tag'] !== 'file') continue;
          const name = entry.name;
          const path = dropboxPath(entry);
          if (typeof name !== 'string' || path === undefined) return invalidResponse('Dropbox');
          if (listedFilename(name) && sameDropboxPath(path, `${directory}/${name}`)) names.add(name);
        }
        if (!page.has_more) return [...names];
        if (cursors.has(page.cursor)) return invalidResponse('Dropbox');
        cursors.add(page.cursor);
        data = await rpc('files/list_folder/continue', { cursor: page.cursor });
      }
    },
    async download(name, filePath, maxBytes) {
      validateFilename(name);
      const response = await request('Dropbox', fetcher, 'https://content.dropboxapi.com/2/files/download', {
        method: 'POST', headers: { Authorization: `Bearer ${await bearer()}`, 'Dropbox-API-Arg': asciiJson({ path: `${directory}/${name}` }) },
      }, true);
      if (!response.ok) return httpError('Dropbox', response);
      await saveBody('Dropbox', response, filePath, maxBytes);
    },
    async remove(name) {
      validateFilename(name);
      const path = `${directory}/${name}`;
      const data = object(await rpc('files/delete_v2', { path }));
      checkMetadata(data?.metadata, path, 'file', true);
    },
  };
}
