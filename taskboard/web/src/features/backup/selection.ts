/** 「全部」选项的三态：全没选 / 部分 / 全选。 */
export function checkState(selected: number, total: number): boolean | 'indeterminate' {
  if (!selected) return false;
  return selected >= total ? true : 'indeterminate';
}

/** 多选下拉收起时的摘要：一两个列名字，更多只给首个 + 数量，全选时直说。空串表示显示占位文字。 */
export function selectionSummary(names: readonly string[], total: number): string {
  if (!names.length) return '';
  if (names.length === total && total > 1) return `全部项目（${total} 个）`;
  return names.length <= 2 ? names.join('、') : `${names[0]} 等 ${names.length} 个项目`;
}
