import type { ReactNode } from 'react';
import { cn } from '../../lib/cn';

interface Option<T extends string> { value: T; label: ReactNode; disabled?: boolean; title?: string }
interface Props<T extends string> { value: T; onChange: (v: T) => void; options: Option<T>[]; label: string; size?: 'sm' | 'md'; className?: string }

/** 分段选择器（筛选 / 状态 / 视图）。md = 32px 与其他头部控件同高。 */
export function Segmented<T extends string>({ value, onChange, options, label, size = 'md', className }: Props<T>) {
  const md = size === 'md';
  return (
    <div role="radiogroup" aria-label={label} className={cn('track inline-flex items-center rounded-full p-0.5', md ? 'h-8' : 'h-7', className)}>
      {options.map(o => (
        <button
          key={o.value} type="button" role="radio" aria-checked={value === o.value} disabled={o.disabled} title={o.title}
          onClick={() => onChange(o.value)}
          className={cn('inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-full font-medium transition-colors duration-150 disabled:opacity-40',
            md ? 'h-7 min-w-7 px-2.5 text-[12.5px]' : 'h-6 min-w-6 px-2 text-[12px]',
            value === o.value ? 'thumb text-ink' : 'text-ink-3 enabled:hover:text-ink-2')}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
