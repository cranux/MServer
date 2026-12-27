import type { Status } from '../../api/types';
import { cn } from '../../lib/cn';
import { STATUS_COLOR } from './glyph';

/** 状态图标：待办空心圆、进行中半实心、完成实心带勾。颜色跟状态走（currentColor）。 */
export function StatusIcon({ status, size = 16, className }: { status: Status; size?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" aria-hidden className={cn('shrink-0', STATUS_COLOR[status], className)}>
      {status === 'done' ? (
        <>
          <circle cx="8" cy="8" r="7" fill="currentColor" />
          <path d="M5 8.2l2 2 4-4.3" fill="none" stroke="var(--card)" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
        </>
      ) : (
        <>
          <circle cx="8" cy="8" r="6.1" fill="none" stroke="currentColor" strokeWidth="1.75" />
          {status === 'doing' && <path d="M8 3.6a4.4 4.4 0 0 0 0 8.8z" fill="currentColor" />}
        </>
      )}
    </svg>
  );
}
