import { Suspense, lazy } from 'react';
import type { RichEditorProps } from './RichEditor';
export { ModeToggle, type EditorMode } from './EditorMode';

const RichEditor = lazy(() => import('./RichEditor').then(m => ({ default: m.RichEditor })));

/** 备注编辑器（按需加载 TipTap，首屏不背这份体积）。 */
export function NoteEditor(props: RichEditorProps) {
  return (
    <Suspense fallback={<div className="field animate-pulse rounded-card border border-line" style={{ minHeight: (props.minHeight ?? 240) + 37 }} />}>
      <RichEditor {...props} />
    </Suspense>
  );
}
