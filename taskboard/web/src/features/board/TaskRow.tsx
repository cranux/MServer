import { forwardRef, type HTMLAttributes } from 'react';
import type { Task, TaskTree } from '../../api/types';
import { cn } from '../../lib/cn';
import { plainText } from '../../lib/plainText';
import { timeAgo } from '../../lib/time';
import { NEXT_STATUS, STATUS_LABEL } from './glyph';
import { PriorityLabel } from './PriorityMark';
import { ProgressRail } from './ProgressRail';
import { SourceBadge } from './SourceBadge';
import { StatusIcon } from './StatusIcon';
import { SubtaskPopover } from './SubtaskPopover';
import { useBoardContext } from './useBoard';

interface Props extends HTMLAttributes<HTMLDivElement> { task: TaskTree; fresh?: boolean; selected?: boolean; onOpen?: (t: TaskTree) => void; dragging?: boolean; overlay?: boolean }

/** 列表视图的一行：40px 高，子任务始终缩进挂在它下面。 */
export const TaskRow = forwardRef<HTMLDivElement, Props>(function TaskRow({ task, fresh, selected, onOpen, dragging, overlay, className, ...rest }, ref) {
  const { updateTask } = useBoardContext();
  const done = task.status === 'done';
  const total = task.children.length;
  const doneCount = task.children.filter(c => c.status === 'done').length;
  const derived = total > 0;

  return (
    <div ref={ref} {...rest} className={cn('rounded-control', fresh && 'animate-card-in', dragging && 'opacity-30', className)}>
      <div
        role="row" onClick={() => onOpen?.(task)} aria-selected={selected}
        className={cn('group flex h-11 items-center gap-3 rounded-control border border-transparent px-2.5 transition-[background-color,box-shadow] duration-150',
          selected ? 'bg-accent-soft' : 'hover:bg-card hover:shadow-1',
          overlay && 'surface !shadow-2 cursor-grabbing')}
      >
        <button
          disabled={derived}
          title={derived ? '状态由子任务决定' : done ? '重新打开' : '标记完成'}
          onClick={e => { e.stopPropagation(); void updateTask(task.id, { status: done ? 'todo' : 'done' }); }}
          className="grid size-6 shrink-0 place-items-center rounded-full transition-colors duration-150 enabled:hover:bg-hover"
        >
          <StatusIcon status={task.status} />
        </button>
        <div className="flex min-w-0 flex-1 items-baseline gap-2">
          <span className={cn('max-w-full shrink-0 truncate text-[13.5px] font-semibold', done ? 'text-ink-3 line-through decoration-ink-3/50' : 'text-ink')}>{task.title}</span>
          {task.note && !done && <span className="hidden min-w-0 flex-1 basis-0 truncate text-[12px] text-ink-3 md:inline">{plainText(task.note)}</span>}
        </div>
        <PriorityLabel priority={task.priority} done={done} />
        <SourceBadge task={task} />
        {total > 0 && (
          <span className="flex shrink-0 items-center gap-1.5 text-[11px] text-ink-3" title={`子任务 ${doneCount}/${total}`}>
            <span className="hidden w-12 sm:block"><ProgressRail tasks={task.children} className="h-1.5" /></span>
            <span className="font-medium tabular-nums">{doneCount}/{total}</span>
          </span>
        )}
        <span className="hidden w-16 shrink-0 text-right text-[11.5px] tabular-nums text-ink-3 sm:inline">{timeAgo(done && task.completed_at ? task.completed_at : task.created_at)}</span>
      </div>
      {/* 拖行时的浮层只画这一行，子任务不跟着复制一份 */}
      {!overlay && task.children.map(c => <SubtaskRow key={c.id} task={c} parent={task} />)}
    </div>
  );
});

/** 列表里的子任务行：缩进挂在父行下面，点一下开的是同一个子任务弹层（不进检视面板）。 */
function SubtaskRow({ task, parent }: { task: Task; parent: TaskTree }) {
  const { updateTask, openTaskId, setOpenTaskId } = useBoardContext();
  const done = task.status === 'done';
  const next = NEXT_STATUS[task.status];
  const open = openTaskId === task.id;
  return (
    <SubtaskPopover task={task} parent={parent} open={open} onClose={() => setOpenTaskId(parent.id)}>
      <div
        role="row" aria-selected={open} onClick={() => setOpenTaskId(task.id)}
        /* 父行才可拖；从子任务行按下去不该把整组拽走 */
        onPointerDown={e => e.stopPropagation()}
        className={cn('ml-9 mr-2 flex h-9 items-center gap-2.5 rounded-control border border-transparent px-2.5 transition-[background-color,box-shadow] duration-150',
          open ? 'bg-accent-soft' : 'hover:bg-card hover:shadow-1')}
      >
        <button
          onClick={e => { e.stopPropagation(); void updateTask(task.id, { status: next }); }}
          title={`标为${STATUS_LABEL[next]}`} aria-label={`${task.title}：标为${STATUS_LABEL[next]}`}
          className="grid size-6 shrink-0 place-items-center rounded-full transition-colors duration-150 hover:bg-hover"
        >
          <StatusIcon status={task.status} size={15} />
        </button>
        <span data-done={done} className={cn('strike max-w-full shrink-0 truncate text-[12.5px] leading-5', done ? 'text-ink-3' : 'text-ink-2')}>{task.title}</span>
        {task.note && !done && <span className="hidden min-w-0 flex-1 basis-0 truncate text-[12px] text-ink-3 md:inline">{plainText(task.note)}</span>}
        <PriorityLabel priority={task.priority} done={done} className="ml-auto shrink-0" />
      </div>
    </SubtaskPopover>
  );
}
