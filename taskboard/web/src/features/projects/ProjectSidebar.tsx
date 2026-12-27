import { CloudUpload, Pencil, Plus, RefreshCw, Trash2 } from 'lucide-react';
import { useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import type { ProjectWithCounts } from '../../api/types';
import { Button } from '../../components/ui/Button';
import { Dialog } from '../../components/ui/Dialog';
import { Input } from '../../components/ui/Input';
import { Select } from '../../components/ui/Select';
import { Tooltip } from '../../components/ui/Tooltip';
import { Avatar } from '../../components/ui/Avatar';
import { BrandMark } from '../../components/ui/BrandMark';
import { cn } from '../../lib/cn';
import { useBoardContext } from '../board/useBoard';
import { YunxiaoSyncDialog } from './YunxiaoSyncDialog';

const total = (p: ProjectWithCounts) => p.counts.todo + p.counts.doing + p.counts.done;

/** 项目行下方那条完成/进行中的细进度条。 */
function Bar({ project }: { project: ProjectWithCounts }) {
  const n = total(project);
  return (
    <div className="ml-[30px] flex h-[3px] gap-px overflow-hidden rounded-full bg-line">
      {n > 0 && <>
        <span className="bg-done transition-[width] duration-300" style={{ width: `${(project.counts.done / n) * 100}%` }} />
        <span className="bg-doing transition-[width] duration-300" style={{ width: `${(project.counts.doing / n) * 100}%` }} />
      </>}
    </div>
  );
}

/** 改名中的项目行：整行换成输入框（行本身是 button，不能往里塞 input）。Enter / 失焦保存，Esc 放弃。 */
function RenameRow({ project, onDone }: { project: ProjectWithCounts; onDone: () => void }) {
  const { renameProject } = useBoardContext();
  const [value, setValue] = useState(project.name);
  const settled = useRef(false);

  // 失焦和 Esc 都可能在卸载前后各触发一次，用这个闸门保证只结算一次
  const finish = (save: boolean) => {
    if (settled.current) return;
    settled.current = true;
    const next = value.trim();
    if (save && next && next !== project.name) void renameProject(project.id, next);
    onDone();
  };

  return (
    <div className="flex flex-col gap-2 rounded-control bg-accent-soft px-2.5 py-2">
      <div className="flex items-center gap-2.5">
        <Avatar name={value.trim() || project.name} size="sm" />
        <input
          autoFocus value={value} onChange={e => setValue(e.target.value)} onBlur={() => finish(true)}
          onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => {
            if (e.key === 'Enter') e.currentTarget.blur();
            if (e.key === 'Escape') finish(false);
          }}
          aria-label={`重命名项目 ${project.name}`}
          /* h-5 与头像同高：进出编辑态行高不变，下面的项目不会跳动 */
          className="h-5 min-w-0 flex-1 rounded-[6px] border border-accent/50 bg-field px-1.5 text-[13px] font-semibold text-ink outline-none"
        />
      </div>
      <Bar project={project} />
    </div>
  );
}

