import { Bot, Check, Copy, Maximize2, Minimize2, User, X } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';
import type { Status, TaskTree } from '../../api/types';
import { Dialog } from '../../components/ui/Dialog';
import { Label } from '../../components/ui/Label';
import { cn } from '../../lib/cn';
import { timeAgo } from '../../lib/time';
import { useMediaQuery } from '../../lib/useMediaQuery';
import { DeleteTask } from './DeleteTask';
import { STATUS_COLOR, STATUS_LABEL, STATUS_SOFT, STATUSES } from './glyph';
import { StatusIcon } from './StatusIcon';
import { ProgressRail } from './ProgressRail';
import { TaskFields } from './TaskFields';
import { useBoardContext } from './useBoard';

/** 右侧常驻检视面板，只认根任务：有选中 → 编辑器；否则 → 项目总览。窄屏退化为抽屉。
 *  打开的是子任务时这里显示它的父任务，子任务自己在卡片旁的弹层里改。
 *  编辑器可以「弹窗编辑」放大到居中弹窗，只管这一次：任务一关就收回，下一张卡片照常在侧栏打开。 */
export function Inspector() {
  const { open, openTaskId, setOpenTaskId } = useBoardContext();
  const wide = useMediaQuery('(min-width: 1280px)');
  const [popped, setPopped] = useState(false);
  useEffect(() => { setPopped(false); }, [openTaskId]);
  const root = open && (open.parent ?? open.task);
  const close = () => setOpenTaskId(null);
  const panel = (body: ReactNode) => <aside className="flex h-full min-h-0 flex-col border-l border-line bg-panel">{body}</aside>;
  if (root && popped) {
    // 编辑器只挂一份：两份 TaskFields 各拿一份草稿，会把对方的保存当成「AI 改过」
    return (
      <>
        {wide && panel(<Overview />)}
        <Dialog open onOpenChange={o => !o && close()} size="lg" title={root.title} hideTitle className="h-[min(86vh,880px)] p-0">
          <TaskEditor task={root} onClose={close} inDialog popped onPop={setPopped} />
        </Dialog>
      </>
    );
  }
  if (wide) return panel(root ? <TaskEditor task={root} onClose={close} onPop={setPopped} /> : <Overview />);
  // 窄屏的面板是盖住看板的抽屉：子任务归它自己的弹层，抽屉只为根任务开
  if (!root || open?.parent) return null;
  return (
    <Dialog open onOpenChange={o => !o && close()} side="right" title={root.title} hideTitle className="p-0">
      <TaskEditor task={root} onClose={close} inDialog onPop={setPopped} />
    </Dialog>
  );
}

