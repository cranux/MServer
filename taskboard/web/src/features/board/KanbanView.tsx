import type { Status } from '../../api/types';
import { STATUS_LABEL, STATUSES } from './glyph';
import { Lane, LooseLane } from './Lane';
import type { ViewProps } from './ListView';
import { StatusIcon } from './StatusIcon';

/** 看板视图：一条泳道一个父任务，子任务在泳道内横着走；未拆分的任务独占最后一条泳道。
 *  列头只有一排，吸在顶上，和每条泳道共用同一个三列栅格，所以永远对得齐。 */
export function KanbanView({ items, freshIds, openTaskId, onOpen }: ViewProps) {
  const lanes = items?.filter(t => t.children.length > 0) ?? [];
  const loose = items?.filter(t => t.children.length === 0) ?? [];
  // 列头计数 = 这一列里摆着的卡片：各泳道的子任务 + 未拆分的任务
  const count = (s: Status) => lanes.reduce((n, l) => n + l.children.filter(c => c.status === s).length, 0) + loose.filter(t => t.status === s).length;

  return (
    <div className="min-h-0 flex-1 overflow-auto px-3 pb-3 md:px-4">
      <div className="flex min-h-full min-w-[720px] flex-col">
        <div className="sticky top-0 z-20 grid grid-cols-3 gap-3 bg-bg/90 pt-3.5 pb-2 backdrop-blur-md">
          {STATUSES.map(s => (
            <div key={s} className="flex h-8 items-center gap-2 px-1.5">
              <StatusIcon status={s} />
              <h2 className="text-[13.5px] font-semibold text-ink">{STATUS_LABEL[s]}</h2>
              {items && <span className="rounded-full bg-card px-2 text-[11px] font-semibold leading-5 tabular-nums text-ink-3 shadow-1">{count(s)}</span>}
            </div>
          ))}
        </div>
        {items === null ? (
          <div className="grid grid-cols-3 gap-3">
            {[0, 1, 2].map(i => <div key={i} className="h-28 animate-pulse rounded-panel bg-hover" style={{ animationDelay: `${i * 80}ms` }} />)}
          </div>
        ) : (
          <div className="stagger flex min-h-0 flex-1 flex-col gap-3">
            {lanes.map(l => <Lane key={l.id} task={l} selected={l.id === openTaskId} onOpen={onOpen} />)}
            {loose.length > 0 && <LooseLane tasks={loose} freshIds={freshIds} openTaskId={openTaskId} onOpen={onOpen} bare={lanes.length === 0} />}
          </div>
        )}
      </div>
    </div>
  );
}
