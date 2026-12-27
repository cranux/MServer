import { useSortable } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { forwardRef, useEffect, useRef, type HTMLAttributes } from 'react';
import type { Task, TaskTree } from '../../api/types';
import { cn } from '../../lib/cn';
import { plainText } from '../../lib/plainText';
import { NEXT_STATUS, STATUS_LABEL } from './glyph';
import { PriorityLabel } from './PriorityMark';
import { StatusIcon } from './StatusIcon';
import { SubtaskPopover } from './SubtaskPopover';
import { useBoardContext } from './useBoard';

interface Props extends HTMLAttributes<HTMLElement> { task: Task; selected?: boolean; dragging?: boolean; overlay?: boolean }

/** 泳道格子里的一张子任务卡：点字形循环状态，点卡片开详情。 */
export const SubtaskCard = forwardRef<HTMLElement, Props>(function SubtaskCard({ task, selected, dragging, overlay, className, ...rest }, ref) {
  const { updateTask } = useBoardContext();
  const done = task.status === 'done';
  const next = NEXT_STATUS[task.status];
  return (
    <article
      ref={ref} {...rest} aria-selected={selected}
      className={cn('surface rounded-card px-2.5 py-2 transition-[opacity,border-color,box-shadow] duration-150',
        selected && 'surface-selected', !overlay && 'surface-hover', overlay && 'cursor-grabbing !shadow-2', dragging && 'opacity-30', className)}
    >
      <div className="flex items-start gap-2">
        <button
          onClick={e => { e.stopPropagation(); void updateTask(task.id, { status: next }); }}
          title={`标为${STATUS_LABEL[next]}`} aria-label={`${task.title}：标为${STATUS_LABEL[next]}`}
          className="-m-0.5 grid size-6 shrink-0 place-items-center rounded-full transition-colors duration-150 hover:bg-hover"
        >
          <StatusIcon status={task.status} size={15} />
        </button>
        <div className="min-w-0 flex-1">
          <h4 className={cn('line-clamp-2 pt-[3px] text-[13px] font-medium leading-[18px]', done ? 'text-ink-3 line-through decoration-ink-3/50' : 'text-ink')}>{task.title}</h4>
          {task.note && !done && <p className="mt-0.5 line-clamp-1 text-[11.5px] leading-4 text-ink-3">{plainText(task.note)}</p>}
          <footer className="mt-1.5 flex items-center"><PriorityLabel priority={task.priority} done={done} /></footer>
        </div>
      </div>
    </article>
  );
});

/** 卡片 + 拖拽 + 详情弹层的接线。 */
export function SortableSubtask({ task, parent }: { task: Task; parent: TaskTree }) {
  const { openTaskId, setOpenTaskId } = useBoardContext();
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({ id: task.id });
  const open = openTaskId === task.id;
  const node = useRef<HTMLElement | null>(null);
  // 带 ?task=<子任务 id> 进来时，把这张卡滚进视野（只在挂载时）
  useEffect(() => { if (open) node.current?.scrollIntoView({ block: 'center' }); }, []);
  return (
    <SubtaskPopover task={task} parent={parent} open={open} onClose={() => setOpenTaskId(parent.id)}>
      <SubtaskCard
        ref={el => { node.current = el; setNodeRef(el); }}
        task={task} selected={open} dragging={isDragging} onClick={() => setOpenTaskId(task.id)}
        style={{ transform: CSS.Translate.toString(transform), transition }}
        className="cursor-grab active:cursor-grabbing"
        {...attributes} {...listeners}
      />
    </SubtaskPopover>
  );
}
