import { mkdtemp, open, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Readable } from 'node:stream';
import { afterEach, describe, expect, it } from 'vitest';
import { createBackupRemote, DownloadTooLargeError } from '../../src/integrations/backup.js';
import type { BackupConfig } from '../../src/logic/backup.js';

const config: BackupConfig = {
  provider: 'webdav', url: 'https://dav.example.com/dav/', username: 'alice', password: 'secret-password',
  refreshToken: '', appKey: '', appSecret: '', directory: '',
  projectIds: ['project-1'], enabled: true, time: '03:00', instanceId: 'instance-1',
};
type RequestRecord = { url: string; init: RequestInit & { duplex?: string } };
type Reply = Response | ((request: RequestRecord) => Response | Promise<Response>);
function boundary(replies: Reply[]) {
  const requests: RequestRecord[] = [];
  const fetcher = (async (input: string | URL | Request, init: RequestInit = {}) => {
    const request = { url: String(input), init };
    requests.push(request);
    const reply = replies.shift();
    if (!reply) throw new Error('Unexpected HTTP request');
    return typeof reply === 'function' ? reply(request) : reply;
  }) as typeof fetch;
  return { fetcher, requests, replies };
}
function json(value: unknown, status = 200) { return new Response(JSON.stringify(value), { status }); }
const TOKEN_URL = 'https://api.dropboxapi.com/oauth2/token';
/** Dropbox API 测试：令牌刷新单独应答为 secret-token，其余请求按顺序回放。 */
function dropboxBoundary(replies: Reply[]) {
  const http = boundary(replies);
  const refreshes: RequestRecord[] = [];
  const fetcher = (async (input: string | URL | Request, init: RequestInit = {}) => {
    if (String(input) !== TOKEN_URL) return http.fetcher(input, init);
    refreshes.push({ url: TOKEN_URL, init });
    return json({ access_token: 'secret-token', expires_in: 14400, token_type: 'bearer' });
  }) as typeof fetch;
  return { ...http, fetcher, refreshes };
}
function xml(body: string) { return new Response(body, { status: 207 }); }
function davResponse(href: string, resource = '<d:resourcetype/>', status = '200 OK') {
  return `<d:response><d:href>${href}</d:href><d:propstat><d:prop>${resource}</d:prop><d:status>HTTP/1.1 ${status}</d:status></d:propstat></d:response>`;
}
function multistatus(responses: string) { return `<d:multistatus xmlns:d="DAV:">${responses}</d:multistatus>`; }
function folder(href: string) { return xml(multistatus(davResponse(href, '<d:resourcetype><d:collection/></d:resourcetype>'))); }
function headers(request: RequestRecord) { return new Headers(request.init.headers); }
function arg(request: RequestRecord) { return JSON.parse(headers(request).get('Dropbox-API-Arg')!); }
function body(request: RequestRecord) { return JSON.parse(request.init.body as string); }
function metadata(path: string) { return { id: 'id:file-1', name: path.split('/').at(-1), path_display: path, path_lower: path.toLowerCase() }; }

const homes: string[] = [];
async function archive(content = 'zip archive') {
  const home = await mkdtemp(join(tmpdir(), 'tb-backup-remote-'));
  homes.push(home);
  const path = join(home, 'backup.zip');
  await writeFile(path, content);
  return path;
}
async function destination() {
  const home = await mkdtemp(join(tmpdir(), 'tb-backup-download-'));
  homes.push(home);
  return join(home, 'download.tbbak');
}
afterEach(async () => { await Promise.all(homes.splice(0).map(home => rm(home, { recursive: true, force: true }))); });