export function ProjectSidebar({ className }: { className?: string }) {
  const { projects, selected, select, online, createProject, removeProject, yunxiao, syncing, setBackupOpen } = useBoardContext();
  const [name, setName] = useState('');
  const [renaming, setRenaming] = useState<string | null>(null);
  const [toDelete, setToDelete] = useState<ProjectWithCounts | null>(null);
  const [syncOpen, setSyncOpen] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const n = name.trim();
    if (!n) return;
    setName('');
    await createProject(n);
  };

  return (
    <aside className={cn('flex h-full flex-col border-r border-line bg-panel', className)}>
      <div className="flex h-14 items-center gap-2.5 border-b border-line px-4">
        <BrandMark />
        <span className="text-[15px] font-bold tracking-tight">TaskBoard</span>
        <Tooltip label={online ? '实时连接中' : '未连接，正在重试'}>
          <span aria-label={online ? '在线' : '离线'} className={cn('ml-auto size-1.5 rounded-full transition-colors', online ? 'bg-done' : 'bg-ink-3')} />
        </Tooltip>
      </div>

      <div className="px-4 pt-4 pb-1.5 text-[12px] font-semibold text-ink-3">项目</div>
      <nav className="min-h-0 flex-1 overflow-y-auto px-2">
        {projects === null && <div className="space-y-1 p-1">{[0, 1, 2].map(i => <div key={i} className="h-10 animate-pulse rounded-control bg-hover" />)}</div>}
        {projects?.length === 0 && <p className="px-2 py-3 text-[12.5px] leading-relaxed text-ink-3">还没有项目。在下面新建，或让支持 MCP 的编码 AI 直接建任务，项目会自动出现。</p>}
        {projects?.map(p => {
          const active = selected?.id === p.id;
          if (renaming === p.id) return <RenameRow key={p.id} project={p} onDone={() => setRenaming(null)} />;
          return (
            <div key={p.id} className="group relative">
              <button
                onClick={() => select(p.id)}
                aria-current={active ? 'page' : undefined}
                className={cn('relative flex w-full flex-col gap-2 rounded-control px-2.5 py-2 text-left transition-colors duration-150', active ? 'bg-accent-soft' : 'hover:bg-hover')}
              >
                <div className="flex items-center gap-2.5">
                  <Avatar name={p.name} size="sm" />
                  <span className={cn('min-w-0 flex-1 truncate text-[13px]', active ? 'font-semibold text-accent' : 'font-medium text-ink-2')}>{p.name}</span>
                  {/* 计数和操作按钮共用最右这一格，宽度固定：悬停时计数淡出、图标顶上，不会互相遮挡 */}
                  <span className="min-w-10 shrink-0 text-right font-mono text-[11px] tabular-nums text-ink-3 transition-opacity duration-150 group-hover:opacity-0 group-focus-within:opacity-0">{p.counts.done}/{total(p)}</span>
                </div>
                <Bar project={p} />
              </button>
              <div className="absolute right-2 top-2 flex items-center gap-0.5 opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100">
                <Tooltip label={p.external ? '名字同步自云效，要改请到云效' : '重命名'}>
                  <button
                    aria-label={`重命名项目 ${p.name}`}
                    aria-disabled={p.external || undefined}
                    onClick={() => { if (!p.external) setRenaming(p.id); }}
                    className={cn('rounded-[6px] p-1 transition-colors duration-150', p.external ? 'cursor-not-allowed text-ink-3/40' : 'text-ink-3 hover:bg-hover hover:text-ink')}
                  >
                    <Pencil size={12} />
                  </button>
                </Tooltip>
                <button
                  aria-label={`删除项目 ${p.name}`}
                  onClick={() => setToDelete(p)}
                  className="rounded-[6px] p-1 text-ink-3 transition-colors duration-150 hover:bg-danger/10 hover:text-danger"
                >
                  <Trash2 size={12} />
                </button>
              </div>
            </div>
          );
        })}
      </nav>

      <Button variant="ghost" size="sm" onClick={() => setBackupOpen(true)} className="mx-2.5 mb-1 h-9 justify-start px-2.5 font-medium">
        <CloudUpload size={14} />云盘备份
      </Button>
      {yunxiao.configured && (
        <button
          onClick={() => setSyncOpen(true)} disabled={syncing}
          title="选择云效项目，拉取未完成工作项"
          className="mx-2.5 mb-1 flex h-9 items-center gap-2 rounded-control px-2.5 text-[13px] font-medium text-ink-2 transition-colors duration-150 hover:bg-hover hover:text-ink disabled:opacity-60"
        >
          <RefreshCw size={13} className={cn(syncing && 'animate-spin')} />
          {syncing ? '同步中…' : '同步云效'}
        </button>
      )}
      <form onSubmit={submit} className="border-t border-line p-2.5">
        <div className="flex gap-1.5">
          <Input value={name} onChange={e => setName(e.target.value)} placeholder="新建项目" aria-label="新建项目" className="h-8 text-[13px]" />
          <Button type="submit" variant={name.trim() ? 'primary' : 'outline'} size="icon" aria-label="创建项目" disabled={!name.trim()}><Plus size={15} /></Button>
        </div>
      </form>

      <YunxiaoSyncDialog open={syncOpen} onOpenChange={setSyncOpen} />
      <Dialog open={toDelete !== null} onOpenChange={o => !o && setToDelete(null)} size="sm" title={`删除「${toDelete?.name}」？`} description="项目里的所有任务和子任务会一起删除，无法恢复。">
        <div className="flex justify-end gap-2 pt-1">
          <Button onClick={() => setToDelete(null)}>取消</Button>
          <Button variant="danger" icon={<Trash2 size={14} />} onClick={async () => { if (toDelete) await removeProject(toDelete.id); setToDelete(null); }}>删除项目</Button>
        </div>
      </Dialog>
    </aside>
  );
}

/** 窄屏用的项目切换（替代侧栏）。 */
export function ProjectSwitcher({ className }: { className?: string }) {
  const { projects, selected, select } = useBoardContext();
  if (!projects?.length) return null;
  return (
    <Select
      aria-label="切换项目" size="sm" value={selected?.id ?? ''} onValueChange={select} className={className}
      options={projects.map(p => ({ value: p.id, label: <span className="flex min-w-0 items-center gap-2"><Avatar name={p.name} size="sm" /><span className="truncate">{p.name}</span></span> }))}
    />
  );
}
