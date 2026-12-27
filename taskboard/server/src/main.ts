import { serve } from '@hono/node-server';
import { existsSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadConfig } from './config.js';
import { createApp } from './http/app.js';
import { mcpRoute } from './mcp/route.js';
import { startupText } from './logic/startup.js';
import { createYunxiaoClient } from './integrations/yunxiao.js';
import { createServices } from './service/index.js';
import { startBackupScheduler } from './service/backup-scheduler.js';
import { BackupSettingsStore } from './storage/backup-settings.js';
import { createBlobStore } from './storage/blobs.js';
import { openDb } from './store/db.js';

const cfg = loadConfig();
const blobs = createBlobStore(join(cfg.home, 'files'));
const backupDeps = { blobs, backupSettings: new BackupSettingsStore(cfg.home), backupPassword: cfg.backupPassword, restoreTempDir: join(cfg.home, 'tmp', 'restore') };
const services = createServices(openDb(cfg.dbPath), cfg.yunxiao
  ? { yunxiao: createYunxiaoClient(cfg.yunxiao), yunxiaoSpaces: cfg.yunxiao.spaces, ...backupDeps }
  : backupDeps);
const webDist = join(dirname(fileURLToPath(import.meta.url)), '../../web/dist');
const app = createApp({
  services,
  token: cfg.token,
  mcp: mcpRoute(services, { publicUrl: cfg.publicUrl, dataDir: cfg.home }),
  mcpToken: cfg.mcpToken,
  staticDir: existsSync(webDist) ? relative(process.cwd(), webDist) : undefined,
  publicUrl: cfg.publicUrl,
});

if (services.backup) startBackupScheduler(services.backup);
serve({ fetch: app.fetch, port: cfg.port, hostname: cfg.host }, () => {
  console.log(startupText(cfg, process.env.TASKBOARD_HIDE_SECRETS === '1'));
});
