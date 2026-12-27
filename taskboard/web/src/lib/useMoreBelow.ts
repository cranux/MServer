import { useCallback, useState } from 'react';

type Scroll = Pick<HTMLElement, 'scrollTop' | 'clientHeight' | 'scrollHeight'>;

/** 下面还有没露出来的内容（容 1px 亚像素误差）。 */
export const moreBelow = ({ scrollTop, clientHeight, scrollHeight }: Scroll) => scrollTop + clientHeight < scrollHeight - 1;

/** 给滚动容器用：返回 ref 和「下面还有」。滚动、尺寸变化时更新，用来显示底部渐隐。 */
export function useMoreBelow<T extends HTMLElement>() {
  const [more, setMore] = useState(false);
  const ref = useCallback((el: T | null) => {
    if (!el) return;
    const update = () => setMore(moreBelow(el));
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    el.addEventListener('scroll', update, { passive: true });
    return () => { observer.disconnect(); el.removeEventListener('scroll', update); };
  }, []);
  return [ref, more] as const;
}
