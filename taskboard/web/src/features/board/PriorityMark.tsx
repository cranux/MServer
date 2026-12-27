import type { Priority } from '../../api/types';
import { cn } from '../../lib/cn';
import { PRIORITY_BAR, PRIORITY_LABEL, PRIORITY_TEXT } from './glyph';

/** 优先级：彩色小圆点 + 字（高/中/低），卡片、泳道、列表行、浮层共用；高优先级加粗。 */
export function PriorityLabel({ priority, done, className }: { priority: Priority; done?: boolean; className?: string }) {
  return (
    <span
      title={`优先级：${PRIORITY_LABEL[priority]}`}
      className={cn('inline-flex shrink-0 items-center gap-1 text-[11.5px] font-medium leading-none', done ? 'text-ink-3' : PRIORITY_TEXT[priority], !done && priority === 'high' && 'font-semibold', className)}
    >
      <span className={cn('size-1.5 rounded-full', done ? 'bg-ink-3/50' : PRIORITY_BAR[priority])} />
      {PRIORITY_LABEL[priority]}
    </span>
  );
}
