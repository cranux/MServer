import type { RestorePlanItem } from '../../api/types';

/** 默认勾选所有可恢复的项目。 */
export function defaultRestoreSelection(projects: readonly RestorePlanItem[]): string[] {
  return projects.filter(item => !item.blocked).map(item => item.id);
}

/** 每个项目恢复后会怎样，用于预览里的标签。 */
export function planBadge(item: RestorePlanItem): { text: string; tone: 'new' | 'warn' | 'blocked' } {
  if (item.blocked) return { text: '无法恢复', tone: 'blocked' };
  if (item.action === 'overwrite') return { text: '覆盖现有项目', tone: 'warn' };
  return { text: item.finalName === item.name ? '新建' : `新建为「${item.finalName}」`, tone: 'new' };
}

/** 确认按钮直接写明后果；有覆盖时附上丢失改动的提醒。 */
export function restoreSummary(projects: readonly RestorePlanItem[], selected: readonly string[]) {
  const chosen = projects.filter(item => !item.blocked && selected.includes(item.id));
  const overwrite = chosen.filter(item => item.action === 'overwrite').length;
  return {
    count: chosen.length,
    label: !chosen.length ? '选择要恢复的项目' : overwrite ? `覆盖并恢复 ${chosen.length} 个项目` : `恢复 ${chosen.length} 个项目`,
    warning: overwrite ? `${overwrite} 个现有项目会回到备份时的状态，之后的改动会丢失。` : null,
  };
}

/** 备份与恢复界面统一的时间格式：按服务本机时区显示。 */
export function formatBackupTime(value: string, timeZone: string, withSeconds = false): string {
  return new Intl.DateTimeFormat('zh-CN', { timeZone, month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', ...(withSeconds ? { second: '2-digit' } : {}), hour12: false }).format(new Date(value));
}
