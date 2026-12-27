import { Select as S } from 'radix-ui';
import { Check, ChevronDown } from 'lucide-react';
import { useCallback, type ReactNode } from 'react';
import { cn } from '../../lib/cn';
import { useMoreBelow } from '../../lib/useMoreBelow';

export interface SelectOption<T extends string> { value: T; label: ReactNode; disabled?: boolean }
interface Props<T extends string> {
  value: T; onValueChange: (value: T) => void; options: readonly SelectOption<T>[];
  id?: string; 'aria-label'?: string; 'aria-describedby'?: string;
  /** md = 36px 与 Input 同高；sm = 32px 与头部控件同高 */
  size?: 'sm' | 'md'; disabled?: boolean; className?: string;
}

/** 下拉选择：外观与 Input 一致，弹出层是卡片表面，选中项右侧打勾。 */
export function Select<T extends string>({ value, onValueChange, options, id, size = 'md', disabled, className, ...aria }: Props<T>) {
  const [moreRef, more] = useMoreBelow<HTMLDivElement>();
  // 打开时把当前值滚到中间：Radix 只滚到刚好露出（常贴在底边），会被底部渐隐压暗
  const viewport = useCallback((el: HTMLDivElement | null) => {
    const cleanup = moreRef(el);
    if (el) requestAnimationFrame(() => el.querySelector('[data-state=checked]')?.scrollIntoView({ block: 'center' }));
    return cleanup;
  }, [moreRef]);
  return (
    <S.Root value={value} onValueChange={next => onValueChange(next as T)} disabled={disabled}>
      <S.Trigger
        id={id} {...aria}
        className={cn('field group inline-flex w-full min-w-0 items-center justify-between gap-2 rounded-control border border-line text-left text-ink transition-[border-color,box-shadow] duration-150 hover:border-line-strong focus-visible:border-accent/50 data-[state=open]:border-accent/50 disabled:opacity-50',
          size === 'sm' ? 'h-8 px-2.5 text-[13px]' : 'h-9 px-3 text-sm', className)}
      >
        <span className="min-w-0 truncate"><S.Value /></span>
        <S.Icon asChild><ChevronDown size={14} className="shrink-0 text-ink-3 transition-transform duration-150 group-data-[state=open]:rotate-180" /></S.Icon>
      </S.Trigger>
      <S.Portal>
        <S.Content position="popper" sideOffset={6} collisionPadding={12}
          className="popover z-50 max-h-[min(320px,var(--radix-select-content-available-height))] min-w-[var(--radix-select-trigger-width)] overflow-hidden rounded-card">
          <S.Viewport ref={viewport} className={cn('p-1', more && 'fade-end')}>
            {options.map(option => (
              <S.Item key={option.value} value={option.value} disabled={option.disabled}
                className="relative flex h-8 select-none items-center gap-2 rounded-[8px] pl-2.5 pr-8 text-[13px] text-ink-2 outline-none transition-colors duration-100 data-[disabled]:opacity-40 data-[highlighted]:bg-hover data-[highlighted]:text-ink data-[state=checked]:font-medium data-[state=checked]:text-ink">
                <S.ItemText>{option.label}</S.ItemText>
                <S.ItemIndicator className="absolute right-2.5 inline-flex text-accent"><Check size={14} /></S.ItemIndicator>
              </S.Item>
            ))}
          </S.Viewport>
        </S.Content>
      </S.Portal>
    </S.Root>
  );
}