function Overview() {
  const { selected, tree } = useBoardContext();
  if (!selected || !tree) return <div className="p-5 text-[13px] text-ink-3">选择一张卡片查看详情。</div>;
  const total = tree.length;
  const by = (s: Status) => tree.filter(t => t.status === s).length;
  const ext = tree.filter(t => t.external_id?.startsWith('yunxiao:')).length;
  const ai = tree.filter(t => t.source === 'ai' && !t.external_id).length;
  const high = tree.filter(t => t.priority === 'high' && t.status !== 'done').length;
  const recent = tree.filter(t => t.status === 'done' && t.completed_at).sort((a, b) => (b.completed_at! > a.completed_at! ? 1 : -1)).slice(0, 5);
  const subs = tree.reduce((n, t) => n + t.children.length, 0);
  const subsDone = tree.reduce((n, t) => n + t.children.filter(c => c.status === 'done').length, 0);
  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-5">
      <div className="rounded-panel bg-bg p-4">
        <Label>项目总览</Label>
        <div className="mt-2 flex items-baseline gap-2">
          <span className="text-[34px] font-bold leading-none tracking-tight tabular-nums">{total ? Math.round((by('done') / total) * 100) : 0}<span className="text-[15px] font-semibold text-ink-3">%</span></span>
          <span className="text-[12.5px] text-ink-3">{by('done')} / {total} 完成</span>
        </div>
        <ProgressRail tasks={tree} className="mt-3 h-2" />
      </div>
      <dl className="grid grid-cols-3 gap-2.5">
        {STATUSES.map(s => (
          <div key={s} className={cn('rounded-card p-3', STATUS_SOFT[s])}>
            <dt className={cn('flex items-center gap-1.5 text-[12px] font-semibold', STATUS_COLOR[s])}><StatusIcon status={s} size={14} />{STATUS_LABEL[s]}</dt>
            <dd className={cn('mt-2 text-[24px] font-bold leading-none tabular-nums', STATUS_COLOR[s])}>{by(s)}</dd>
          </div>
        ))}
      </dl>
      <div className="grid grid-cols-2 gap-2.5 text-[12.5px]">
        <Stat label="AI 创建" value={`${ai} / ${total}`} icon={<Bot size={12} />} />
        {ext > 0 && <Stat label="云效导入" value={`${ext} / ${total}`} />}
        <Stat label="高优先级待处理" value={String(high)} warn={high > 0} />
        <Stat label="子任务" value={subs ? `${subsDone} / ${subs}` : '—'} />
        <Stat label="项目创建" value={timeAgo(selected.created_at)} />
      </div>
      {recent.length > 0 && (
        <div className="pt-1">
          <Label>最近完成</Label>
          <ul className="mt-2 space-y-2">
            {recent.map(t => (
              <li key={t.id} className="flex items-center gap-2 text-[12.5px]">
                <StatusIcon status="done" size={14} />
                <span className="min-w-0 flex-1 truncate text-ink-2">{t.title}</span>
                <span className="shrink-0 text-[11px] tabular-nums text-ink-3">{timeAgo(t.completed_at!)}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      <p className="mt-auto text-[12px] leading-relaxed text-ink-3">点一张卡片在这里编辑。AI 通过 <code className="font-mono text-ink-2">create_tasks</code> / <code className="font-mono text-ink-2">complete_task</code> 写入的变化会实时出现。</p>
    </div>
  );
}

function Stat({ label, value, icon, warn }: { label: string; value: string; icon?: ReactNode; warn?: boolean }) {
  return (
    <div className="surface rounded-card px-3 py-2.5">
      <div className="flex items-center gap-1 text-[11.5px] text-ink-3">{icon}{label}</div>
      <div className={cn('mt-1 text-[16px] font-bold tabular-nums', warn ? 'text-p-high' : 'text-ink')}>{value}</div>
    </div>
  );
}

const headButton = 'grid size-8 shrink-0 place-items-center rounded-full text-ink-3 transition-colors duration-150 hover:bg-hover hover:text-ink';

function TaskEditor({ task, onClose, inDialog, popped, onPop }: { task: TaskTree; onClose: () => void; inDialog?: boolean; popped?: boolean; onPop: (popped: boolean) => void }) {
  const [copied, setCopied] = useState(false);
  const copyId = async () => { await navigator.clipboard.writeText(task.id); setCopied(true); setTimeout(() => setCopied(false), 1200); };
  const fmt = (iso: string | null) => (iso ? new Date(iso).toLocaleString('zh-CN', { hour12: false }) : '—');
  const popLabel = popped ? '收回侧栏' : '弹窗编辑';

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className={cn('flex h-14 shrink-0 items-center gap-2 border-b border-line px-5', inDialog && 'pr-14')}>
        <Label className="min-w-0 flex-1">任务 <span className="truncate font-mono normal-case tracking-normal text-ink-3/80">{task.id}</span></Label>
        <button onClick={() => onPop(!popped)} aria-label={popLabel} title={popLabel} className={headButton}>{popped ? <Minimize2 size={15} /> : <Maximize2 size={15} />}</button>
        {!inDialog && <button onClick={onClose} aria-label="关闭" className={headButton}><X size={15} /></button>}
      </div>
      <div className="min-h-0 flex-1 space-y-6 overflow-y-auto p-5">
        <TaskFields task={task} />

        <section className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 rounded-card bg-bg/70 p-3.5 text-[12px] text-ink-3">
          <span>来源</span><span className="inline-flex items-center gap-1.5 text-ink-2">{task.source === 'ai' ? <><Bot size={12} />AI 创建</> : <><User size={12} />手动创建</>}</span>
          <span>创建</span><span className="tabular-nums text-ink-2">{fmt(task.created_at)}</span>
          <span>更新</span><span className="tabular-nums text-ink-2">{timeAgo(task.updated_at)}</span>
          <span>完成</span><span className="tabular-nums text-ink-2">{fmt(task.completed_at)}</span>
          <span>ID</span>
          <button onClick={() => void copyId()} className="inline-flex w-fit items-center gap-1.5 font-mono text-ink-2 transition-colors duration-150 hover:text-ink">{task.id}{copied ? <Check size={12} className="text-done" /> : <Copy size={12} />}</button>
        </section>
      </div>
      <div className="flex shrink-0 justify-end border-t border-line px-5 py-3">
        <DeleteTask key={task.id} task={task} onDone={onClose} />
      </div>
    </div>
  );
}