describe('WebDAV backup remote', () => {
  it('parses namespace multistatus and returns direct files with successful resource properties only', async () => {
    const responses = [
      davResponse('/dav/', '<d:resourcetype><d:collection/></d:resourcetype>'),
      davResponse('/dav/good.zip'),
      davResponse('https://dav.example.com/dav/%E4%B8%AD%E6%96%87%20%26%20backup.zip'),
      davResponse('/dav/folder/', '<d:resourcetype><d:collection/></d:resourcetype>'),
      davResponse('/dav/folder/nested.zip'),
      davResponse('https://other.example.com/dav/other.zip'),
      davResponse('/dav/fail.zip', '<d:resourcetype/>', '404 Not Found'),
      '<d:response><d:href>/dav/mixed.zip</d:href><d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat><d:propstat><d:prop><d:getcontentlength>30</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>',
      davResponse('/dav/%ZZ.zip'), davResponse('/dav/encoded%2Fslash.zip'),
      davResponse('/dav/trick.zip?download=1'),
      davResponse('/dav/trailing-slash/'),
      davResponse('/dav/../dav/normalized-dot.zip'),
      davResponse('/dav/%2e%2e/dav/normalized-encoded-dot.zip'),
      davResponse('/dav/back\\slash.zip'),
      '<d:response><d:href>/dav/status-error.zip</d:href><d:status>HTTP/1.1 403 Forbidden</d:status><d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>',
    ].join('');
    const http = boundary([xml(multistatus(responses))]);
    const result = await createBackupRemote(config, http.fetcher).list();
    expect(result).toEqual(['good.zip', '中文 & backup.zip']);
    expect(http.requests).toHaveLength(1);
    expect(http.requests[0]!.url).toBe('https://dav.example.com/dav/');
    expect(http.requests[0]!.init.method).toBe('PROPFIND');
    expect(headers(http.requests[0]!).get('Depth')).toBe('1');
    expect(headers(http.requests[0]!).get('Authorization')).toBe(`Basic ${Buffer.from('alice:secret-password').toString('base64')}`);
    expect(http.requests[0]!.init.redirect).toBe('error');
    expect(http.requests[0]!.init.signal).toBeInstanceOf(AbortSignal);
    expect(http.requests[0]!.init.body).toContain('resourcetype');
  });

  it('supports a default DAV namespace and XML entity hrefs', async () => {
    const http = boundary([xml('<multistatus xmlns="DAV:"><response><href>/dav/a%20&amp;%20b.zip</href><propstat><prop><resourcetype/></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>')]);
    expect(await createBackupRemote(config, http.fetcher).list()).toEqual(['a & b.zip']);
  });

  it('supports relative hrefs and never mistakes an extended resource type for a regular file', async () => {
    const http = boundary([xml(multistatus([
      davResponse('relative.zip'), davResponse('/dav/extended.zip', '<d:resourcetype><d:calendar/></d:resourcetype>'),
      '<d:response><d:href>/dav/unknown.zip</d:href><d:propstat><d:prop><d:getcontentlength>100</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>',
    ].join('')))]);
    expect(await createBackupRemote(config, http.fetcher).list()).toEqual(['relative.zip']);
  });

  it('creates directory components, verifies existing collections, and streams an authenticated PUT', async () => {
    const file = await archive();
    const http = boundary([
      new Response(null, { status: 405 }), folder('/dav/TaskBoard/'), new Response(null, { status: 201 }),
      async request => {
        expect(request.init.body).toBeInstanceOf(Readable);
        const chunks: Buffer[] = [];
        for await (const chunk of request.init.body as unknown as Readable) chunks.push(Buffer.from(chunk));
        expect(Buffer.concat(chunks).toString()).toBe('zip archive');
        return new Response(null, { status: 201 });
      },
    ]);
    await createBackupRemote({ ...config, directory: '/TaskBoard/项目 备份/' }, http.fetcher).upload('backup.zip', file);
    expect(http.requests.map(request => [request.init.method, request.url])).toEqual([
      ['MKCOL', 'https://dav.example.com/dav/TaskBoard/'],
      ['PROPFIND', 'https://dav.example.com/dav/TaskBoard/'],
      ['MKCOL', 'https://dav.example.com/dav/TaskBoard/%E9%A1%B9%E7%9B%AE%20%E5%A4%87%E4%BB%BD/'],
      ['PUT', 'https://dav.example.com/dav/TaskBoard/%E9%A1%B9%E7%9B%AE%20%E5%A4%87%E4%BB%BD/backup.zip'],
    ]);
    expect(headers(http.requests[1]!).get('Depth')).toBe('0');
    expect(headers(http.requests[3]!).get('Content-Length')).toBe('11');
    expect(http.requests[3]!.init.duplex).toBe('half');
    expect(http.requests.every(request => request.init.redirect === 'error' && request.init.signal instanceof AbortSignal)).toBe(true);
  });

  it('rejects an MKCOL conflict with a file and never starts the upload', async () => {
    const http = boundary([new Response(null, { status: 405 }), xml(multistatus(davResponse('/dav/folder/')))]);
    await expect(createBackupRemote({ ...config, directory: 'folder' }, http.fetcher).upload('backup.zip', await archive())).rejects.toThrow(/WebDAV/);
    expect(http.requests.map(request => request.init.method)).toEqual(['MKCOL', 'PROPFIND']);
  });

  it('uses the fixed Jianguoyun endpoint and constructs DELETE from the configured directory', async () => {
    const http = boundary([new Response(null, { status: 204 })]);
    await createBackupRemote({ ...config, provider: 'jianguoyun', url: 'https://evil.example/', directory: 'TaskBoard' }, http.fetcher).remove('backup-1.zip');
    expect(http.requests[0]!.url).toBe('https://dav.jianguoyun.com/dav/TaskBoard/backup-1.zip');
    expect(http.requests[0]!.init.method).toBe('DELETE');
    expect(http.requests[0]!.init.redirect).toBe('error');
  });

  it('returns only a provider and status for HTTP failures and redacts transport failures', async () => {
    const http = boundary([new Response('secret-password secret-token response', { status: 401 })]);
    await expect(createBackupRemote(config, http.fetcher).list()).rejects.toThrow(/^WebDAV HTTP 401$/);
    const fetcher = (async () => { throw new Error('secret-password secret-token signed URL'); }) as typeof fetch;
    await expect(createBackupRemote(config, fetcher).list()).rejects.toThrow(/^WebDAV request failed$/);
  });

  it.each(['not XML', '<d:multistatus xmlns:d="DAV:"><d:response>', '<!DOCTYPE root [<!ENTITY secret "secret-password">]><multistatus/>'])('rejects malformed or unsafe multistatus without reflecting its contents', async source => {
    const http = boundary([xml(source)]);
    await expect(createBackupRemote(config, http.fetcher).list()).rejects.toThrow(/^WebDAV invalid response$/);
  });

  it('reports missing resource collections instead of accepting an arbitrary 405', async () => {
    const http = boundary([new Response(null, { status: 405 }), folder('/dav/other/')]);
    await expect(createBackupRemote({ ...config, directory: 'folder' }, http.fetcher).list()).rejects.toThrow(/WebDAV/);
    expect(http.requests).toHaveLength(2);
  });

  it('downloads a backup with GET into a new local file', async () => {
    const dest = await destination();
    const http = boundary([request => {
      expect(request.url).toBe('https://dav.example.com/dav/TaskBoard/backup.tbbak');
      expect(request.init.method).toBe('GET');
      expect(headers(request).get('Authorization')).toBe(`Basic ${Buffer.from('alice:secret-password').toString('base64')}`);
      expect(request.init.redirect).toBe('error');
      return new Response('encrypted bytes', { status: 200 });
    }]);
    await createBackupRemote({ ...config, directory: 'TaskBoard' }, http.fetcher).download('backup.tbbak', dest);
    expect(await readFile(dest, 'utf8')).toBe('encrypted bytes');
  });

  it('fails a download on a non-200 status without creating a file or echoing the body', async () => {
    const dest = await destination();
    const http = boundary([new Response('secret-password detail', { status: 404 })]);
    await expect(createBackupRemote(config, http.fetcher).download('backup.tbbak', dest)).rejects.toThrow(/^WebDAV HTTP 404$/);
    await expect(readFile(dest)).rejects.toThrow();
  });

  it('never overwrites an existing local file when downloading', async () => {
    const dest = await destination();
    await writeFile(dest, 'keep');
    const http = boundary([new Response('remote', { status: 200 })]);
    await expect(createBackupRemote(config, http.fetcher).download('backup.tbbak', dest)).rejects.toThrow();
    expect(await readFile(dest, 'utf8')).toBe('keep');
  });

  it('stops a download that exceeds the size limit and removes the partial file', async () => {
    const dest = await destination();
    const http = boundary([new Response('0123456789abcdef', { status: 200 })]);
    await expect(createBackupRemote(config, http.fetcher).download('backup.tbbak', dest, 10)).rejects.toBeInstanceOf(DownloadTooLargeError);
    await expect(readFile(dest)).rejects.toThrow();
  });

  it('removes a partial download when the connection breaks', async () => {
    const dest = await destination();
    const broken = new ReadableStream({ start(controller) { controller.enqueue(new TextEncoder().encode('partial')); controller.error(new Error('secret-password reset')); } });
    const http = boundary([new Response(broken, { status: 200 })]);
    await expect(createBackupRemote(config, http.fetcher).download('backup.tbbak', dest)).rejects.toThrow(/^WebDAV download failed$/);
    await expect(readFile(dest)).rejects.toThrow();
  });

  it('rejects non-success uploads without reflecting the response and keeps errors generic', async () => {
    const http = boundary([new Response('secret-password server detail', { status: 507 })]);
    await expect(createBackupRemote(config, http.fetcher).upload('backup.zip', await archive())).rejects.toThrow(/^WebDAV HTTP 507$/);
  });
});

