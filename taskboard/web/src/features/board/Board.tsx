import { DndContext, DragOverlay, KeyboardSensor, PointerSensor, closestCorners, useSensor, useSensors, type DragEndEvent } from '@dnd-kit/core';
import { sortableKeyboardCoordinates } from '@dnd-kit/sortable';
import { CloudUpload, LayoutGrid, List, Plus, RotateCw, Search } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Priority, Source } from '../../api/types';
import { Avatar } from '../../components/ui/Avatar';
import { Button } from '../../components/ui/Button';
import { Segmented } from '../../components/ui/Segmented';
import { cn } from '../../lib/cn';
import { shortcutKey } from '../../lib/shortcut';
import { ProjectSwitcher } from '../projects/ProjectSidebar';
import { resolveDrop } from './dnd';
import { EmptyProjects, EmptyTasks } from './Empty';
import { PRIORITY_BAR, PRIORITY_LABEL } from './glyph';
import { KanbanView } from './KanbanView';
import { ListView } from './ListView';
import { NewTaskDialog } from './NewTaskDialog';
import { SubtaskCard } from './SubtaskCard';
import { TaskCard } from './TaskCard';
import { TaskRow } from './TaskRow';
import { locate } from './tree';
import { useBoardContext } from './useBoard';

type SourceFilter = Source | 'all';
type PriorityFilter = Priority | 'all';
type View = 'board' | 'list';
const VIEW_KEY = 'taskboard.view';
const initialView = (): View => (localStorage.getItem(VIEW_KEY) as View | null) ?? (matchMedia('(max-width: 767px)').matches ? 'list' : 'board');

