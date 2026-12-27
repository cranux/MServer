import { describe, expect, it } from 'vitest';
import { createTaskSchema, moveTaskSchema, updateTaskSchema } from '../../src/logic/types.js';

describe('schemas', () => {
  it('createTask defaults priority to medium and source to human', () => {
    const r = createTaskSchema.parse({ project: 'p', title: 't' });
    expect(r.priority).toBe('medium');
    expect(r.source).toBe('human');
    expect(r.note).toBe('');
  });
  it('rejects empty title', () => {
    expect(() => createTaskSchema.parse({ project: 'p', title: '  ' })).toThrow();
  });
  it('updateTask rejects unknown status', () => {
    expect(() => updateTaskSchema.parse({ status: 'blocked' })).toThrow();
  });
  it('moveTask allows empty body', () => {
    expect(moveTaskSchema.parse({})).toEqual({});
  });
});
