import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { defaultHome, loadConfig } from '../src/config.js';

describe('loadConfig', () => {
  it('creates token + port on first run and reuses them afterwards', () => {
    const home = mkdtempSync(join(tmpdir(), 'tb-'));
    const a = loadConfig(home);
    expect(a.created).toBe(true); expect(a.token).toHaveLength(43); expect(a.port).toBe(3777);
    expect(a.dbPath).toBe(join(home, 'taskboard.db'));
    const b = loadConfig(home);
    expect(b.created).toBe(false); expect(b.token).toBe(a.token);
    expect(JSON.parse(readFileSync(join(home, 'config.json'), 'utf8'))).toEqual({ token: a.token, mcpToken: a.mcpToken, port: 3777, backupPassword: a.backupPassword });
    expect(b.backupPassword).toBe(a.backupPassword);
    expect(a.mcpToken).toHaveLength(43);
    expect(a.mcpToken).not.toBe(a.token);
    expect(b.mcpToken).toBe(a.mcpToken);
  });
  it('publicUrl 从 config.json 读，环境变量优先，去尾斜杠', () => {
    const home = mkdtempSync(join(tmpdir(), 'tb-pub-'));
    expect(loadConfig(home).publicUrl).toBeUndefined();
    const file = join(home, 'config.json');
    writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file, 'utf8')), publicUrl: 'https://tb.example.com/' }));
    expect(loadConfig(home).publicUrl).toBe('https://tb.example.com');
    process.env.TASKBOARD_PUBLIC_URL = 'https://other.example.com';
    try { expect(loadConfig(home).publicUrl).toBe('https://other.example.com'); } finally { delete process.env.TASKBOARD_PUBLIC_URL; }
  });
});

describe('backupPassword', () => {
  it('generates a strong readable password once and keeps every other field of an existing config', () => {
    const home = mkdtempSync(join(tmpdir(), 'tb-pw-'));
    writeFileSync(join(home, 'config.json'), JSON.stringify({ token: 't', mcpToken: 'm', port: 3777, backup: { provider: 'webdav' } }));
    const cfg = loadConfig(home);
    expect(cfg.backupPassword).toMatch(/^[a-km-np-z2-9]{5}(?:-[a-km-np-z2-9]{5}){3}$/);
    const raw = JSON.parse(readFileSync(join(home, 'config.json'), 'utf8'));
    expect(raw).toEqual({ token: 't', mcpToken: 'm', port: 3777, backup: { provider: 'webdav' }, backupPassword: cfg.backupPassword });
    expect(loadConfig(home).backupPassword).toBe(cfg.backupPassword);
    expect(loadConfig(mkdtempSync(join(tmpdir(), 'tb-pw2-'))).backupPassword).not.toBe(cfg.backupPassword);
  });
  it('keeps a password set by the user and refuses one shorter than 12 characters', () => {
    const home = mkdtempSync(join(tmpdir(), 'tb-pw-own-'));
    writeFileSync(join(home, 'config.json'), JSON.stringify({ token: 't', mcpToken: 'm', port: 3777, backupPassword: 'my own long passphrase' }));
    expect(loadConfig(home).backupPassword).toBe('my own long passphrase');
    writeFileSync(join(home, 'config.json'), JSON.stringify({ token: 't', mcpToken: 'm', port: 3777, backupPassword: 'short' }));
    expect(() => loadConfig(home)).toThrow(/backupPassword/);
  });
});

describe('host', () => {
  it('默认只监听本机；config.json 或 TASKBOARD_HOST 可改', () => {
    const home = mkdtempSync(join(tmpdir(), 'tb-host-'));
    expect(loadConfig(home).host).toBe('127.0.0.1');
    const file = join(home, 'config.json');
    writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file, 'utf8')), host: '0.0.0.0' }));
    expect(loadConfig(home).host).toBe('0.0.0.0');
    process.env.TASKBOARD_HOST = '::';
    try { expect(loadConfig(home).host).toBe('::'); } finally { delete process.env.TASKBOARD_HOST; }
  });
});

describe('defaultHome', () => {
  it('默认指向仓库里的 data 目录', () => {
    expect(defaultHome().replace(/\\/g, '/')).toMatch(/\/data$/);
    expect(defaultHome()).not.toContain('.taskboard');
  });
  it('TASKBOARD_HOME 优先', () => {
    const home = mkdtempSync(join(tmpdir(), 'tb-env-'));
    process.env.TASKBOARD_HOME = home;
    try { expect(loadConfig().home).toBe(home); } finally { delete process.env.TASKBOARD_HOME; }
  });
});
