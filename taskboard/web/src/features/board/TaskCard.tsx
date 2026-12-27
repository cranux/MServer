import { forwardRef, type HTMLAttributes } from 'react';
import type { TaskTree } from '../../api/types';
import { cn } from '../../lib/cn';
import { plainText } from '../../lib/plainText';
import { timeAgo } from '../../lib/time';
import { AddSubtask } from './AddSubtask';
import { PriorityLabel } from './PriorityMark';
import { SourceBadge } from './SourceBadge';
import { StatusIcon } from './StatusIcon';
import { useBoardContext } from './useBoard';

interface Props extends HTMLAttributes<HTMLElement> { task: TaskTree; fresh?: boolean; selected?: boolean; onOpen?: (t: TaskTree) => void; dragging?: boolean; overlay?: boolean }

/** 未拆分任务的卡片。拆出第一条子任务后它就升级成泳道，不再由这里画。 */
export const TaskCard = forwardRef<HTMLElement, Props>(function TaskCard({ task, fresh, selected, onOpen, dragging, overlay, className, ...rest }, ref) {
  const { updateTask } = useBoardContext();
  const done = task.status === 'done';

  return (
    <article
      ref={ref}
      {...rest}
      onClick={() => onOpen?.(task)}
      aria-selected={selected}
      className={cn(
        'group relative rounded-card surface p-3.5 transition-[opacity,border-color,box-shadow] duration-150',
        selected && 'surface-selected',
        !overlay && 'surface-hover',
        overlay && '!shadow-2 cursor-grabbing',
        dragging && 'opacity-30',
        fresh && 'animate-card-in',
        className,
      )}
    >
      <div className="flex items-start gap-2">
        <button
          title={done ? '重新打开' : '标记完成'}
          onClick={e => { e.stopPropagation(); void updateTask(task.id, { status: done ? 'todo' : 'done' }); }}
          className="-m-1 grid size-7 shrink-0 place-items-center rounded-full transition-colors duration-150 hover:bg-hover"
        >
          <StatusIcon status={task.status} />
        </button>
        <div className="min-w-0 flex-1">
          <h3 className={cn('text-[14px] font-semibold leading-5', done ? 'text-ink-3 line-through decoration-ink-3/50' : 'text-ink')}>{task.title}</h3>
          {task.note && !done && <p className="mt-0.5 line-clamp-1 text-[12px] leading-5 text-ink-3">{plainText(task.note)}</p>}

          <footer className="mt-2.5 flex flex-wrap items-center gap-2 text-[11.5px] text-ink-3">
            <SourceBadge task={task} />
            <PriorityLabel priority={task.priority} done={done} />
            <span className="ml-auto tabular-nums">{timeAgo(done && task.completed_at ? task.completed_at : task.created_at)}</span>
            {/* 拆出第一条子任务的入口：平时不出声，鼠标过来才现身 */}
            <AddSubtask parentId={task.id} label="子任务" className="rounded-full px-1.5 text-ink-3 opacity-0 transition-[opacity,color,background-color] duration-150 hover:bg-hover hover:text-accent focus-visible:opacity-100 group-hover:opacity-100" />
          </footer>
        </div>
      </div>
    </article>
  );
});
