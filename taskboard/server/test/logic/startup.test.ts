import { describe, expect, it } from 'vitest';
import { startupText } from '../../src/logic/startup.js';

const cfg = {
  home: '/data', token: 'web-secret', mcpToken: 'mcp-secret', backupPassword: 'backup-secret',
  port: 3777, host: '127.0.0.1', created: false,
};

describe('startupText', () => {
  it('默认打印登录地址、两把 token 和备份密码', () => {
    const text = startupText(cfg, false);
    expect(text).toContain('http://localhost:3777/?token=web-secret');
    expect(text).toContain('Bearer mcp-secret');
    expect(text).toContain('backup-secret');
  });

  it('要求隐藏时一个密钥都不出现，但仍说明地址和数据目录', () => {
    const text = startupText({ ...cfg, publicUrl: 'https://tb.example.com', created: true }, true);
    expect(text).not.toMatch(/secret/);
    expect(text).toContain('https://tb.example.com');
    expect(text).toContain('/data');
    expect(text).toContain('127.0.0.1:3777');
  });

  it('首次启动时说明 token 是新生成的', () => {
    expect(startupText({ ...cfg, created: true }, false)).toContain('new, saved to config.json');
    expect(startupText(cfg, false)).not.toContain('new, saved');
  });

  it('接入了云效才提，并列出空间', () => {
    expect(startupText(cfg, false)).not.toContain('云效');
    expect(startupText({ ...cfg, yunxiao: { spaces: ['甲', '乙'] } }, true)).toContain('已接入（甲、乙）');
  });
});
