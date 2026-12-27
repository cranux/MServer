import { describe, expect, it } from 'vitest';
import { cn } from './cn';

describe('cn', () => {
  it('lets a later utility override a conflicting earlier one', () => {
    expect(cn('h-8 px-3 gap-1.5', 'w-8 px-0')).toBe('h-8 gap-1.5 w-8 px-0');
    expect(cn('rounded-panel p-6', 'p-0')).toBe('rounded-panel p-0');
  });

  it('keeps project colors apart from font sizes', () => {
    expect(cn('text-sm text-ink', 'text-[13px]')).toBe('text-ink text-[13px]');
    expect(cn('text-ink-3', 'text-accent-ink')).toBe('text-accent-ink');
  });

  it('treats the project radius and shadow tokens as their utility groups', () => {
    expect(cn('rounded-lg', 'rounded-panel')).toBe('rounded-panel');
    expect(cn('rounded-lg', 'rounded-control')).toBe('rounded-control');
    expect(cn('shadow-1', 'shadow-2')).toBe('shadow-2');
  });

  it('drops falsy parts and keeps custom component classes', () => {
    expect(cn('surface', false, null, undefined, 'field')).toBe('surface field');
  });
});
