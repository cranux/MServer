import { DropdownMenu as M } from 'radix-ui';
import { Check, ChevronDown, Minus } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '../../lib/cn';
import { useMoreBelow } from '../../lib/useMoreBelow';

export interface MultiSelectOption<T extends string> {
  value: T; label: ReactNode;
  /** 键盘按首字母跳转用的纯文本 */
  textValue: string;
  /** 行右侧的灰字（如任务数） */
  hint?: ReactNode;
  danger?: boolean;
}
interface Props<T extends string> {
  value: readonly T[]; onValueChange: (value: T[]) => void; options: readonly MultiSelectOption<T>[];
  /** 收起时触发器里显示的内容；没选任何项时显示 placeholder */
  display?: ReactNode; placeholder: string;
  /** 顶部「全部」项的文字；不传就没有这一项。全选 = 只留非 danger 的项，再点 = 清空 */
  allLabel?: string;
  id?: string; 'aria-labelledby'?: string; 'aria-describedby'?: string; disabled?: boolean; className?: string;
}

/** 选中框：和 Checkbox 组件同一个外观。 */
function Box({ state }: { state: boolean | 'indeterminate' }) {
  return (
    <span className={cn('field grid size-4 shrink-0 place-items-center rounded-[6px] border transition-colors duration-150', state ? 'border-accent bg-accent text-accent-ink' : 'border-line-strong')}>
      {state === 'indeterminate' ? <Minus size={11} strokeWidth={3.2} /> : state ? <Check size={11} strokeWidth={3.2} /> : null}
    </span>
  );
}

const item = 'flex min-h-9 cursor-pointer select-none items-center gap-2.5 rounded-[8px] px-2.5 py-1.5 text-[13px] outline-none transition-colors duration-100 data-[highlighted]:bg-hover';

/** 多选下拉：外观同 Select，展开后逐项勾选，勾选时菜单不收起。 */
export function MultiSelect<T extends string>({ value, onValueChange, options, display, placeholder, allLabel, id, disabled, className, ...aria }: Props<T>) {
  const selectable = options.filter(option => !option.danger).map(option => option.value);
  const chosen = selectable.filter(v => value.includes(v)).length;
  const all: boolean | 'indeterminate' = !chosen ? false : chosen === selectable.length ? true : 'indeterminate';
  const [viewport, more] = useMoreBelow<HTMLDivElement>();
  const toggle = (v: T, on: boolean) => onValueChange(on ? [...new Set([...value, v])] : value.filter(x => x !== v));

  return (
    // 必须保持默认的 modal：放在 Dialog 里时，对话框的滚动锁只放行登记过的区域，
    // 非模态菜单（portal 在 body 上）不登记，滚轮会被吞掉，项目一多后面的就看不到
    <M.Root>
      <M.Trigger id={id} disabled={disabled} {...aria}
        className={cn('field group inline-flex h-9 w-full min-w-0 items-center justify-between gap-2 rounded-control border border-line px-3 text-left text-sm text-ink transition-[border-color,box-shadow] duration-150 hover:border-line-strong focus-visible:border-accent/50 data-[state=open]:border-accent/50 disabled:opacity-50', className)}>
        <span className="flex min-w-0 flex-1 items-center gap-2">{value.length ? display : <span className="truncate text-ink-3">{placeholder}</span>}</span>
        <ChevronDown size={14} className="shrink-0 text-ink-3 transition-transform duration-150 group-data-[state=open]:rotate-180" />
      </M.Trigger>
      <M.Portal>
        <M.Content align="start" sideOffset={6} collisionPadding={12} loop
          className="popover z-50 flex max-h-[min(340px,var(--radix-dropdown-menu-content-available-height))] w-[var(--radix-dropdown-menu-trigger-width)] flex-col overflow-hidden rounded-card">
          <div ref={viewport} className={cn('min-h-0 flex-1 overflow-y-auto overscroll-contain p-1', more && 'fade-end')}>
            {allLabel && selectable.length > 0 && <>
              <M.CheckboxItem checked={all} onSelect={event => event.preventDefault()} textValue={allLabel}
                onCheckedChange={() => onValueChange(all === true ? [] : selectable)}
                className={cn(item, 'font-medium text-ink-2 data-[highlighted]:text-ink')}>
                <Box state={all} />{allLabel}
                <span className="ml-auto font-mono text-[11px] font-normal tabular-nums text-ink-3">{chosen}/{selectable.length}</span>
              </M.CheckboxItem>
              <M.Separator className="-mx-1 my-1 h-px bg-line" />
            </>}
            {options.map(option => {
              const checked = value.includes(option.value);
              return (
                <M.CheckboxItem key={option.value} checked={checked} textValue={option.textValue} onSelect={event => event.preventDefault()}
                  onCheckedChange={on => toggle(option.value, on)}
                  className={cn(item, option.danger ? 'text-danger data-[highlighted]:bg-danger/[0.08]' : checked ? 'text-ink' : 'text-ink-2 data-[highlighted]:text-ink')}>
                  <Box state={checked} />
                  <span className="flex min-w-0 flex-1 items-center gap-2">{option.label}</span>
                  {option.hint && <span className="shrink-0 text-[11.5px] tabular-nums text-ink-3">{option.hint}</span>}
                </M.CheckboxItem>
              );
            })}
            {!options.length && <p className="px-2.5 py-3 text-[12px] text-ink-3">没有可选的项</p>}
          </div>
        </M.Content>
      </M.Portal>
    </M.Root>
  );
}
