import { extendTailwindMerge } from 'tailwind-merge';

/** 认识 styles.css @theme 里自定义的圆角与阴影档位，后写的 class 才能覆盖它们。 */
const merge = extendTailwindMerge({ extend: { theme: { radius: ['control', 'card', 'panel'], shadow: ['1', '2'] } } });

/** 拼接 class；冲突的工具类以后写的为准（组件默认值可被调用方的 className 覆盖）。 */
export const cn = (...xs: Array<string | false | null | undefined>) => merge(xs.filter(Boolean).join(' '));
