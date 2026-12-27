export interface StartupInfo {
  home: string; token: string; mcpToken: string; backupPassword: string;
  port: number; host: string; publicUrl?: string; created: boolean;
  yunxiao?: { spaces?: string[] };
}

/** 启动后打印的内容。`hideSecrets` 时不含 token、密码：由别的程序启动时，输出会进日志文件。 */
export function startupText(cfg: StartupInfo, hideSecrets: boolean): string {
  const url = cfg.publicUrl ?? `http://localhost:${cfg.port}`;
  const secrets = (lines: string[]) => (hideSecrets ? [] : lines);
  return [
    '',
    `  TaskBoard   ${url}/${hideSecrets ? '' : `?token=${cfg.token}`}`,
    ...secrets([
      `  网页 token   ${cfg.token}${cfg.created ? '   (new, saved to config.json)' : ''}`,
      `  MCP token    ${cfg.mcpToken}   (只能访问 /mcp)`,
      `  备份密码     ${cfg.backupPassword}   (云盘备份已加密，恢复需要它，请另外保存)`,
    ]),
    `  data        ${cfg.home}`,
    `  监听        ${cfg.host}:${cfg.port}`,
    ...(cfg.publicUrl ? [`  公网地址     ${cfg.publicUrl}   (AI 通过 read_file 看图)`] : []),
    ...(cfg.yunxiao ? [`  云效        已接入${cfg.yunxiao.spaces?.length ? `（${cfg.yunxiao.spaces.join('、')}）` : ''}`] : []),
    ...secrets(['', '  MCP 客户端配置:', `    URL: ${url}/mcp`, `    Authorization: Bearer ${cfg.mcpToken}`, '']),
  ].join('\n');
}
