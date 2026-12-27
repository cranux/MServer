import { hueOf } from '../../lib/color';
import { cn } from '../../lib/cn';

/** 项目徽标：首字 + 由名字推导的淡彩（浅色淡底深字，深色暗底亮字，靠 light-dark() 跟主题走）。 */
export function Avatar({ name, size = 'md', className }: { name: string; size?: 'sm' | 'md' | 'lg'; className?: string }) {
  const h = hueOf(name);
  const dim = { sm: 'size-5 text-[10px] rounded-[6px]', md: 'size-6 text-[11px] rounded-[8px]', lg: 'size-8 text-[13px] rounded-[10px]' }[size];
  return (
    <span
      aria-hidden
      className={cn('grid shrink-0 place-items-center font-bold uppercase leading-none', dim, className)}
      style={{
        color: `light-dark(oklch(0.47 0.13 ${h}), oklch(0.88 0.07 ${h}))`,
        background: `light-dark(oklch(0.93 0.045 ${h}), oklch(0.36 0.07 ${h}))`,
        boxShadow: `inset 0 0 0 1px light-dark(oklch(0.86 0.06 ${h} / 0.7), oklch(0.5 0.08 ${h} / 0.45))`,
      }}
    >
      {[...name.trim()][0] ?? '?'}
    </span>
  );
}
