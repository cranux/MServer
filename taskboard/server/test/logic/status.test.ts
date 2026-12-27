import { describe, expect, it } from 'vitest';
import { deriveParentStatus } from '../../src/logic/status.js';
const s = (...xs: Array<'todo' | 'doing' | 'done'>) => xs.map(status => ({ status }));
describe('deriveParentStatus', () => {
  it('all done -> done', () => expect(deriveParentStatus(s('done', 'done'))).toBe('done'));
  it('all todo -> todo', () => expect(deriveParentStatus(s('todo', 'todo'))).toBe('todo'));
  it('any doing -> doing', () => expect(deriveParentStatus(s('todo', 'doing'))).toBe('doing'));
  it('partial done -> doing', () => expect(deriveParentStatus(s('todo', 'done'))).toBe('doing'));
  it('empty -> todo', () => expect(deriveParentStatus([])).toBe('todo'));
});
