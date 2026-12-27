import { LoaderCircle } from 'lucide-react';
import type { ButtonHTMLAttributes, ReactNode } from 'react';
import { cn } from '../../lib/cn';

type Variant = 'primary' | 'ghost' | 'danger' | 'outline';
/** icon / icon-sm：只有图标的方形按钮（32 / 28px），图标不会被内边距挤小。 */
type Size = 'sm' | 'md' | 'icon' | 'icon-sm';
interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant; size?: Size;
  /** 文字前的图标；loading 时换成转圈 */
  icon?: ReactNode;
  /** 进行中：显示转圈并禁用 */
  loading?: boolean;
}

const variants: Record<Variant, string> = {
  primary: 'btn-primary text-accent-ink disabled:text-accent/80 disabled:opacity-100',
  ghost: 'text-ink-2 hover:text-ink hover:bg-hover',
  outline: 'border border-line bg-card text-ink shadow-1 hover:border-line-strong hover:bg-card-hover',
  danger: 'border border-danger/30 bg-danger/10 text-danger hover:border-danger/50 hover:bg-danger/15',
};
const sizes: Record<Size, string> = {
  sm: 'h-8 px-3 text-[13px] gap-1.5',
  md: 'h-9 px-3.5 text-sm gap-2',
  icon: 'size-8 text-[13px]',
  'icon-sm': 'size-7 rounded-[8px] text-[12px]',
};

export function Button({ variant = 'outline', size = 'md', className, icon, loading, disabled, children, ...props }: Props) {
  return (
    <button
      className={cn('inline-flex shrink-0 items-center justify-center rounded-control font-semibold whitespace-nowrap select-none transition-[background,color,border-color,box-shadow,filter,transform] duration-150 ease-out-quart active:scale-[0.97] disabled:opacity-50 disabled:pointer-events-none [&_svg]:shrink-0', variants[variant], sizes[size], className)}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      {...props}
    >
      {loading ? <LoaderCircle size={14} className="animate-spin" /> : icon}
      {children}
    </button>
  );
}
