import { Check } from 'lucide-react';
import { cn } from '../../lib/cn';

/** 品牌标：紫色圆角方块 + 白勾（侧栏、令牌页、favicon 同一图形）。 */
export function BrandMark({ size = 'sm', className }: { size?: 'sm' | 'md'; className?: string }) {
  const md = size === 'md';
  return (
    <span aria-hidden className={cn('grid shrink-0 place-items-center bg-accent text-accent-ink shadow-1', md ? 'size-10 rounded-[12px]' : 'size-7 rounded-[9px]', className)}>
      <Check size={md ? 22 : 16} strokeWidth={3} />
    </span>
  );
}
