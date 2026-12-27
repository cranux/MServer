import { Checkbox as C } from 'radix-ui';
import { Check, Minus } from 'lucide-react';
import { cn } from '../../lib/cn';

interface Props {
  checked: boolean | 'indeterminate'; onCheckedChange: (checked: boolean) => void;
  id?: string; disabled?: boolean; className?: string;
  'aria-label'?: string; 'aria-describedby'?: string;
}

/** 复选框：16px 圆角方块，勾选后填主色；支持「部分选中」三态。放进 <label> 里点文字也能切换。 */
export function Checkbox({ checked, onCheckedChange, className, ...props }: Props) {
  return (
    <C.Root
      checked={checked} onCheckedChange={next => onCheckedChange(next === true)} {...props}
      className={cn('field grid size-4 shrink-0 place-items-center rounded-[6px] border border-line-strong transition-[background-color,border-color,box-shadow] duration-150 hover:border-ink-3 disabled:cursor-not-allowed disabled:opacity-40 data-[state=checked]:border-accent data-[state=checked]:bg-accent data-[state=indeterminate]:border-accent data-[state=indeterminate]:bg-accent', className)}
    >
      <C.Indicator className="grid animate-check place-items-center text-accent-ink">
        {checked === 'indeterminate' ? <Minus size={11} strokeWidth={3.2} /> : <Check size={11} strokeWidth={3.2} />}
      </C.Indicator>
    </C.Root>
  );
}