describe('Dropbox backup remote', () => {
  const dropbox: BackupConfig = { ...config, provider: 'dropbox', refreshToken: 'secret-refresh', appKey: 'app-key' };

  it('refreshes PKCE credentials without a client secret and replaces expired access tokens', async () => {
    const http = boundary([
      json({ access_token: 'pkce-access-one', expires_in: 1, token_type: 'bearer' }),
      json({ entries: [], has_more: false, cursor: 'one' }),
      json({ access_token: 'pkce-access-two', expires_in: 14400, token_type: 'bearer' }),
      json({ entries: [], has_more: false, cursor: 'two' }),
    ]);
    const remote = createBackupRemote({ ...dropbox, refreshToken: 'pkce-refresh', appKey: 'public-app-key', appSecret: '' }, http.fetcher);
    expect(await remote.list()).toEqual([]);
    expect(await remote.list()).toEqual([]);
    expect(http.requests.map(request => request.url)).toEqual([
      'https://api.dropboxapi.com/oauth2/token', 'https://api.dropboxapi.com/2/files/list_folder',
      'https://api.dropboxapi.com/oauth2/token', 'https://api.dropboxapi.com/2/files/list_folder',
    ]);
    for (const index of [0, 2]) {
      const form = new URLSearchParams(http.requests[index]!.init.body as string);
      expect(Object.fromEntries(form)).toEqual({ grant_type: 'refresh_token', refresh_token: 'pkce-refresh', client_id: 'public-app-key' });
    }
    expect(headers(http.requests[1]!).get('Authorization')).toBe('Bearer pkce-access-one');
    expect(headers(http.requests[3]!).get('Authorization')).toBe('Bearer pkce-access-two');
  });

  it('refreshes credentials once, follows list_folder cursors, and skips folders and nested entries', async () => {
    const http = boundary([
      request => {
        expect(request.url).toBe('https://api.dropboxapi.com/oauth2/token');
        expect(headers(request).get('Content-Type')).toContain('application/x-www-form-urlencoded');
        const form = new URLSearchParams(request.init.body as string);
        expect(Object.fromEntries(form)).toEqual({ grant_type: 'refresh_token', refresh_token: 'refresh-secret', client_id: 'app-key', client_secret: 'app-secret' });
        return json({ access_token: 'fresh-token', expires_in: 14400, token_type: 'bearer' });
      },
      json({ entries: [{ '.tag': 'file', ...metadata('/one.zip') }, { '.tag': 'folder', name: 'folder' }, { '.tag': 'file', ...metadata('/folder/nested.zip') }], has_more: true, cursor: 'next-cursor' }),
      json({ entries: [{ '.tag': 'file', ...metadata('/two.zip') }, { '.tag': 'file', ...metadata('/one.zip') }], has_more: false, cursor: 'last-cursor' }),
      json({ entries: [], has_more: false, cursor: 'empty-cursor' }),
    ]);
    const remote = createBackupRemote({ ...dropbox, refreshToken: 'refresh-secret', appKey: 'app-key', appSecret: 'app-secret' }, http.fetcher);
    expect(await remote.list()).toEqual(['one.zip', 'two.zip']);
    expect(await remote.list()).toEqual([]);
    expect(http.requests.map(request => request.url)).toEqual([
      'https://api.dropboxapi.com/oauth2/token', 'https://api.dropboxapi.com/2/files/list_folder',
      'https://api.dropboxapi.com/2/files/list_folder/continue', 'https://api.dropboxapi.com/2/files/list_folder',
    ]);
    expect(body(http.requests[1]!)).toMatchObject({ path: '', recursive: false, include_deleted: false });
    expect(body(http.requests[2]!)).toEqual({ cursor: 'next-cursor' });
    expect(headers(http.requests[1]!).get('Authorization')).toBe('Bearer fresh-token');
    expect(http.requests.every(request => request.init.method === 'POST' && request.init.redirect === 'error' && request.init.signal instanceof AbortSignal)).toBe(true);
  });

  it('creates nested folders and verifies that a folder conflict names the exact requested folder', async () => {
    const http = dropboxBoundary([
      json({ error: { '.tag': 'path', path: { '.tag': 'conflict', conflict: { '.tag': 'folder' } } } }, 409),
      json({ '.tag': 'folder', id: 'id:folder-1', name: 'TaskBoard', path_display: '/TaskBoard', path_lower: '/taskboard' }),
      json({ metadata: { id: 'id:folder-2', name: '项目', path_display: '/TaskBoard/项目', path_lower: '/taskboard/项目' } }),
      json({ entries: [{ '.tag': 'file', ...metadata('/TaskBoard/项目/backup.zip') }, { '.tag': 'file', ...metadata('/Other/backup.zip') }], cursor: 'done', has_more: false }),
    ]);
    expect(await createBackupRemote({ ...dropbox, directory: 'TaskBoard/项目' }, http.fetcher).list()).toEqual(['backup.zip']);
    expect(http.requests.map(request => [request.url, body(request)])).toEqual([
      ['https://api.dropboxapi.com/2/files/create_folder_v2', { path: '/TaskBoard', autorename: false }],
      ['https://api.dropboxapi.com/2/files/get_metadata', { path: '/TaskBoard' }],
      ['https://api.dropboxapi.com/2/files/create_folder_v2', { path: '/TaskBoard/项目', autorename: false }],
      ['https://api.dropboxapi.com/2/files/list_folder', { path: '/TaskBoard/项目', recursive: false, include_deleted: false }],
    ]);
  });

  it('rejects existing-file conflicts without uploading', async () => {
    const http = dropboxBoundary([json({ error: { '.tag': 'path', path: { '.tag': 'conflict', conflict: { '.tag': 'file' } } } }, 409)]);
    await expect(createBackupRemote({ ...dropbox, directory: 'folder' }, http.fetcher).upload('backup.zip', await archive())).rejects.toThrow(/^Dropbox HTTP 409$/);
    expect(http.requests).toHaveLength(1);
  });

  it('rejects a mismatching folder returned while verifying a conflict', async () => {
    const http = dropboxBoundary([
      json({ error: { '.tag': 'path', path: { '.tag': 'conflict', conflict: { '.tag': 'folder' } } } }, 409),
      json({ '.tag': 'folder', ...metadata('/different') }),
    ]);
    await expect(createBackupRemote({ ...dropbox, directory: 'folder' }, http.fetcher).list()).rejects.toThrow(/^Dropbox invalid response$/);
    expect(http.requests).toHaveLength(2);
  });

  it('streams a small upload and escapes Unicode in the API argument header', async () => {
    const file = await archive();
    const http = dropboxBoundary([
      json({ metadata: { ...metadata('/项目'), id: 'id:folder-1' } }),
      async request => {
        expect(request.url).toBe('https://content.dropboxapi.com/2/files/upload');
        expect(arg(request)).toMatchObject({ path: '/项目/backup.zip', mode: 'add', autorename: false });
        const argument = headers(request).get('Dropbox-API-Arg')!;
        expect(argument).toMatch(/\\u9879\\u76ee/);
        expect(argument).not.toMatch(/[^\x00-\x7f]/);
        expect(headers(request).get('Content-Type')).toBe('application/octet-stream');
        expect(headers(request).get('Content-Length')).toBe('11');
        expect(headers(request).get('Authorization')).toBe('Bearer secret-token');
        expect(request.init.duplex).toBe('half');
        const chunks: Buffer[] = [];
        for await (const chunk of request.init.body as unknown as Readable) chunks.push(Buffer.from(chunk));
        expect(Buffer.concat(chunks).toString()).toBe('zip archive');
        return json(metadata('/项目/backup.zip'));
      },
    ]);
    await createBackupRemote({ ...dropbox, directory: '项目' }, http.fetcher).upload('backup.zip', file);
  });

  it('uploads archives over 150 MiB in bounded sessions with exact offsets and a final commit', async () => {
    const file = await archive('');
    const handle = await open(file, 'r+');
    const size = 150 * 1024 * 1024 + 1;
    await handle.truncate(size);
    await handle.write(Buffer.from('start'), 0, 5, 0);
    await handle.write(Buffer.from('end'), 0, 3, size - 3);
    await handle.close();
    let offset = 0;
    const chunks: number[] = [];
    const sessionReply = (request: RequestRecord) => {
      const chunk = request.init.body as unknown as Uint8Array;
      expect(chunk).toBeInstanceOf(Uint8Array);
      expect(chunk.byteLength).toBeLessThanOrEqual(8 * 1024 * 1024);
      expect(headers(request).get('Content-Length')).toBe(String(chunk.byteLength));
      const argument = arg(request);
      if (request.url.endsWith('/start')) {
        expect(Buffer.from(chunk.subarray(0, 5)).toString()).toBe('start');
        expect(argument).toEqual({ close: false });
      } else {
        expect(argument.cursor).toEqual({ session_id: 'session-1', offset });
      }
      chunks.push(chunk.byteLength);
      offset += chunk.byteLength;
      if (request.url.endsWith('/finish')) {
        expect(argument.commit).toMatchObject({ path: '/backup.zip', mode: 'add', autorename: false });
        expect(Buffer.from(chunk.subarray(chunk.byteLength - 3)).toString()).toBe('end');
        return json(metadata('/backup.zip'));
      }
      if (request.url.endsWith('/start')) return json({ session_id: 'session-1' });
      expect(argument.close).toBe(false);
      return json(null);
    };
    const http = dropboxBoundary(Array.from({ length: Math.ceil(size / (8 * 1024 * 1024)) }, () => sessionReply));
    await createBackupRemote(dropbox, http.fetcher).upload('backup.zip', file);
    expect(offset).toBe(size);
    expect(chunks).toHaveLength(19);
    expect(http.requests[0]!.url).toBe('https://content.dropboxapi.com/2/files/upload_session/start');
    expect(http.requests.at(-1)!.url).toBe('https://content.dropboxapi.com/2/files/upload_session/finish');
    expect(http.requests.slice(1, -1).every(request => request.url === 'https://content.dropboxapi.com/2/files/upload_session/append_v2')).toBe(true);
  });

  it('downloads a backup through files/download with the API argument header', async () => {
    const dest = await destination();
    const http = dropboxBoundary([request => {
      expect(request.url).toBe('https://content.dropboxapi.com/2/files/download');
      expect(request.init.method).toBe('POST');
      expect(arg(request)).toEqual({ path: '/项目/backup.tbbak' });
      expect(headers(request).get('Dropbox-API-Arg')).not.toMatch(/[^\x00-\x7f]/);
      expect(headers(request).get('Authorization')).toBe('Bearer secret-token');
      return new Response('encrypted bytes', { status: 200 });
    }]);
    await createBackupRemote({ ...dropbox, directory: '项目' }, http.fetcher).download('backup.tbbak', dest);
    expect(await readFile(dest, 'utf8')).toBe('encrypted bytes');
  });

  it('fails a Dropbox download on HTTP errors without creating a file', async () => {
    const dest = await destination();
    const http = dropboxBoundary([json({ error_summary: 'path/not_found secret-token' }, 409)]);
    await expect(createBackupRemote(dropbox, http.fetcher).download('backup.tbbak', dest)).rejects.toThrow(/^Dropbox HTTP 409$/);
    await expect(readFile(dest)).rejects.toThrow();
  });

  it('deletes only the constructed local filename using delete_v2', async () => {
    const http = dropboxBoundary([json({ metadata: { '.tag': 'file', ...metadata('/TaskBoard/backup.zip') } })]);
    await createBackupRemote({ ...dropbox, directory: 'TaskBoard' }, http.fetcher).remove('backup.zip');
    expect(http.requests[0]!.url).toBe('https://api.dropboxapi.com/2/files/delete_v2');
    expect(body(http.requests[0]!)).toEqual({ path: '/TaskBoard/backup.zip' });
    expect(headers(http.requests[0]!).get('Authorization')).toBe('Bearer secret-token');
    expect(http.requests[0]!.init.redirect).toBe('error');
  });

  it('rejects HTTP failures without exposing the token or response body', async () => {
    const http = dropboxBoundary([json({ error_summary: 'secret-token app-secret secret detail' }, 401)]);
    await expect(createBackupRemote(dropbox, http.fetcher).list()).rejects.toThrow(/^Dropbox HTTP 401$/);
  });

  it.each([
    { entries: [], has_more: true },
    { entries: 'secret-token', has_more: false, cursor: 'cursor' },
    { entries: [{ '.tag': 'file', name: 'bad.zip' }], has_more: false, cursor: 'cursor' },
  ])('rejects malformed listing responses', async response => {
    const http = dropboxBoundary([json(response)]);
    await expect(createBackupRemote(dropbox, http.fetcher).list()).rejects.toThrow(/^Dropbox invalid response$/);
  });

  it('rejects a pagination loop', async () => {
    const http = dropboxBoundary([json({ entries: [], has_more: true, cursor: 'same' }), json({ entries: [], has_more: true, cursor: 'same' })]);
    await expect(createBackupRemote(dropbox, http.fetcher).list()).rejects.toThrow(/^Dropbox invalid response$/);
    expect(http.requests).toHaveLength(2);
  });

  it('rejects malformed OAuth responses without exposing credentials', async () => {
    const http = boundary([json({ access_token: 'secret-token' })]);
    await expect(createBackupRemote({ ...dropbox, refreshToken: 'refresh-secret', appKey: 'app-key', appSecret: 'app-secret' }, http.fetcher).list()).rejects.toThrow(/^Dropbox invalid response$/);
  });

  it('refuses to call Dropbox without a long-lived Refresh token and App key', async () => {
    for (const credentials of [{ refreshToken: '' }, { appKey: '' }]) {
      const http = boundary([]);
      await expect(createBackupRemote({ ...dropbox, ...credentials }, http.fetcher).list()).rejects.toThrow(/^Dropbox invalid credentials$/);
      expect(http.requests).toHaveLength(0);
    }
  });

  it('keeps refreshed access tokens in memory only and refreshes once per remote', async () => {
    const http = dropboxBoundary([json({ entries: [], has_more: false, cursor: 'a' }), json({ entries: [], has_more: false, cursor: 'b' })]);
    const remote = createBackupRemote(dropbox, http.fetcher);
    await remote.list(); await remote.list();
    expect(http.refreshes).toHaveLength(1);
    expect(Object.fromEntries(new URLSearchParams(http.refreshes[0]!.init.body as string))).toEqual({ grant_type: 'refresh_token', refresh_token: 'secret-refresh', client_id: 'app-key' });
    expect(dropbox).not.toHaveProperty('token');
  });

  it('rejects a non-bearer OAuth token', async () => {
    const http = boundary([json({ access_token: 'fresh-token', expires_in: 14400, token_type: 'basic' })]);
    await expect(createBackupRemote({ ...dropbox, refreshToken: 'refresh-secret', appKey: 'app-key', appSecret: 'app-secret' }, http.fetcher).list()).rejects.toThrow(/^Dropbox invalid response$/);
    expect(http.requests).toHaveLength(1);
  });

  it('rejects folder metadata in an upload result', async () => {
    const http = dropboxBoundary([json({ '.tag': 'folder', ...metadata('/backup.zip') })]);
    await expect(createBackupRemote(dropbox, http.fetcher).upload('backup.zip', await archive())).rejects.toThrow(/^Dropbox invalid response$/);
  });

  it('stops an upload session after a failed append without committing the archive', async () => {
    const file = await archive('');
    const handle = await open(file, 'r+');
    await handle.truncate(151 * 1024 * 1024);
    await handle.close();
    const http = dropboxBoundary([json({ session_id: 'session-1' }), json({ error_summary: 'secret-token' }, 409)]);
    await expect(createBackupRemote(dropbox, http.fetcher).upload('backup.zip', file)).rejects.toThrow(/^Dropbox HTTP 409$/);
    expect(http.requests).toHaveLength(2);
    expect(http.requests[1]!.url).toBe('https://content.dropboxapi.com/2/files/upload_session/append_v2');
  });
});

