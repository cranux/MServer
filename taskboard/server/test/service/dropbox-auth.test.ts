import { createHash } from 'node:crypto';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import type { BackupConfigInput } from '../../src/logic/backup.js';
import type { BackupService } from '../../src/service/backup.js';
import { AppError } from '../../src/service/errors.js';
import { DropboxAuthService } from '../../src/service/dropbox-auth.js';

const REDIRECT = 'http://localhost:3777/api/backup/dropbox/callback';
const input = (): BackupConfigInput => ({
  provider: 'dropbox', url: '', username: '', appKey: 'public-key', directory: 'TaskBoard',
  projectIds: ['project-a', 'project-b'], enabled: true, time: '04:30',
});
const tokenReply = (value: unknown = { access_token: 'private-access', refresh_token: 'private-refresh', token_type: 'bearer', expires_in: 14400 }, status = 200) =>
  new Response(JSON.stringify(value), { status, headers: { 'content-type': 'application/json' } });

let now: number;
let backup: { validateConfiguration: Mock<BackupService['validateConfiguration']>; configure: Mock<BackupService['configure']> };
let fetcher: ReturnType<typeof vi.fn<typeof fetch>>;
let service: DropboxAuthService;
beforeEach(() => {
  now = Date.UTC(2026, 9, 10, 8, 0);
  backup = { validateConfiguration: vi.fn<BackupService['validateConfiguration']>(() => ['project-a', 'project-b']), configure: vi.fn<BackupService['configure']>() };
  fetcher = vi.fn<typeof fetch>().mockResolvedValue(tokenReply());
  service = new DropboxAuthService(backup, fetcher, () => now);
});
const stateOf = (url: string) => new URL(url).searchParams.get('state')!;
const exchanged = () => Object.fromEntries(new URLSearchParams(fetcher.mock.calls[0]![1]!.body as string));

describe('DropboxAuthService.start', () => {
  it('builds an offline PKCE authorization URL valid for ten minutes', () => {
    const authorization = service.start(input(), REDIRECT);
    const url = new URL(authorization.authorizationUrl);
    expect(url.origin + url.pathname).toBe('https://www.dropbox.com/oauth2/authorize');
    expect(Object.fromEntries(url.searchParams)).toMatchObject({
      client_id: 'public-key', response_type: 'code', token_access_type: 'offline', code_challenge_method: 'S256',
      redirect_uri: REDIRECT, scope: 'files.content.write files.content.read files.metadata.read',
    });
    expect(url.searchParams.get('state')).toMatch(/^[A-Za-z0-9_-]{43,}$/);
    expect(authorization).toMatchObject({ redirectUri: REDIRECT, expiresAt: new Date(now + 600_000).toISOString() });
    expect(backup.validateConfiguration).toHaveBeenCalledWith(input());
  });

  it('validates the configuration before creating a pending authorization', async () => {
    backup.validateConfiguration.mockImplementation(() => { throw AppError.notFound('project'); });
    expect(() => service.start(input(), REDIRECT)).toThrowError(expect.objectContaining({ code: 'NOT_FOUND' }));
    expect(() => service.start({ ...input(), provider: 'webdav' }, REDIRECT)).toThrowError(expect.objectContaining({ code: 'VALIDATION' }));
  });

  it('rejects callbacks Dropbox would refuse: plain HTTP outside loopback', () => {
    for (const redirect of ['http://192.168.1.5:3777/api/backup/dropbox/callback', 'ftp://localhost/api/backup/dropbox/callback']) {
      expect(() => service.start(input(), redirect)).toThrowError(expect.objectContaining({ code: 'VALIDATION' }));
    }
    for (const redirect of ['https://board.example.test/api/backup/dropbox/callback', 'http://127.0.0.1:3777/api/backup/dropbox/callback']) {
      expect(() => service.start(input(), redirect)).not.toThrow();
    }
  });
});

