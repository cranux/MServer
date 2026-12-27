import { RadioGroup as R } from 'radix-ui';
import type { ReactNode } from 'react';
import { cn } from '../../lib/cn';

export interface RadioCard<T extends string> { value: T; label: string; description?: string; icon?: ReactNode }
interface Props<T extends string> {
  value: T; onValueChange: (value: T) => void; options: readonly RadioCard<T>[];
  'aria-label'?: string; 'aria-labelledby'?: string; disabled?: boolean; className?: string;
}

/** 卡片式单选：选项少（2–4 个）且值得一眼看全时代替下拉。方向键切换。 */
export function RadioCards<T extends string>({ value, onValueChange, options, disabled, className, ...aria }: Props<T>) {
  return (
    <R.Root value={value} onValueChange={next => onValueChange(next as T)} disabled={disabled} {...aria}
      className={cn('grid gap-2', options.length === 2 ? 'grid-cols-2' : 'grid-cols-1 min-[440px]:grid-cols-3', className)}>
      {options.map(option => {
        const checked = option.value === value;
        return (
          <R.Item key={option.value} value={option.value}
            className={cn('surface group relative grid min-w-0 grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2.5 rounded-card p-3 text-left transition-[border-color,box-shadow,background-color] duration-150 disabled:cursor-not-allowed disabled:opacity-60 min-[440px]:grid-cols-[auto_minmax(0,1fr)] min-[440px]:items-start',
              checked ? 'surface-selected bg-[color-mix(in_oklab,var(--accent)_7%,var(--card))]' : 'surface-hover')}>
            {/* 窄屏一行：图标 | 文字 | 圆点；宽屏竖排：图标和圆点在上，文字在下 */}
            {option.icon && (
              <span className={cn('col-start-1 row-start-1 grid size-8 place-items-center rounded-control transition-colors duration-150', checked ? 'bg-accent text-accent-ink' : 'track text-ink-2 group-hover:text-ink')}>
                {option.icon}
              </span>
            )}
            <span className="col-start-2 row-start-1 min-w-0 min-[440px]:col-span-2 min-[440px]:col-start-1 min-[440px]:row-start-2">
              <span className={cn('block truncate text-[13px] font-medium', checked ? 'text-ink' : 'text-ink-2')}>{option.label}</span>
              {option.description && <span className="mt-0.5 block text-[11.5px] leading-snug text-ink-3">{option.description}</span>}
            </span>
            <span aria-hidden className={cn('col-start-3 row-start-1 grid size-4 place-items-center justify-self-end rounded-full border transition-colors duration-150 min-[440px]:col-start-2 min-[440px]:mt-0.5', checked ? 'border-accent bg-accent' : 'border-line-strong')}>
              <R.Indicator className="size-1.5 rounded-full bg-accent-ink" />
            </span>
          </R.Item>
        );
      })}
    </R.Root>
  );
}