export function Board() {
  const { selected, tree, error, reload, projects, moveTask, open, openTaskId, setOpenTaskId, setBackupOpen } = useBoardContext();
  const [creating, setCreating] = useState(false);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [view, setView] = useState<View>(initialView);
  const [source, setSource] = useState<SourceFilter>('all');
  const [priority, setPriority] = useState<PriorityFilter>('all');
  const [q, setQ] = useState('');
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  useEffect(() => localStorage.setItem(VIEW_KEY, view), [view]);

  const seen = useRef(new Set<string>());
  const freshIds = new Set<string>();
  if (tree) {
    for (const t of tree) if (!seen.current.has(t.id)) { freshIds.add(t.id); seen.current.add(t.id); }
  }
  useEffect(() => { seen.current.clear(); }, [selected?.id]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const key = shortcutKey(e);
      if (key === 'n' && selected) { e.preventDefault(); setCreating(true); }
      if (key === 'v') setView(v => (v === 'board' ? 'list' : 'board'));
      // 开着子任务时先退回它的父任务，别一下把面板扔回总览
      if (key === 'Escape' && openTaskId) setOpenTaskId(open?.parent?.id ?? null);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [selected, open, openTaskId, setOpenTaskId]);

  const visible = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return tree?.filter(t =>
      (source === 'all' || t.source === source) &&
      (priority === 'all' || t.priority === priority) &&
      (!needle || t.title.toLowerCase().includes(needle) || t.note.toLowerCase().includes(needle) || t.children.some(c => c.title.toLowerCase().includes(needle))),
    ) ?? null;
  }, [tree, source, priority, q]);
  const filtering = source !== 'all' || priority !== 'all' || q.trim() !== '';

  const active = tree && activeId ? locate(tree, activeId) : null;
  const onDragEnd = ({ active, over }: DragEndEvent) => {
    setActiveId(null);
    if (!tree || !over) return;
    const input = resolveDrop(tree, String(active.id), String(over.id));
    if (input) void moveTask(String(active.id), input);
  };

  if (!selected) return (
    <main className="flex min-h-0 min-w-0 flex-col">
      <header className="hairline-b flex h-14 shrink-0 items-center justify-between bg-panel px-3 md:hidden">
        <span className="font-bold">TaskBoard</span>
        <Button size="sm" icon={<CloudUpload size={14} />} onClick={() => setBackupOpen(true)}>云盘备份</Button>
      </header>
      {projects?.length === 0 && <EmptyProjects />}
    </main>
  );

  const total = tree?.length ?? 0;
  // 打开的是子任务时，看板上亮的是它的父卡片；再点父卡片是「打开父任务」而不是关掉
  const viewProps = { items: visible, freshIds, openTaskId: open?.parent?.id ?? openTaskId, onOpen: (t: { id: string }) => setOpenTaskId(t.id === openTaskId ? null : t.id) };

  return (
    <main className="flex min-h-0 min-w-0 flex-col">
      <header className="hairline-b flex h-14 shrink-0 items-center gap-2 bg-panel px-3 sm:gap-3 sm:px-4 md:px-5">
        <ProjectSwitcher className="min-w-0 flex-1 md:hidden" />
        {/* 窄到 1280 时标题先让位：它是这里唯一可以缩的东西，控件缩了就没法用；但留一个下限，不许被压没 */}
        <div className="hidden w-[clamp(3rem,30%,18rem)] shrink items-center gap-2.5 md:flex"><Avatar name={selected.name} /><h1 className="truncate text-[17px] font-bold tracking-tight" title={selected.name}>{selected.name}</h1></div>
        <div className="ml-auto flex shrink-0 items-center gap-2">
          <Button size="icon" className="md:hidden" onClick={() => setBackupOpen(true)} aria-label="云盘备份" title="云盘备份"><CloudUpload size={15} /></Button>
          <label className="relative hidden md:block">
            <Search size={13} className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-3" />
            <input value={q} onChange={e => setQ(e.target.value)} placeholder="搜索" aria-label="搜索任务"
              className="field h-8 w-24 rounded-full border border-transparent bg-track pl-8 pr-3 text-[12.5px] text-ink outline-none placeholder:text-ink-3 transition-[border-color,width,box-shadow,background-color] duration-150 focus:w-40 focus:border-accent/50 focus:bg-field xl:w-28"
              style={q ? { width: '10rem' } : undefined} />
          </label>
          {/* 1280–1400 这段没有它的位置：让「来源」下去，换取控件不被压扁、标题还能读全 */}
          <div className="hidden min-[1400px]:block"><Segmented label="来源" value={source} onChange={setSource} options={[{ value: 'all', label: '全部' }, { value: 'ai', label: 'AI' }, { value: 'human', label: '人' }]} /></div>
          <div className="hidden lg:block"><Segmented label="优先级" value={priority} onChange={setPriority} options={[
            { value: 'all', label: '全部' },
            ...(['high', 'medium', 'low'] as Priority[]).map(p => ({ value: p, title: PRIORITY_LABEL[p], label: <span className={cn('size-2 rounded-full', PRIORITY_BAR[p])} aria-label={PRIORITY_LABEL[p]} /> })),
          ]} /></div>
          <Segmented label="视图" value={view} onChange={setView} options={[
            { value: 'board', title: '看板 (V)', label: <LayoutGrid size={14} aria-label="看板" /> },
            { value: 'list', title: '列表 (V)', label: <List size={14} aria-label="列表" /> },
          ]} />
          <Button variant="primary" size="sm" className="w-8 rounded-full px-0 sm:w-auto sm:px-3.5" onClick={() => setCreating(true)} aria-label="新任务">
            <Plus size={15} /><span className="hidden sm:inline">新任务</span><kbd className="ml-0.5 hidden rounded bg-accent-ink/15 px-1 font-mono text-[10px] md:inline">N</kbd>
          </Button>
        </div>
      </header>

      {error ? (
        <div className="surface m-5 rounded-panel p-5">
          <p className="font-medium">加载失败</p>
          <p className="mt-1 text-[13px] text-ink-2">{error}</p>
          <Button className="mt-4" size="sm" onClick={reload}><RotateCw size={13} />重试</Button>
        </div>
      ) : tree && tree.length === 0 ? (
        <EmptyTasks onCreate={() => setCreating(true)} projectName={selected.name} />
      ) : (
        <DndContext sensors={sensors} collisionDetection={closestCorners} onDragStart={e => setActiveId(String(e.active.id))} onDragCancel={() => setActiveId(null)} onDragEnd={onDragEnd}>
          {view === 'board' ? <KanbanView {...viewProps} /> : <ListView {...viewProps} />}
          <DragOverlay dropAnimation={{ duration: 160, easing: 'cubic-bezier(0.25, 1, 0.5, 1)' }}>
            {active && (view === 'list' ? <TaskRow task={active.task} overlay /> : active.parent ? <SubtaskCard task={active.task} overlay /> : <TaskCard task={active.task} overlay />)}
          </DragOverlay>
        </DndContext>
      )}
      {filtering && visible && visible.length !== total && (
        <div className="shrink-0 border-t border-line px-5 py-1.5 text-[11.5px] text-ink-3">显示 {visible.length} / {total} 条 · <button className="text-ink-2 hover:text-ink" onClick={() => { setSource('all'); setPriority('all'); setQ(''); }}>清除筛选</button></div>
      )}

      <NewTaskDialog open={creating} onOpenChange={setCreating} />
    </main>
  );
}