describe('DropboxAuthService.complete', () => {
  it('exchanges the code with the PKCE verifier and saves only the Refresh token with the start snapshot', async () => {
    const snapshot = input();
    const { authorizationUrl } = service.start(snapshot, REDIRECT);
    snapshot.projectIds.push('changed-later');
    await expect(service.complete({ state: stateOf(authorizationUrl), code: 'private-code' }, REDIRECT)).resolves.toBe('connected');
    expect(fetcher.mock.calls[0]![0]).toBe('https://api.dropboxapi.com/oauth2/token');
    const form = exchanged();
    expect(form).toMatchObject({ grant_type: 'authorization_code', code: 'private-code', client_id: 'public-key', redirect_uri: REDIRECT });
    expect(form).not.toHaveProperty('client_secret');
    const challenge = new URL(authorizationUrl).searchParams.get('code_challenge');
    expect(createHash('sha256').update(form.code_verifier!).digest('base64url')).toBe(challenge);
    expect(form.code_verifier).toMatch(/^[A-Za-z0-9_-]{43,128}$/);
    expect(backup.configure).toHaveBeenCalledWith(input(), { refreshToken: 'private-refresh' });
  });

  it('accepts a state only once', async () => {
    const state = stateOf(service.start(input(), REDIRECT).authorizationUrl);
    await service.complete({ state, code: 'private-code' }, REDIRECT);
    await expect(service.complete({ state, code: 'private-code' }, REDIRECT)).resolves.toBe('expired');
    expect(fetcher).toHaveBeenCalledOnce();
  });

  it('treats unknown, missing and expired states as expired without contacting Dropbox', async () => {
    const state = stateOf(service.start(input(), REDIRECT).authorizationUrl);
    await expect(service.complete({ state: 'unknown', code: 'c' }, REDIRECT)).resolves.toBe('expired');
    await expect(service.complete({ code: 'c' }, REDIRECT)).resolves.toBe('expired');
    now += 600_000;
    await expect(service.complete({ state, code: 'c' }, REDIRECT)).resolves.toBe('expired');
    expect(fetcher).not.toHaveBeenCalled();
    expect(backup.configure).not.toHaveBeenCalled();
  });

  it('reports a denial and consumes the state', async () => {
    const state = stateOf(service.start(input(), REDIRECT).authorizationUrl);
    await expect(service.complete({ state, error: 'access_denied' }, REDIRECT)).resolves.toBe('denied');
    await expect(service.complete({ state, code: 'c' }, REDIRECT)).resolves.toBe('expired');
    expect(fetcher).not.toHaveBeenCalled();
  });

  it('fails without saving when the callback address changed or the code is missing', async () => {
    const first = stateOf(service.start(input(), REDIRECT).authorizationUrl);
    await expect(service.complete({ state: first, code: 'c' }, 'https://other.example/api/backup/dropbox/callback')).resolves.toBe('failed');
    const second = stateOf(service.start(input(), REDIRECT).authorizationUrl);
    await expect(service.complete({ state: second }, REDIRECT)).resolves.toBe('failed');
    expect(fetcher).not.toHaveBeenCalled();
    expect(backup.configure).not.toHaveBeenCalled();
  });

  it.each([
    ['network error', () => Promise.reject(new Error('private-code private-refresh'))],
    ['HTTP error', () => Promise.resolve(tokenReply({ error_description: 'private-code' }, 400))],
    ['missing refresh token', () => Promise.resolve(tokenReply({ access_token: 'private-access', token_type: 'bearer', expires_in: 14400 }))],
    ['malformed refresh token', () => Promise.resolve(tokenReply({ refresh_token: 'has space\n' }))],
    ['invalid JSON', () => Promise.resolve(new Response('private-code', { status: 200 }))],
  ])('fails safely on %s without saving', async (_name, reply) => {
    fetcher.mockImplementationOnce(reply as () => Promise<Response>);
    const state = stateOf(service.start(input(), REDIRECT).authorizationUrl);
    await expect(service.complete({ state, code: 'private-code' }, REDIRECT)).resolves.toBe('failed');
    expect(backup.configure).not.toHaveBeenCalled();
  });

  it('fails when saving is refused, for example while a backup is running', async () => {
    backup.configure.mockImplementation(() => { throw new AppError('BACKUP_BUSY', 'busy', 409); });
    const state = stateOf(service.start(input(), REDIRECT).authorizationUrl);
    await expect(service.complete({ state, code: 'c' }, REDIRECT)).resolves.toBe('failed');
  });

  it('keeps a bounded number of pending authorizations, dropping the oldest', async () => {
    const states = Array.from({ length: 25 }, () => stateOf(service.start(input(), REDIRECT).authorizationUrl));
    await expect(service.complete({ state: states[0], code: 'c' }, REDIRECT)).resolves.toBe('expired');
    await expect(service.complete({ state: states[24], code: 'c' }, REDIRECT)).resolves.toBe('connected');
  });
});
