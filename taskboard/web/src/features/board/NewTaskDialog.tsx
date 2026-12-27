import { CornerDownLeft } from 'lucide-react';
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import type { Priority } from '../../api/types';
import { Avatar } from '../../components/ui/Avatar';
import { Button } from '../../components/ui/Button';
import { Dialog } from '../../components/ui/Dialog';
import { ModeToggle, NoteEditor, type EditorMode } from '../../components/ui/NoteEditor';
import { PrioritySelect } from './PrioritySelect';
import { useBoardContext } from './useBoard';

/** 任务撰写器：大标题输入 + 富文本备注 + 底栏属性。 */
export function NewTaskDialog({ open, onOpenChange, parentId }: { open: boolean; onOpenChange: (o: boolean) => void; parentId?: string }) {
  const { createTask, selected } = useBoardContext();
  const [title, setTitle] = useState('');
  const [note, setNote] = useState('');
  const [priority, setPriority] = useState<Priority>('medium');
  const [mode, setMode] = useState<EditorMode>('rich');
  const [busy, setBusy] = useState(false);
  const titleRef = useRef<HTMLInputElement>(null);
  /** 任务还没建、图片没处挂：先用 blob: 地址在编辑器里预览，创建时一起上传 */
  const staged = useRef(new Map<string, File>());
  const stage = async (file: File) => { const src = URL.createObjectURL(file); staged.current.set(src, file); return src; };
  const unstage = () => { staged.current.forEach((_, src) => URL.revokeObjectURL(src)); staged.current.clear(); };
  useEffect(() => unstage, []);
  /** 编辑器挂载时会连抢两帧焦点，这里连续几帧把焦点按回标题 */
  const reclaimTitle = () => {
    const back = () => { if (!note) titleRef.current?.focus(); };
    back(); requestAnimationFrame(back); requestAnimationFrame(() => requestAnimationFrame(back)); setTimeout(back, 120);
  };

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!title.trim() || busy) return;
    setBusy(true);
    await createTask({ title: title.trim(), note: note.trim(), priority, parent_id: parentId ?? null }, staged.current);
    setBusy(false); setTitle(''); setNote(''); setPriority('medium'); unstage();
    onOpenChange(false);
  };
  const onKey = (e: KeyboardEvent) => { if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') void submit(); };

  return (
    <Dialog open={open} onOpenChange={onOpenChange} size="lg" title={parentId ? '新子任务' : '新任务'} hideTitle className="p-0">
      <form onSubmit={submit} onKeyDown={onKey} className="flex max-h-[min(84vh,860px)] flex-col">
        {/* 编辑模式切换放在这一行：放进编辑器工具栏会被挤到第二行 */}
        <div className="flex items-center gap-2 pl-6 pr-14 pt-4 text-[12px] text-ink-3">
          {selected && <><Avatar name={selected.name} size="sm" /><span className="text-ink-2">{selected.name}</span><span>·</span></>}
          <span>{parentId ? '新子任务' : '新任务'}</span>
          <ModeToggle value={mode} onChange={setMode} className="ml-auto" />
        </div>
        <input
          ref={titleRef} autoFocus value={title} onChange={e => setTitle(e.target.value)} placeholder="要做什么？" aria-label="标题"
          className="mx-6 mt-2 w-[calc(100%-48px)] bg-transparent text-[24px] font-bold leading-tight tracking-tight text-ink outline-none placeholder:text-ink-3/60"
        />
        <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-2 pt-4">
          <NoteEditor value={note} onChange={setNote} mode={mode} onModeChange={setMode} minHeight={260} placeholder="备注（可选）：背景、验收标准、给 AI 的提示…" onReady={reclaimTitle} onUploadImage={stage} />
        </div>
        <div className="flex items-center justify-between gap-3 rounded-b-[24px] border-t border-line bg-bg/50 px-6 py-4">
          <div className="flex items-center gap-3">
            <span className="text-[12px] text-ink-3">优先级</span>
            <PrioritySelect value={priority} onChange={setPriority} />
          </div>
          <div className="flex items-center gap-3">
            <span className="hidden items-center gap-1 font-mono text-[11px] text-ink-3 sm:inline-flex">⌘<CornerDownLeft size={11} /></span>
            <Button type="submit" variant="primary" disabled={!title.trim() || busy}>{busy ? '创建中…' : '创建任务'}</Button>
          </div>
        </div>
      </form>
    </Dialog>
  );
}
