/** 编辑框里的草稿遇到库值变化（AI / 另一台改过）时怎么走。
 *  base 是草稿的起点（上一次采用的库值）：草稿还等于它就是没动过，直接跟上新库值；
 *  动过就让位给人打的字，把新库值挂起来等人决定。 */
export function followRemote(draft: string, base: string, remote: string): { draft: string; conflict: string | null } {
  if (draft === base || draft === remote) return { draft: remote, conflict: null };
  return { draft, conflict: remote };
}
