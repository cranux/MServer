export interface BackupReturn { tone: 'success' | 'error'; message: string }

/** Dropbox 授权回调跳回看板时带的固定结果（?backup=dropbox-*）；其他值一律忽略。 */
const RETURNS: Record<string, BackupReturn> = {
  'dropbox-connected': { tone: 'success', message: 'Dropbox 已连接，设置已保存。之后每次备份自动续期授权，不用再管 token。' },
  'dropbox-denied': { tone: 'error', message: '已在 Dropbox 取消授权，备份设置没有改变。' },
  'dropbox-expired': { tone: 'error', message: '授权链接已失效（10 分钟内有效，且只能用一次），请重新连接 Dropbox。' },
  'dropbox-failed': { tone: 'error', message: 'Dropbox 授权没有完成，备份设置没有改变。请检查 App key、回调地址和权限后重试。' },
};

export function backupReturn(value: string | null): BackupReturn | null {
  return value && Object.hasOwn(RETURNS, value) ? RETURNS[value]! : null;
}
