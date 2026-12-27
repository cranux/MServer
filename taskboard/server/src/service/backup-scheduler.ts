import type { BackupService } from './backup.js';

/** 首次启动检查当天的计划，之后每 30 秒检查一次；具体去重规则由服务负责。 */
export function startBackupScheduler(backup: Pick<BackupService, 'tick'>): () => void {
  const check = () => {
    void backup.tick(new Date()).catch(() => {
      console.error('定时备份检查失败，请检查本地备份配置及目录权限');
    });
  };
  check();
  const timer = setInterval(check, 30_000);
  timer.unref();
  return () => clearInterval(timer);
}
