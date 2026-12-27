import { Highlight } from '@tiptap/extension-highlight';
import { Image } from '@tiptap/extension-image';
import { TaskItem, TaskList } from '@tiptap/extension-list';
import { TableKit } from '@tiptap/extension-table';
import { Placeholder } from '@tiptap/extensions';
import { Markdown } from '@tiptap/markdown';
import { EditorContent, useEditor, useEditorState, type Editor } from '@tiptap/react';
import { StarterKit } from '@tiptap/starter-kit';
import {
  Bold, Code, Heading1, Heading2, Heading3, Highlighter, ImagePlus, Italic, Link2, List, ListChecks, ListOrdered,
  Minus, Quote, Redo2, SquareCode, Strikethrough, Table, Trash2, Underline, Undo2, Upload,
} from 'lucide-react';
import type { EditorView } from '@tiptap/pm/view';
import { DropdownMenu as M } from 'radix-ui';
import { useEffect, useRef, useState, type ReactNode, type SyntheticEvent } from 'react';
import { toast } from 'sonner';
import { cn } from '../../lib/cn';
import { isImage, transferImages } from '../../lib/transferImages';
import { Lightbox } from './Lightbox';
import { ModeToggle, type EditorMode } from './EditorMode';

export type { EditorMode };
export interface RichEditorProps {
  value: string; onChange: (md: string) => void; onSave?: () => void; placeholder?: string; minHeight?: number; className?: string; autoFocus?: boolean;
  /** 受控模式：由外部渲染切换控件（如放在标题行），编辑器内不再显示 */
  mode?: EditorMode; onModeChange?: (m: EditorMode) => void;
  /** 编辑器挂载完成（TipTap 此时会抢焦点，调用方可借此夺回） */
  onReady?: () => void;
  /** 粘贴 / 拖入 / 工具栏上传图片时调用，返回可用的图片地址；不传则只能填图片地址 */
  onUploadImage?: (file: File) => Promise<string>;
}
type Mode = EditorMode;

