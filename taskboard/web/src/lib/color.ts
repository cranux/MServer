/** 由名字稳定推导一个色相（0–359），给项目徽标用。 */
export function hueOf(name: string): number {
  let h = 0;
  for (const ch of name) h = (h * 31 + ch.codePointAt(0)!) >>> 0;
  return h % 360;
}
