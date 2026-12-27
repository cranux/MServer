import { Segmented } from './Segmented';

export type EditorMode = 'rich' | 'source';

/** 富文本 / Markdown 源码切换（独立模块，避免把 TipTap 拖进首屏包）。 */
export function ModeToggle({ value, onChange, className }: { value: EditorMode; onChange: (m: EditorMode) => void; className?: string }) {
  return <Segmented size="sm" label="编辑模式" className={className} value={value} onChange={onChange} options={[{ value: 'rich', label: '富文本' }, { value: 'source', label: 'Markdown' }]} />;
}
