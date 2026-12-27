import { Dialog as D } from 'radix-ui';
import { X } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '../../lib/cn';

type Size = 'sm' | 'md' | 'lg';
interface Props { open: boolean; onOpenChange: (o: boolean) => void; title: string; description?: string; children: ReactNode; side?: 'center' | 'right'; size?: Size; className?: string; hideTitle?: boolean }

const widths: Record<Size, string> = {
  sm: 'w-[min(420px,calc(100vw-32px))]',
  md: 'w-[min(520px,calc(100vw-32px))]',
  lg: 'w-[min(760px,calc(100vw-32px))]',
};

/** 居中对话框或右侧抽屉（side="right"）。hideTitle 时标题只给读屏，关闭按钮浮在右上角，内容自己排版。 */
export function Dialog({ open, onOpenChange, title, description, children, side = 'center', size = 'md', className, hideTitle }: Props) {
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-40 bg-[var(--overlay)] backdrop-blur-[3px] animate-fade-in" />
        <D.Content
          className={cn(
            'surface fixed z-50 flex flex-col text-ink !shadow-2 focus:outline-none',
            side === 'center'
              ? cn('left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 rounded-[24px] p-6 animate-card-in', widths[size])
              : 'right-3 top-3 bottom-3 w-[min(460px,calc(100vw-24px))] rounded-panel p-6 animate-sheet-in',
            className,
          )}
        >
          <div className={cn('flex items-start justify-between gap-4', hideTitle ? 'absolute right-3.5 top-3.5 z-10' : 'mb-5')}>
            <div className={cn('min-w-0', hideTitle && 'sr-only')}>
              <D.Title className="text-[17px] font-bold tracking-tight">{title}</D.Title>
              {description ? <D.Description className="mt-1.5 text-[13px] leading-relaxed text-ink-2">{description}</D.Description> : <D.Description className="sr-only">{title}</D.Description>}
            </div>
            <D.Close className="-mr-1 -mt-1 grid size-8 shrink-0 place-items-center rounded-full text-ink-3 transition-colors duration-150 hover:bg-hover hover:text-ink" aria-label="关闭"><X size={16} /></D.Close>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto">{children}</div>
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}
