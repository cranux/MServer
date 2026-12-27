import { Switch as S } from 'radix-ui';
import { cn } from '../../lib/cn';

interface Props {
  checked: boolean; onCheckedChange: (checked: boolean) => void;
  id?: string; disabled?: boolean; className?: string;
  'aria-label'?: string; 'aria-describedby'?: string;
}

/** 开关：用于「立即生效的开 / 关」，比复选框更像设置项。 */
export function Switch({ checked, onCheckedChange, className, ...props }: Props) {
  return (
    <S.Root
      checked={checked} onCheckedChange={onCheckedChange} {...props}
      className={cn('relative inline-flex h-5 w-9 shrink-0 items-center rounded-full bg-line-strong transition-[background-color] duration-200 ease-out-quart disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-accent', className)}
    >
      <S.Thumb className="block size-[14px] translate-x-[2px] rounded-full bg-white shadow-[0_1px_3px_rgba(0,0,0,0.35)] transition-transform duration-200 ease-out-quart data-[state=checked]:translate-x-[18px]" />
    </S.Root>
  );
}
