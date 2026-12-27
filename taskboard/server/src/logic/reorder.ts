/** 把 movedId 插到 beforeId 之前（null 或未知 → 末尾），返回新顺序。 */
export function reorder(ids: readonly string[], movedId: string, beforeId: string | null): string[] {
  if (movedId === beforeId) return [...ids];
  const rest = ids.filter(id => id !== movedId);
  const at = beforeId === null ? -1 : rest.indexOf(beforeId);
  if (at === -1) return [...rest, movedId];
  rest.splice(at, 0, movedId);
  return rest;
}
