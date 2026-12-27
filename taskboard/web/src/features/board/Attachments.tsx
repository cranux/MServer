import { ExternalLink, Paperclip, Upload, X } from 'lucide-react';
import { useEffect, useRef, useState, type DragEvent } from 'react';
import type { Attachment } from '../../api/types';
import { Button } from '../../components/ui/Button';
import { cn } from '../../lib/cn';
import { useBoardContext } from './useBoard';

const size = (bytes?: number | null) => {
  if (!bytes) return '';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
};

/** 附件：列出 / 上传（按钮或拖入）/ 删除。浏览器能渲染的（图片 / PDF / 文本）在新标签打开，其余下载。 */
export function Attachments({ taskId }: { taskId: string }) {
  const { listFiles, uploadFile, removeFile, revision } = useBoardContext();
  const [files, setFiles] = useState<Attachment[]>([]);
  const [busy, setBusy] = useState(0);
  const [over, setOver] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  // revision：项目在服务端变过（AI 用 upload_file 挂了文件等）就重拉
  useEffect(() => {
    let alive = true;
    listFiles(taskId).then(f => alive && setFiles(f)).catch(() => alive && setFiles([]));
    return () => { alive = false; };
  }, [taskId, listFiles, revision]);

  const add = async (picked: FileList | File[]) => {
    const list = [...picked]; if (!list.length) return;
    setBusy(n => n + list.length);
    for (const file of list) {
      try { const stored = await uploadFile(taskId, file); setFiles(fs => [...fs, stored]); }
      catch { /* 已 toast */ }
      finally { setBusy(n => n - 1); }
    }
  };
  const remove = async (id: string) => {
    setFiles(fs => fs.filter(f => f.id !== id));
    try { await removeFile(taskId, id); } catch { listFiles(taskId).then(setFiles).catch(() => undefined); }
  };
  const onDrop = (e: DragEvent) => { e.preventDefault(); setOver(false); void add(e.dataTransfer.files); };

  return (
    <section
      className={cn('space-y-2 rounded-card transition-[box-shadow] duration-150', over && 'ring-2 ring-accent/50')}
      onDragOver={e => { e.preventDefault(); setOver(true); }} onDragLeave={() => setOver(false)} onDrop={onDrop}
    >
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-2 text-[12px] font-semibold text-ink-3">
          <Paperclip size={12} />附件 {files.length > 0 && <span className="tabular-nums">{files.length}</span>}
        </div>
        <Button size="sm" variant="ghost" className="h-7 rounded-full px-2.5 text-[12px]" disabled={busy > 0} onClick={() => input.current?.click()}>
          <Upload size={13} />{busy > 0 ? '上传中…' : '上传'}
        </Button>
        <input ref={input} type="file" multiple hidden onChange={e => { void add(e.target.files ?? []); e.target.value = ''; }} />
      </div>
      {files.length === 0 && (
        <p className="rounded-card border border-dashed border-line-strong bg-bg/60 px-3 py-3 text-center text-[12px] text-ink-3">拖文件到这里，或点「上传」</p>
      )}
      <ul className="space-y-1">
        {files.map(f => (
          <li key={f.id} className="group surface surface-hover flex items-center gap-2 rounded-control py-1.5 pr-1.5 pl-3 text-[12.5px]">
            <a href={f.url} target="_blank" rel="noopener" className="flex min-w-0 flex-1 items-center gap-2 no-underline">
              <span className="min-w-0 flex-1 truncate text-ink-2">{f.name}</span>
              <span className="shrink-0 text-[11px] tabular-nums text-ink-3">{size(f.size)}</span>
              <ExternalLink size={12} className="shrink-0 text-ink-3" />
            </a>
            <button type="button" aria-label={`删除 ${f.name}`} onClick={() => void remove(f.id)}
              className="grid size-6 shrink-0 place-items-center rounded-full text-ink-3 opacity-0 transition-opacity hover:bg-danger/10 hover:text-danger group-hover:opacity-100 focus-visible:opacity-100">
              <X size={13} />
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
