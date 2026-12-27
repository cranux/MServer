import { useDroppable } from '@dnd-kit/core';
import { SortableContext, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { ChevronDown } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import type { Status, TaskTree } from '../../api/types';
import { Button } from '../../components/ui/Button';
import { cn } from '../../lib/cn';
import { AddSubtask } from './AddSubtask';
import { cellId, colId } from './dnd';
import { STATUS_LABEL, STATUS_TINT, STATUSES } from './glyph';
import { PriorityLabel } from './PriorityMark';
import { ProgressRail } from './ProgressRail';
import { SortableCard } from './SortableCard';
import { StatusIcon } from './StatusIcon';
import { SortableSubtask } from './SubtaskCard';
import { progress } from './tree';
import { useBoardContext } from './useBoard';

interface LaneProps { task: TaskTree; selected: boolean; onOpen: (t: TaskTree) => void }

/** 一条泳道：父任务当抬头，底下三格按状态摆它的子任务。子任务只在这里横着走。 */
export function Lane({ task, selected, onOpen }: LaneProps) {
  const { updateTask } = useBoardContext();
  // 做完的泳道默认收起：它还在，但不再占视线
  const [collapsed, setCollapsed] = useState(task.status === 'done');
  const kids = task.children;
  const n = progress(kids);
  const done = task.status === 'done';

  return (
    <section aria-label={task.title}>
      <div
        onClick={() => onOpen(task)} aria-selected={selected}
        className={cn('group surface surface-hover flex h-11 items-center gap-2.5 rounded-card px-3.5', selected && 'surface-selected')}
      >
        <span className="grid shrink-0 place-items-center" title={`${STATUS_LABEL[task.status]} · 由 ${kids.length} 个子任务推导`}><StatusIcon status={task.status} /></span>
        <h3 className={cn('min-w-0 truncate text-[14px] font-semibold', done ? 'text-ink-3' : 'text-ink')}>{task.title}</h3>
        <PriorityLabel priority={task.priority} done={done} className="shrink-0" />
        <ProgressRail tasks={kids} className="h-1.5 w-16 shrink-0" />
        <span className="shrink-0 text-[11.5px] font-medium tabular-nums text-ink-3">{n.done}/{kids.length}</span>
        <div className="ml-auto flex shrink-0 items-center gap-1">
          {n.done < kids.length && (
            <Button
              size="sm" variant="ghost" title="连同所有子任务一起标为完成"
              className="h-7 rounded-full px-2.5 text-[11.5px] opacity-0 transition-opacity duration-150 focus-visible:opacity-100 group-hover:opacity-100"
              onClick={e => { e.stopPropagation(); void updateTask(task.id, { status: 'done' }); }}
            >
              全部完成
            </Button>
          )}
          <button
            onClick={e => { e.stopPropagation(); setCollapsed(v => !v); }} aria-expanded={!collapsed} aria-label={collapsed ? '展开子任务' : '收起子任务'}
            className="grid size-7 place-items-center rounded-full text-ink-3 transition-colors duration-150 hover:bg-hover hover:text-ink"
          >
            <ChevronDown size={14} className={cn('transition-transform duration-150', collapsed && '-rotate-90')} />
          </button>
        </div>
      </div>
      {!collapsed && (
        <div className="mt-2 grid grid-cols-3 gap-3">
          {STATUSES.map(s => {
            const col = kids.filter(c => c.status === s);
            return (
              <Cell key={s} status={s} id={cellId(task.id, s)} items={col.map(c => c.id)}>
                {col.map(c => <SortableSubtask key={c.id} task={c} parent={task} />)}
                {s === 'todo' && (
                  <AddSubtask parentId={task.id} label="添加子任务"
                    className="justify-center rounded-control border border-dashed border-line-strong py-1.5 text-ink-3 hover:border-accent/40 hover:bg-card/70 hover:text-accent" />
                )}
              </Cell>
            );
          })}
        </div>
      )}
    </section>
  );
}

interface LooseProps { tasks: TaskTree[]; freshIds: Set<string>; openTaskId: string | null; onOpen: (t: TaskTree) => void; bare: boolean }

/** 最后一条泳道：还没拆子任务的任务，仍按今天的三列卡片摆。bare = 板上没有别的泳道，抬头就省了。 */
export function LooseLane({ tasks, freshIds, openTaskId, onOpen, bare }: LooseProps) {
  const [collapsed, setCollapsed] = useState(false);
  return (
    // 板上没有别的泳道时它就是整块看板：撑满高度，空列也接得住拖进来的卡片
    <section aria-label="未拆分的任务" className={cn(bare && 'flex min-h-0 flex-1 flex-col')}>
      {!bare && (
        <div className="surface flex h-11 items-center gap-2.5 rounded-card px-3.5">
          <h3 className="min-w-0 truncate text-[14px] font-semibold text-ink-2">未拆分的任务</h3>
          <span className="shrink-0 text-[11.5px] font-medium tabular-nums text-ink-3">{tasks.length}</span>
          <button
            onClick={() => setCollapsed(v => !v)} aria-expanded={!collapsed} aria-label={collapsed ? '展开未拆分的任务' : '收起未拆分的任务'}
            className="ml-auto grid size-7 shrink-0 place-items-center rounded-full text-ink-3 transition-colors duration-150 hover:bg-hover hover:text-ink"
          >
            <ChevronDown size={14} className={cn('transition-transform duration-150', collapsed && '-rotate-90')} />
          </button>
        </div>
      )}
      {!collapsed && (
        <div className={cn('grid grid-cols-3 gap-3', bare ? 'min-h-0 flex-1' : 'mt-2')}>
          {STATUSES.map(s => {
            const col = tasks.filter(t => t.status === s);
            return (
              <Cell key={s} status={s} id={colId(s)} items={col.map(t => t.id)} minH="min-h-[92px]">
                {col.map(t => <SortableCard key={t.id} task={t} fresh={freshIds.has(t.id)} selected={t.id === openTaskId} onOpen={onOpen} />)}
              </Cell>
            );
          })}
        </div>
      )}
    </section>
  );
}

/** 泳道里的一格：带列色、可投放、格内可排序。 */
function Cell({ status, id, items, children, minH = 'min-h-[44px]' }: { status: Status; id: string; items: string[]; children: ReactNode; minH?: string }) {
  const { setNodeRef, isOver } = useDroppable({ id });
  return (
    <div
      ref={setNodeRef} aria-label={STATUS_LABEL[status]}
      className={cn('flex flex-col gap-2 rounded-panel p-2 transition-[background-color,box-shadow] duration-150', minH, isOver ? 'bg-accent-soft ring-2 ring-accent/30' : STATUS_TINT[status])}
    >
      <SortableContext items={items} strategy={verticalListSortingStrategy}>{children}</SortableContext>
    </div>
  );
}
