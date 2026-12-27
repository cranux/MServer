import { randomBytes, randomInt } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export interface YunxiaoConfig { token: string; org: string; domain?: string; spaces?: string[] }
export interface Config {
  home: string;
  /** 网页与 REST 用；人手上的那把 */
  token: string;
  /** MCP 专用；只能打开 /mcp，打不开 /api */
  mcpToken: string;
  port: number;
  /** 监听地址；默认只监听本机，公网交给反向代理 */
  host: string;
  /** 公网地址（如 https://tb.example.com）；填了 MCP 给 AI 的文件引用就用它，不填用本机路径 */
  publicUrl?: string;
  /** 云盘备份的加密密码；恢复备份也靠它。缺失时自动生成并写回 config.json */
  backupPassword: string;
  dbPath: string;
  created: boolean;
  yunxiao?: YunxiaoConfig;
}

/**
 * 数据目录：默认是仓库里的 `data/`（`server/src` 与 `server/dist` 到仓库根同为两级），
 * 任务库、下载的文件、配置都在一起，便于整体备份；`TASKBOARD_HOME` 可覆盖。
 */
export const defaultHome = (): string => join(dirname(fileURLToPath(import.meta.url)), '../../data');

/** 约 99 bit 的易读密码：去掉 i l o 0 1，每 5 位一组。 */
const PASSWORD_ALPHABET = 'abcdefghjkmnpqrstuvwxyz23456789';
function generateBackupPassword(): string {
  return Array.from({ length: 4 }, () => Array.from({ length: 5 }, () => PASSWORD_ALPHABET[randomInt(PASSWORD_ALPHABET.length)]).join('')).join('-');
}

/** 读取 <data>/config.json；首次运行生成随机 token。 */
function envYunxiao(): YunxiaoConfig | undefined {
  const { YUNXIAO_TOKEN: token, YUNXIAO_ORG: org, YUNXIAO_DOMAIN: domain, YUNXIAO_SPACES: spaces } = process.env;
  if (!token || !org) return undefined;
  return { token, org, domain, spaces: spaces?.split(',').map(s => s.trim()).filter(Boolean) };
}

export function loadConfig(home = process.env.TASKBOARD_HOME ?? defaultHome()): Config {
  mkdirSync(home, { recursive: true });
  const file = join(home, 'config.json');
  const created = !existsSync(file);
  if (created) writeFileSync(file, JSON.stringify({ token: randomBytes(32).toString('base64url'), mcpToken: randomBytes(32).toString('base64url'), port: 3777 }, null, 2) + '\n');
  const raw = JSON.parse(readFileSync(file, 'utf8')) as { token: string; mcpToken?: string; port: number; host?: string; publicUrl?: string; yunxiao?: YunxiaoConfig; backupPassword?: unknown };
  // 老配置只有一把 token，补一把 MCP 专用的；备份密码同样缺了就补
  const missingMcp = !raw.mcpToken;
  const missingPassword = raw.backupPassword === undefined;
  if (missingMcp) raw.mcpToken = randomBytes(32).toString('base64url');
  if (missingPassword) raw.backupPassword = generateBackupPassword();
  if (missingMcp || missingPassword) writeFileSync(file, JSON.stringify(raw, null, 2) + '\n');
  if (typeof raw.backupPassword !== 'string' || [...raw.backupPassword].length < 12) {
    throw new Error(`${file} 的 backupPassword 至少需要 12 个字符`);
  }
  const backupPassword = raw.backupPassword;
  const yunxiao = envYunxiao() ?? raw.yunxiao;
  const publicUrl = (process.env.TASKBOARD_PUBLIC_URL ?? raw.publicUrl)?.trim().replace(/\/+$/, '') || undefined;
  const host = process.env.TASKBOARD_HOST ?? raw.host ?? '127.0.0.1';
  return { home, token: raw.token, mcpToken: raw.mcpToken!, port: raw.port, host, publicUrl, backupPassword, dbPath: join(home, 'taskboard.db'), created, yunxiao };
}
