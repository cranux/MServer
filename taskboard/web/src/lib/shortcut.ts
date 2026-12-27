type Editable = { tagName?: string; isContentEditable?: boolean };
export interface KeyPress { key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; isComposing: boolean; keyCode: number; target: EventTarget | Editable | null }

const TEXT_FIELDS = new Set(['INPUT', 'TEXTAREA', 'SELECT']);

/** 全局单键快捷键（N / V / Esc）该响应的键。属于打字的按键返回 null：
 *  落在输入框或富文本（contenteditable）里、输入法拼字中（isComposing，部分浏览器只给 keyCode 229）、带 ⌘ / Ctrl / Alt（⌘V 是粘贴不是 V）。 */
export function shortcutKey(e: KeyPress): string | null {
  const t = e.target as Editable | null;
  const typing = !!t && (t.isContentEditable === true || TEXT_FIELDS.has(t.tagName ?? ''));
  if (typing || e.isComposing || e.keyCode === 229 || e.metaKey || e.ctrlKey || e.altKey) return null;
  return e.key;
}
