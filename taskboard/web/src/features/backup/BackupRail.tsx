import { CalendarClock, CircleAlert, CircleCheck, CircleDashed, CloudUpload, History, LoaderCircle, Lock, Settings2 } from 'lucide-react';
import type { ReactNode } from 'react';
import type { BackupStatus, Project } from '../../api/types';
import { Segmented } from '../../components/ui/Segmented';
import { cn } from '../../lib/cn';
import { formatBackupTime } from './restore';

export type BackupTab = 'backup' | 'restore';
interface StatusProps { status: BackupStatus | null; running: boolean; projects: readonly Pick<Project, 'id' | 'name'>[] | null }
interface RailProps extends StatusProps { tab: BackupTab; onTab: (tab: BackupTab) => void; ready: boolean }

const TABS: { value: BackupTab; label: string; icon: ReactNode }[] = [
  { value: 'backup', label: '备份设置', icon: <Settings2 size={15} /> },
  { value: 'restore', label: '从备份恢复', icon: <History size={15} /> },
];

/** 上次备份涉及的项目：两个以内列名字，否则只给数量。 */
function lastProjects(status: BackupStatus, projects: StatusProps['projects']): string {
  const ids = status.lastRun?.projectIds ?? [];
  const names = ids.map(id => projects?.find(project => project.id === id)?.name);
  return names.length && names.length <= 2 && names.every(Boolean) ? names.join('、') : `${ids.length} 个项目`;
}

function StatusLine({ icon, title, detail, tone }: { icon: ReactNode; title: string; detail?: ReactNode; tone?: 'danger' }) {
  return (
    <div className="flex gap-2">
      <span className="mt-[1px] shrink-0">{icon}</span>
      <div className="min-w-0 flex-1">
        <p className={cn('text-[12.5px] font-medium', tone === 'danger' ? 'text-danger' : 'text-ink')}>{title}</p>
        {detail && <div className="mt-0.5 space-y-0.5 text-[11.5px] leading-relaxed text-ink-3">{detail}</div>}
      </div>
    </div>
  );
}

/** 上次 / 下次备份。左栏常驻，备份设置和恢复两页都看得到。 */
function StatusCard({ status, running, projects }: StatusProps) {
  const last = status?.lastRun;
  const zone = status?.timeZone ?? '';
  return (
    <div className="surface space-y-3 rounded-card p-3" role="status" aria-live="polite">
      {running ? (
        <StatusLine icon={<LoaderCircle size={14} className="animate-spin text-accent" />} title="正在备份" detail="打包、加密并上传…" />
      ) : last && status ? (
        <StatusLine
          icon={last.status === 'success' ? <CircleCheck size={14} className="text-done" /> : <CircleAlert size={14} className="text-danger" />}
          title={last.status === 'success' ? '上次备份成功' : '上次备份失败'} tone={last.status === 'error' ? 'danger' : undefined}
          detail={<>
            <p className="tabular-nums">{formatBackupTime(last.finishedAt, zone)} · {lastProjects(status, projects)}</p>
            {last.status === 'error' && <p className="line-clamp-4 break-words text-danger/90" title={last.message}>{last.message ?? '请检查云盘授权后重试。'}</p>}
            {last.filename && <p className="truncate font-mono text-[10.5px]" title={last.filename}>{last.filename}</p>}
          </>}
        />
      ) : (
        <StatusLine icon={<CircleDashed size={14} className="text-ink-3" />} title="尚未备份" />
      )}
      <div className="h-px bg-line" />
      <StatusLine
        icon={<CalendarClock size={14} className={status?.nextRun ? 'text-accent' : 'text-ink-3'} />}
        title={status?.nextRun ? '下次自动备份' : '自动备份未开启'}
        detail={status?.nextRun ? <p className="tabular-nums">{formatBackupTime(status.nextRun, zone)}</p> : undefined}
      />
    </div>
  );
}

/** 宽屏左栏：标题、两页导航、状态卡、加密说明。 */
export function BackupRail({ tab, onTab, ready, className, ...status }: RailProps & { className?: string }) {
  return (
    <aside className={cn('w-[216px] shrink-0 flex-col border-r border-line bg-bg/60 p-3.5', className)}>
      <div className="flex items-center gap-2.5 px-1.5 pb-5 pt-1.5" aria-hidden>
        <span className="grid size-8 place-items-center rounded-[10px] bg-accent-soft text-accent"><CloudUpload size={16} /></span>
        <div className="min-w-0">
          <p className="text-[14px] font-bold tracking-tight">云盘备份</p>
          <p className="text-[11.5px] text-ink-3">加密上传 · 随时恢复</p>
        </div>
      </div>
      <nav aria-label="备份或恢复" className="space-y-0.5">
        {TABS.map(item => {
          const active = tab === item.value;
          return (
            <button key={item.value} type="button" disabled={!ready} aria-current={active ? 'page' : undefined} onClick={() => onTab(item.value)}
              className={cn('flex h-9 w-full items-center gap-2.5 rounded-control px-2.5 text-left text-[13px] transition-colors duration-150 disabled:opacity-50',
                active ? 'bg-accent-soft font-semibold text-accent' : 'font-medium text-ink-2 enabled:hover:bg-hover enabled:hover:text-ink')}>
              <span className={active ? 'text-accent' : 'text-ink-3'}>{item.icon}</span>{item.label}
            </button>
          );
        })}
      </nav>
      <div className="mt-auto space-y-3 pt-5">
        <StatusCard {...status} />
        <p className="flex gap-1.5 px-1 text-[11px] leading-relaxed text-ink-3">
          <Lock size={11} className="mt-[3px] shrink-0" />
          <span>上传前已加密。密码是 <code className="font-mono text-ink-2">data/config.json</code> 的 <code className="font-mono text-ink-2">backupPassword</code>，启动时终端也会显示；恢复要用，请另外保存。</span>
        </p>
      </div>
    </aside>
  );
}

/** 窄屏顶栏：标题 + 分段切换 + 一行状态，代替左栏。 */
export function BackupTopBar({ tab, onTab, ready, status, running, className }: RailProps & { className?: string }) {
  const last = status?.lastRun;
  const zone = status?.timeZone ?? '';
  return (
    <div className={cn('shrink-0 space-y-3 border-b border-line px-5 pb-3.5 pr-14 pt-4', className)}>
      <p className="text-[16px] font-bold tracking-tight" aria-hidden>云盘备份</p>
      {ready && <Segmented label="备份或恢复" value={tab} onChange={onTab} options={TABS.map(item => ({ value: item.value, label: item.label }))} />}
      <p className="text-[11.5px] text-ink-3" role="status">
        {running ? '正在备份…' : last ? `${last.status === 'success' ? '上次成功' : '上次失败'} ${formatBackupTime(last.finishedAt, zone)}` : '尚未备份'}
        {' · '}{status?.nextRun ? `下次 ${formatBackupTime(status.nextRun, zone)}` : '自动备份未开启'}
      </p>
    </div>
  );
}