/** 所见即所得编辑器，底层存 Markdown（AI 通过 MCP 写入的内容原样可读）。 */
export function RichEditor({ value, onChange, onSave, placeholder = '写点什么…', minHeight = 240, className, autoFocus, mode: controlled, onModeChange, onReady, onUploadImage }: RichEditorProps) {
  const [inner, setInner] = useState<Mode>('rich');
  const [preview, setPreview] = useState<{ srcs: string[]; index: number } | null>(null);
  const mode = controlled ?? inner;
  const setMode = (m: Mode) => { setInner(m); onModeChange?.(m); };
  const cb = useRef({ value, onChange, onSave, onReady, onUploadImage }); cb.current = { value, onChange, onSave, onReady, onUploadImage };
  const source = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  // TipTap 挂载后会自行抢焦点；未指定 autoFocus 时把这次「非用户操作」的聚焦交还给调用方
  const guardUntil = useRef(Date.now() + 2500);
  const touched = useRef(false);
  const last = useRef(value); // 编辑器最后一次产出/接收的 markdown，避免把自己的输出再灌回去

  /** 逐张上传图片，传好一张就交给 place 放进正文。上传中用 toast 提示，不插占位。 */
  const uploadImages = (files: File[], place: (src: string, file: File) => void) => {
    const upload = cb.current.onUploadImage;
    const images = files.filter(isImage);
    if (!upload || !images.length) return false;
    for (const file of images) {
      // 当场把字节读进内存：拖进来的可能是临时文件（截图缩略图、微信），拖完就被系统删掉，之后再读（新建任务时要等到创建才上传）就没了
      const held = file.arrayBuffer().then(
        bytes => new File([bytes], file.name, { type: file.type }),
        (e: Error) => { toast.error(`读不到 ${file.name}：${e.message}`); throw e; },
      );
      void toast.promise(held.then(upload).then(src => place(src, file)), { loading: `上传 ${file.name}…`, success: '图片已插入' });   // 上传失败由业务层 uploadFile 统一提示，这里只收掉 loading
    }
    return true;
  };
  /** 富文本：插到指定位置（不传 pos 则插在光标处） */
  const insertImages = (view: EditorView, files: File[], pos?: number) => uploadImages(files, (src, file) => {
    const node = view.state.schema.nodes.image!.create({ src, alt: file.name });
    const tr = pos === undefined ? view.state.tr.replaceSelectionWith(node) : view.state.tr.insert(Math.min(pos, view.state.doc.content.size), node);
    view.dispatch(tr.scrollIntoView());
  });
  /** Markdown 源码：在光标处写入 `![文件名](地址)`；传完时已切回富文本就接在末尾 */
  const insertMarkdown = (files: File[]) => uploadImages(files, (src, file) => {
    const el = source.current, md = cb.current.value;
    const from = el?.selectionStart ?? md.length, to = el?.selectionEnd ?? md.length;
    const image = `![${file.name.replace(/[[\]\\]/g, '\\$&')}](${src})`;
    cb.current.onChange(md.slice(0, from) + image + md.slice(to));
    requestAnimationFrame(() => el?.setSelectionRange(from + image.length, from + image.length));
  });
  /** 剪贴板 / 拖放里的图片交给上传。返回 true = 其余内容不再粘贴；图文混排时文字照常粘贴，图片传完再插 */
  const takeImages = (data: DataTransfer | null, insert: (images: File[]) => boolean) => {
    const { images, keepText } = transferImages(data);
    return insert(images) && !keepText;
  };
  const takeSource = (event: SyntheticEvent, data: DataTransfer | null) => { if (takeImages(data, insertMarkdown)) event.preventDefault(); };

  const editor = useEditor({
    extensions: [
      StarterKit.configure({ heading: { levels: [1, 2, 3] }, link: { openOnClick: false, autolink: true, defaultProtocol: 'https' } }),
      TaskList, TaskItem.configure({ nested: true }),
      TableKit.configure({ table: { resizable: false } }),
      Image, Highlight,
      Placeholder.configure({ placeholder }),
      Markdown.configure({ markedOptions: { gfm: true } }),
    ],
    content: value,
    contentType: 'markdown',
    autofocus: autoFocus ? 'end' : false,
    editorProps: {
      attributes: { class: 'md rich-editor px-3.5 py-3 text-[13.5px] leading-relaxed outline-none' },
      handlePaste: (view, event) => {
        if (!takeImages(event.clipboardData, images => insertImages(view, images))) return false;
        event.preventDefault(); return true;
      },
      handleDrop: (view, event, _slice, moved) => {
        if (moved) return false;
        const pos = view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos;
        if (!takeImages(event.dataTransfer, images => insertImages(view, images, pos))) return false;
        event.preventDefault(); return true;
      },
      handleDOMEvents: {
        mousedown: () => { touched.current = true; return false; },
        touchstart: () => { touched.current = true; return false; },
        // 点正文里的图片 → 弹预览（要改图片本身可切到 Markdown 模式）
        click: (view, event) => {
          const target = event.target as HTMLElement;
          if (!(target instanceof HTMLImageElement)) return false;
          const srcs = [...view.dom.querySelectorAll('img')].map(img => img.getAttribute('src') ?? '');
          const index = Math.max(0, srcs.indexOf(target.getAttribute('src') ?? ''));
          setPreview({ srcs, index });
          event.preventDefault();
          return true;
        },
      },
    },
    onCreate: () => { guardUntil.current = Date.now() + 1200; },
    onUpdate: ({ editor }) => { const md = editor.getMarkdown(); last.current = md; cb.current.onChange(md); },
    onBlur: () => cb.current.onSave?.(),
    onFocus: () => { if (!autoFocus && !touched.current && Date.now() < guardUntil.current) cb.current.onReady?.(); },
  });

  // 外部变化（AI 写入 / 切换任务 / 选用 AI 版本）同步进编辑器。不看焦点：光标停在这里、人切去终端让 AI 改备注，
  // 回来也该看到新内容；正在打的字不会被冲掉，因为草稿改过时上层不会换 value（任务详情里由 followRemote 把关）
  useEffect(() => {
    if (!editor || value === last.current || mode === 'source') return;
    last.current = value;
    editor.chain().setContent(value, { contentType: 'markdown', emitUpdate: false }).run();
  }, [value, editor, mode]);

  return (
    <div className={cn('field overflow-hidden rounded-card border border-line transition-[border-color,box-shadow] duration-150 focus-within:border-accent/50', className)}>
      <div className="flex min-h-9 flex-wrap items-center gap-y-1 border-b border-line px-1.5 py-1">
        {mode === 'rich' && editor && <Toolbar editor={editor} onPickImages={onUploadImage && (() => picker.current?.click())} />}
        {controlled === undefined && <div className="ml-auto pl-2"><ModeToggle value={mode} onChange={setMode} /></div>}
      </div>
      <input ref={picker} type="file" accept="image/*" multiple hidden onChange={e => { if (editor) insertImages(editor.view, [...(e.target.files ?? [])]); e.target.value = ''; }} />
      {preview && <Lightbox srcs={preview.srcs} index={preview.index} onIndex={i => setPreview(p => (p ? { ...p, index: i } : p))} onClose={() => setPreview(null)} />}
      {mode === 'rich' ? (
        <div style={{ minHeight }} className="[&_.rich-editor]:min-h-[inherit]"><EditorContent editor={editor} style={{ minHeight }} /></div>
      ) : (
        <textarea
          ref={source} value={value} onChange={e => onChange(e.target.value)} onBlur={onSave} aria-label="Markdown 源码" spellCheck={false}
          onPaste={e => takeSource(e, e.clipboardData)} onDrop={e => takeSource(e, e.dataTransfer)}
          className="block w-full resize-y bg-transparent px-3.5 py-3 font-mono text-[12.5px] leading-relaxed text-ink outline-none placeholder:text-ink-3"
          style={{ minHeight }} placeholder={placeholder}
        />
      )}
    </div>
  );
}