describe('remote input guards', () => {
  it.each(['webdav', 'dropbox'] as const)('rejects unsafe names before any %s request', async provider => {
    const http = boundary([]);
    const remote = createBackupRemote({ ...config, provider }, http.fetcher);
    for (const name of ['', '.', '..', '../backup.zip', 'a/backup.zip', 'a\\backup.zip', 'a..zip', 'a%2f.zip', 'a#b.zip', 'a?b.zip', 'a\n.zip', ' a.zip']) {
      await expect(remote.remove(name)).rejects.toThrow(/filename/);
      await expect(remote.upload(name, '/does/not/exist')).rejects.toThrow(/filename/);
      await expect(remote.download(name, '/does/not/exist')).rejects.toThrow(/filename/);
    }
    expect(http.requests).toHaveLength(0);
  });

  it.each(['http://dav.example.com/dav/', 'https://user:secret@dav.example.com/dav/', 'https://dav.example.com/dav/?secret=1'])('rejects unsafe WebDAV base URLs', url => {
    const http = boundary([]);
    expect(() => createBackupRemote({ ...config, url }, http.fetcher)).toThrow(/WebDAV/);
    expect(http.requests).toHaveLength(0);
  });

  it.each(['../other', 'a/../other', 'a\\other', 'a\nother'])('rejects unsafe remote directories for all providers', directory => {
    for (const provider of ['webdav', 'jianguoyun', 'dropbox'] as const) {
      expect(() => createBackupRemote({ ...config, provider, directory }, boundary([]).fetcher)).toThrow(/directory/);
    }
  });

  it('allows harmless double dots inside a remote directory name', async () => {
    const http = boundary([new Response(null, { status: 204 })]);
    await createBackupRemote({ ...config, directory: 'foo..bar' }, http.fetcher).remove('backup.zip');
    expect(http.requests[0]!.url).toBe('https://dav.example.com/dav/foo..bar/backup.zip');
  });
});
