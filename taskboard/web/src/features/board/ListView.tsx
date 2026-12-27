import { useDroppable } from '@dnd-kit/core';
import { SortableContext, useSortable, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { ChevronDown } from 'lucide-react';
import { useState } from 'react';
import type { Status, TaskTree } from '../../api/types';
import { cn } from '../../lib/cn';
import { colId } from './dnd';
import { STATUS_LABEL, STATUSES } from './glyph';
import { StatusIcon } from './StatusIcon';
import { TaskRow } from './TaskRow';

export interface ViewProps { items: TaskTree[] | null; freshIds: Set<string>; openTaskId: string | null; onOpen: (t: TaskTree) => void }

/** 列表视图：按状态分组，组可折叠，组内可拖拽排序、跨组改状态。 */
export function ListView({ items, freshIds, openTaskId, onOpen }: ViewProps) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-2 py-2 md:px-4">
      <div className="mx-auto max-w-5xl">
        {STATUSES.map(status => <Group key={status} status={status} rows={items?.filter(t => t.status === status) ?? null} freshIds={freshIds} openTaskId={openTaskId} onOpen={onOpen} />)}
      </div>
    </div>
  );
}

function Group({ status, rows, freshIds, openTaskId, onOpen }: { status: Status; rows: TaskTree[] | null } & Omit<ViewProps, 'items'>) {
  const [collapsed, setCollapsed] = useState(false);
  const { setNodeRef, isOver } = useDroppable({ id: colId(status) });
  return (
    <section aria-label={STATUS_LABEL[status]} className="mb-2">
      <button onClick={() => setCollapsed(v => !v)} aria-expanded={!collapsed} className="flex h-10 w-full items-center gap-2 rounded-control px-2 text-left transition-colors duration-150 hover:bg-hover">
        <ChevronDown size={13} className={cn('text-ink-3 transition-transform duration-150', collapsed && '-rotate-90')} />
        <StatusIcon status={status} />
        <h2 className="text-[13.5px] font-semibold text-ink">{STATUS_LABEL[status]}</h2>
        <span className="rounded-full bg-card px-2 text-[11px] font-semibold leading-5 tabular-nums text-ink-3 shadow-1">{rows?.length ?? ''}</span>
      </button>
      <div ref={setNodeRef} className={cn('stagger rounded-card transition-colors duration-150', isOver && 'bg-accent-soft', collapsed && 'hidden')}>
        <SortableContext items={rows?.map(t => t.id) ?? []} strategy={verticalListSortingStrategy}>
          {rows === null && [0, 1].map(i => <div key={i} className="mx-2 my-1 h-9 animate-pulse rounded-control bg-hover" />)}
          {rows?.map(t => <SortableRow key={t.id} task={t} fresh={freshIds.has(t.id)} selected={t.id === openTaskId} onOpen={onOpen} />)}
          {rows?.length === 0 && <div className={cn('mx-2 my-1 h-9 rounded-control border border-dashed text-center text-[12px] leading-8 text-ink-3/70', isOver ? 'border-accent/50' : 'border-line')}>{isOver ? '放到这里' : '—'}</div>}
        </SortableContext>
      </div>
    </section>
  );
}

function SortableRow({ task, fresh, selected, onOpen }: { task: TaskTree; fresh: boolean; selected: boolean; onOpen: (t: TaskTree) => void }) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({ id: task.id });
  return (
    <TaskRow ref={setNodeRef} task={task} fresh={fresh} selected={selected} onOpen={onOpen} dragging={isDragging}
      style={{ transform: CSS.Translate.toString(transform), transition }} className="cursor-grab active:cursor-grabbing" {...attributes} {...listeners} />
  );
}