function Toolbar({ editor, onPickImages }: { editor: Editor; onPickImages?: () => void }) {
  const s = useEditorState({
    editor,
    selector: ({ editor: e }) => ({
      h1: e.isActive('heading', { level: 1 }), h2: e.isActive('heading', { level: 2 }), h3: e.isActive('heading', { level: 3 }),
      bold: e.isActive('bold'), italic: e.isActive('italic'), underline: e.isActive('underline'), strike: e.isActive('strike'),
      highlight: e.isActive('highlight'), code: e.isActive('code'), bullet: e.isActive('bulletList'), ordered: e.isActive('orderedList'),
      task: e.isActive('taskList'), quote: e.isActive('blockquote'), codeBlock: e.isActive('codeBlock'), link: e.isActive('link'), table: e.isActive('table'),
      canUndo: e.can().undo(), canRedo: e.can().redo(),
    }),
  });
  /** 每次点击现开一条链：chain() 里的命令是当场执行的，写在渲染期会让编辑器把别处的焦点抢过来 */
  const c = () => editor.chain().focus();
  const setLink = () => {
    const prev = editor.getAttributes('link').href as string | undefined;
    const url = window.prompt('链接地址', prev ?? 'https://');
    if (url === null) return;
    if (!url.trim()) c().extendMarkRange('link').unsetLink().run();
    else c().extendMarkRange('link').setLink({ href: url.trim() }).run();
  };
  const addImage = () => { const url = window.prompt('图片地址'); if (url?.trim()) c().setImage({ src: url.trim() }).run(); };

  return (
    <>
      <Group>
        <T label="标题 1" on={s.h1} onClick={() => c().toggleHeading({ level: 1 }).run()}><Heading1 size={14} /></T>
        <T label="标题 2" on={s.h2} onClick={() => c().toggleHeading({ level: 2 }).run()}><Heading2 size={14} /></T>
        <T label="标题 3" on={s.h3} onClick={() => c().toggleHeading({ level: 3 }).run()}><Heading3 size={14} /></T>
      </Group>
      <Group>
        <T label="粗体 ⌘B" on={s.bold} onClick={() => c().toggleBold().run()}><Bold size={14} /></T>
        <T label="斜体 ⌘I" on={s.italic} onClick={() => c().toggleItalic().run()}><Italic size={14} /></T>
        <T label="下划线 ⌘U" on={s.underline} onClick={() => c().toggleUnderline().run()}><Underline size={14} /></T>
        <T label="删除线" on={s.strike} onClick={() => c().toggleStrike().run()}><Strikethrough size={14} /></T>
        <T label="高亮" on={s.highlight} onClick={() => c().toggleHighlight().run()}><Highlighter size={14} /></T>
        <T label="行内代码 ⌘E" on={s.code} onClick={() => c().toggleCode().run()}><Code size={14} /></T>
      </Group>
      <Group>
        <T label="无序列表" on={s.bullet} onClick={() => c().toggleBulletList().run()}><List size={14} /></T>
        <T label="有序列表" on={s.ordered} onClick={() => c().toggleOrderedList().run()}><ListOrdered size={14} /></T>
        <T label="任务清单" on={s.task} onClick={() => c().toggleTaskList().run()}><ListChecks size={14} /></T>
        <T label="引用" on={s.quote} onClick={() => c().toggleBlockquote().run()}><Quote size={14} /></T>
        <T label="代码块" on={s.codeBlock} onClick={() => c().toggleCodeBlock().run()}><SquareCode size={14} /></T>
        <T label="分割线" onClick={() => c().setHorizontalRule().run()}><Minus size={14} /></T>
      </Group>
      <Group>
        <T label="链接 ⌘K" on={s.link} onClick={setLink}><Link2 size={14} /></T>
        {onPickImages ? <ImageMenu onUpload={onPickImages} onLink={addImage} /> : <T label="图片地址" onClick={addImage}><ImagePlus size={14} /></T>}
        <T label="表格" on={s.table} onClick={() => (s.table ? c().deleteTable() : c().insertTable({ rows: 3, cols: 3, withHeaderRow: true })).run()}>{s.table ? <Trash2 size={14} /> : <Table size={14} />}</T>
        {s.table && <>
          <Txt label="在下方插入行" onClick={() => c().addRowAfter().run()}>+行</Txt>
          <Txt label="在右侧插入列" onClick={() => c().addColumnAfter().run()}>+列</Txt>
          <Txt label="删除当前行" onClick={() => c().deleteRow().run()}>−行</Txt>
          <Txt label="删除当前列" onClick={() => c().deleteColumn().run()}>−列</Txt>
        </>}
      </Group>
      <Group>
        <T label="撤销 ⌘Z" disabled={!s.canUndo} onClick={() => c().undo().run()}><Undo2 size={14} /></T>
        <T label="重做 ⇧⌘Z" disabled={!s.canRedo} onClick={() => c().redo().run()}><Redo2 size={14} /></T>
      </Group>
    </>
  );
}

