import { describe, expect, it } from 'vitest';
import { shortcutKey, type KeyPress } from './shortcut';

const body = { tagName: 'BODY', isContentEditable: false };
const press = (key: string, more: Partial<KeyPress> = {}): KeyPress => ({ key, metaKey: false, ctrlKey: false, altKey: false, isComposing: false, keyCode: 0, target: body, ...more });

describe('shortcutKey', () => {
  it('passes a bare key pressed outside any text field', () => {
    expect(shortcutKey(press('n'))).toBe('n');
    expect(shortcutKey(press('v'))).toBe('v');
    expect(shortcutKey(press('Escape'))).toBe('Escape');
  });

  it('ignores keys typed into inputs and rich text', () => {
    for (const tagName of ['INPUT', 'TEXTAREA', 'SELECT']) expect(shortcutKey(press('n', { target: { tagName, isContentEditable: false } }))).toBeNull();
    // TipTap 的正文是 contenteditable 的 div
    expect(shortcutKey(press('n', { target: { tagName: 'DIV', isContentEditable: true } }))).toBeNull();
  });

  it('ignores keys that belong to an input method composition', () => {
    expect(shortcutKey(press('n', { isComposing: true }))).toBeNull();
    expect(shortcutKey(press('n', { keyCode: 229 }))).toBeNull();
  });

  it('ignores modified keys such as ⌘V / Ctrl+V', () => {
    expect(shortcutKey(press('v', { metaKey: true }))).toBeNull();
    expect(shortcutKey(press('v', { ctrlKey: true }))).toBeNull();
    expect(shortcutKey(press('n', { altKey: true }))).toBeNull();
  });
});
