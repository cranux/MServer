import type { Status, Task } from '../../api/types';
import { cn } from '../../lib/cn';
import { STATUS_BG } from './glyph';
import { progress } from './tree';

/** 左端先满：完成 → 进行中 → 待办，一眼看出进度涨到哪。 */
const ORDER: Status[] = ['done', 'doing', 'todo'];

/** 三色进度轨（总览 / 子任务区 / 卡片 / 列表行共用一条）。 */
export function ProgressRail({ tasks, className }: { tasks: Task[]; className?: string }) {
  const n = progress(tasks);
  return (
    <span className={cn('flex gap-px overflow-hidden rounded-full bg-track', className)}>
      {ORDER.filter(s => n[s] > 0).map(s => (
        <span key={s} className={cn(STATUS_BG[s], 'transition-[width] duration-300')} style={{ width: `${(n[s] / tasks.length) * 100}%` }} />
      ))}
    </span>
  );
}