const Group = ({ children }: { children: ReactNode }) => <div className="flex items-center border-r border-line pr-0.5 last:border-r-0 last:pr-0 [&+&]:pl-0.5">{children}</div>;
const tool = (on?: boolean) => cn('grid size-[26px] place-items-center rounded-[8px] transition-colors duration-150 disabled:opacity-30', on ? 'bg-accent-soft text-accent' : 'text-ink-3 enabled:hover:bg-hover enabled:hover:text-ink');
function T({ label, on, disabled, onClick, children }: { label: string; on?: boolean; disabled?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" title={label} aria-label={label} aria-pressed={on} disabled={disabled} onMouseDown={e => e.preventDefault()} onClick={onClick} className={tool(on)}>
      {children}
    </button>
  );
}
const menuItem = 'flex h-8 cursor-pointer select-none items-center gap-2 rounded-[8px] px-2.5 text-[13px] text-ink-2 outline-none transition-colors duration-100 data-[highlighted]:bg-hover data-[highlighted]:text-ink';
/** 图片：上传是主路径，填地址是另一种来源。菜单关上时不把焦点还给按钮，填完地址光标留在正文里 */
function ImageMenu({ onUpload, onLink }: { onUpload: () => void; onLink: () => void }) {
  return (
    <M.Root>
      <M.Trigger title="图片" aria-label="图片" className={cn(tool(), 'data-[state=open]:bg-hover data-[state=open]:text-ink')}><ImagePlus size={14} /></M.Trigger>
      <M.Portal>
        <M.Content align="start" sideOffset={6} collisionPadding={12} onCloseAutoFocus={e => e.preventDefault()} className="popover z-50 min-w-[152px] rounded-card p-1">
          <M.Item className={menuItem} onSelect={onUpload}><Upload size={14} className="text-ink-3" />上传图片…</M.Item>
          <M.Item className={menuItem} onSelect={onLink}><Link2 size={14} className="text-ink-3" />输入图片地址…</M.Item>
        </M.Content>
      </M.Portal>
    </M.Root>
  );
}
function Txt({ label, onClick, children }: { label: string; onClick: () => void; children: ReactNode }) {
  return <button type="button" title={label} onMouseDown={e => e.preventDefault()} onClick={onClick} className="h-[26px] rounded-[8px] px-1.5 font-mono text-[11px] text-ink-3 transition-colors duration-150 hover:bg-hover hover:text-ink">{children}</button>;
}
