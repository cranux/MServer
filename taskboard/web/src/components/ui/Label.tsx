import type { ReactNode } from 'react';
import { cn } from '../../lib/cn';

/** 小节标签：小号半粗灰字，检视面板各段共用。 */
export function Label({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn('flex items-center gap-2 text-[12px] font-semibold text-ink-3', className)}>{children}</div>;
}
