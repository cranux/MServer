import { Plus } from 'lucide-react';
import { useState, type FormEvent } from 'react';
import { cn } from '../../lib/cn';
import { useBoardContext } from './useBoard';

/** 加子任务：点一下变输入框，回车加一条且焦点留在原地，Esc 或空着失焦收起。 */
export function AddSubtask({ parentId, label, className }: { parentId: string; label: string; className?: string }) {
  const { createTask } = useBoardContext();
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState('');

  const add = (e: FormEvent) => {
    e.preventDefault();
    const title = draft.trim();
    if (!title) return;
    setDraft('');
    void createTask({ title, parent_id: parentId });
  };

  if (!open) {
    return (
      <button type="button" aria-label={label} onClick={e => { e.stopPropagation(); setOpen(true); }}
        className={cn('inline-flex items-center gap-1 text-[11.5px] leading-5 transition-colors duration-150', className)}>
        <Plus size={12} />{label}
      </button>
    );
  }
  return (
    <form onSubmit={add} onClick={e => e.stopPropagation()} className="flex w-full items-center gap-1.5">
      <input
        autoFocus value={draft} onChange={e => setDraft(e.target.value)} placeholder={`${label}，回车确认`} aria-label={label}
        /* 卡片本身是可拖拽节点，回车会被 dnd-kit 的键盘传感器截走：输入框里的按键不归卡片管 */
        onKeyDown={e => { e.stopPropagation(); if (e.key === 'Escape') setOpen(false); }}
        onBlur={() => { if (!draft.trim()) setOpen(false); }}
        className="field h-8 min-w-0 flex-1 rounded-control border border-line px-2.5 text-[12.5px] text-ink outline-none placeholder:text-ink-3 transition-[border-color,box-shadow] duration-150 focus:border-accent/50"
      />
    </form>
  );
}
