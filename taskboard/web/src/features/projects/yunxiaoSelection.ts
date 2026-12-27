const KEY = 'taskboard.yunxiao.spaces';

/**
 * 同步弹窗打开时默认勾选哪些云效项目：上次同步选的优先，其次是配置里的，都没有就全选（与旧的「留空 = 全部」一致）。
 * 云效里已经不存在的名字丢掉，顺序跟随云效。
 */
export function initialSpaces(available: readonly string[], remembered: readonly string[] | null, configured: readonly string[]): string[] {
  const wanted = remembered ?? (configured.length ? configured : available);
  return available.filter(name => wanted.includes(name));
}

/** 勾选 / 取消一个项目，结果保持云效里的顺序。 */
export function toggleSpace(available: readonly string[], selected: readonly string[], name: string, checked: boolean): string[] {
  return available.filter(n => (n === name ? checked : selected.includes(n)));
}

/** 上次同步勾选的项目；没有记录或读不出来时为 null。 */
export function rememberedSpaces(): string[] | null {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? 'null') as unknown;
    return Array.isArray(raw) ? raw.filter((s): s is string => typeof s === 'string') : null;
  } catch { return null; }
}

export function rememberSpaces(spaces: readonly string[]) {
  try { localStorage.setItem(KEY, JSON.stringify(spaces)); } catch { /* 记不住只影响下次的默认勾选 */ }
}
