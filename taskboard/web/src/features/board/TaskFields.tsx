import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { TaskTree } from '../../api/types';
import { Button } from '../../components/ui/Button';
import { Label } from '../../components/ui/Label';
import { ModeToggle, NoteEditor, type EditorMode } from '../../components/ui/NoteEditor';
import { Segmented } from '../../components/ui/Segmented';
import { cn } from '../../lib/cn';
import { Attachments } from './Attachments';
import { followRemote } from './draft';
import { STATUS_LABEL, STATUSES } from './glyph';
import { StatusIcon } from './StatusIcon';
import { PrioritySelect } from './PrioritySelect';
import { useBoardContext } from './useBoard';

/** 一个字段的编辑草稿：换任务时重置；库值变了按 followRemote 跟进，让位时把库值挂在 conflict 上。 */
function useDraft(value: string, taskId: string) {
  const [draft, setDraft] = useState(value);
  /** 远端（AI / 另一台）改过、但草稿也改过时挂起来的库值 */
  const [conflict, setConflict] = useState<string | null>(null);
  const draftRef = useRef(draft); draftRef.current = draft;
  /** 草稿的起点（上一次采用的库值）：只有库值离开它才算「远端改过」 */
  const baseRef = useRef(value);
  useEffect(() => { baseRef.current = value; setDraft(value); setConflict(null); }, [taskId]);
  useEffect(() => {
    if (value === baseRef.current) return;
    const next = followRemote(draftRef.current, baseRef.current, value);
    baseRef.current = value;
    setDraft(next.draft); setConflict(next.conflict);
  }, [value]);
  return { draft, setDraft, conflict, setConflict };
}

/** 一条任务能改的全部字段：标题 / 状态 / 优先级 / 备注 / 附件。
 *  检视面板（根任务）和子任务弹层共用这一份 —— 草稿与 AI 改动的冲突处理只有这一处。 */
export function TaskFields({ task }: { task: TaskTree }) {
  const { updateTask, uploadFile } = useBoardContext();
  // 标题不提示冲突：正在改的标题失焦即保存，人打的字优先
  const { draft: title, setDraft: setTitle } = useDraft(task.title, task.id);
  const { draft: note, setDraft: setNote, conflict, setConflict } = useDraft(task.note, task.id);
  const [noteMode, setNoteMode] = useState<EditorMode>('rich');

  const derived = task.children.length > 0;
  // 草稿写成实际保存的（去掉首尾空格）那份，否则它永远「改过」，之后 AI 改的标题跟不上来
  const saveTitle = () => { const t = title.trim(); if (t && t !== task.title) { setTitle(t); void updateTask(task.id, { title: t }); } else setTitle(task.title); };
  const saveNote = () => { if (note !== task.note) void updateTask(task.id, { note }); };
  useEffect(() => {
    if (note === task.note) return;
    const t = setTimeout(() => void updateTask(task.id, { note }), 900);
    return () => clearTimeout(t);
  }, [note, task.id, task.note, updateTask]);
  const takeRemote = () => { const r = conflict; setConflict(null); if (r !== null) setNote(r); };

  return (
    <div className="space-y-6">
      <input
        value={title} onChange={e => setTitle(e.target.value)} onBlur={saveTitle}
        onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => { if (e.key === 'Enter') (e.target as HTMLInputElement).blur(); }}
        aria-label="标题" className="-mx-2 w-[calc(100%+16px)] rounded-control border border-transparent bg-transparent px-2 py-1 text-[18px] font-bold leading-snug tracking-tight text-ink outline-none transition-colors duration-150 hover:bg-hover focus:border-accent/40 focus:bg-field"
      />

      {derived ? (
        <section className="flex flex-wrap items-center justify-between gap-2">
          <span className="flex items-center gap-1.5 text-[13px] text-ink-2">
            <StatusIcon status={task.status} size={14} />{STATUS_LABEL[task.status]}
            <span className="text-ink-3">· 由 {task.children.length} 个子任务推导</span>
          </span>
          <PrioritySelect value={task.priority} onChange={p => void updateTask(task.id, { priority: p })} />
        </section>
      ) : (
        <>
          <section className="space-y-2">
            <Label>状态</Label>
            <Segmented
              label="状态" value={task.status}
              onChange={s => void updateTask(task.id, { status: s })}
              options={STATUSES.map(s => ({ value: s, label: <><StatusIcon status={s} size={14} />{STATUS_LABEL[s]}</> }))}
            />
          </section>

          <section className="space-y-2">
            <Label>优先级</Label>
            <PrioritySelect value={task.priority} onChange={p => void updateTask(task.id, { priority: p })} />
          </section>
        </>
      )}

      <section className="space-y-2">
        <div className="flex items-center justify-between"><Label>备注</Label><ModeToggle value={noteMode} onChange={setNoteMode} /></div>
        <NoteEditor key={task.id} value={note} onChange={setNote} onSave={saveNote} mode={noteMode} onModeChange={setNoteMode} minHeight={120} placeholder="背景、验收标准、给 AI 的提示…"
          onUploadImage={file => uploadFile(task.id, file, 'image').then(f => f.url)} />
        {conflict !== null && (
          <div className="flex flex-wrap items-center gap-2 rounded-control border border-doing/30 bg-doing-soft px-3 py-2 text-[12px] text-ink-2">
            <span className="min-w-0 flex-1">AI 刚改过这条备注，你的改动还没保存。</span>
            {/* 我写的那份是默认动作：它已经在库里，点错一下不会把谁的字弄丢 */}
            <Button size="sm" onClick={() => setConflict(null)}>保留我的</Button>
            <Button size="sm" variant="ghost" title="用 AI 那份覆盖当前草稿" onClick={takeRemote}>用 AI 的版本</Button>
          </div>
        )}
      </section>

      <Attachments taskId={task.id} />
    </div>
  );
}
