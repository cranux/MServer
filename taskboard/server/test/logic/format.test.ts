import { describe, expect, it } from 'vitest';
import { formatSearchForAI, formatTasksForAI, moreHint, noProjectHint } from '../../src/logic/format.js';
import type { Task, TaskTree } from '../../src/logic/types.js';
const base = { project_id: 'p', note: '', source: 'ai' as const, position: 0, created_at: '', updated_at: '', completed_at: null };
describe('formatTasksForAI', () => {
  it('renders tree grouped by status with ids, priority and subtasks', () => {
    const tree: TaskTree[] = [
      { ...base, id: 't1', parent_id: null, title: 'Build API', status: 'doing', priority: 'high',
        children: [
          { ...base, id: 't2', parent_id: 't1', title: 'Routes', status: 'done', priority: 'medium' },
          { ...base, id: 't3', parent_id: 't1', title: 'Auth', status: 'todo', priority: 'medium', note: 'bearer' },
        ] },
      { ...base, id: 't4', parent_id: null, title: 'Docs', status: 'todo', priority: 'low', children: [] },
    ];
    const out = formatTasksForAI('demo', tree);
    expect(out).toContain('# demo');
    expect(out).toContain('## doing (1)');
    expect(out).toContain('- [~] t1 [high] Build API (1/2)');
    expect(out).toContain('  - [x] t2 Routes');
    expect(out).toContain('  - [ ] t3 Auth — bearer');
    expect(out).toContain('## todo (1)');
    expect(out).toContain('- [ ] t4 [low] Docs');
    expect(out).toContain('## done (0)');
  });
  it('says empty when no tasks', () => expect(formatTasksForAI('x', [])).toContain('(no tasks)'));
});

describe('moreHint', () => {
  it('is silent when everything is listed', () => {
    expect(moreHint(3, 3, 'demo')).toBe('');
    expect(moreHint(5, 3, 'demo')).toBe('');
  });
  it('names the remainder and the ways to narrow down', () => {
    const hint = moreHint(2, 7, 'demo');
    expect(hint).toContain('5 more top-level task(s) in "demo"');
    expect(hint).toContain('top_level_only');
    expect(hint).toContain('limit');
  });
});

describe('formatSearchForAI', () => {
  const task = (o: Partial<Task> & { id: string; title: string }): Task => ({ ...base, parent_id: null, status: 'todo', priority: 'medium', ...o });
  it('groups by project and marks subtasks with their parent', () => {
    const parent = task({ id: 'a', title: 'Parent task' });
    const out = formatSearchForAI([
      { project: 'demo', task: parent, parent: null },
      { project: 'demo', task: task({ id: 'b', title: 'Auth', note: 'bearer', parent_id: 'a', priority: 'high' }), parent },
      { project: 'other', task: task({ id: 'c', title: 'Docs' }), parent: null },
    ]);
    expect(out).toContain('## demo');
    expect(out).toContain('- [ ] a [medium] Parent task');
    expect(out).toContain('- ↳ [ ] b [high] Auth — bearer ← Parent task');
    expect(out).toContain('## other');
    expect(out.match(/## /g)).toHaveLength(2);
  });
  it('says empty when nothing matched', () => expect(formatSearchForAI([])).toBe('(no matches)'));
});

describe('noProjectHint', () => {
  it('names the miss and lists what does exist, so the AI can correct itself', () => {
    const out = noProjectHint('旧名字', ['新名字', 'Demo']);
    expect(out).toContain('"旧名字"');
    expect(out).toContain('"新名字"');
    expect(out).toContain('"Demo"');
    expect(out).toContain('create_tasks');
  });
  it('says the board is empty when there are no projects at all', () => {
    expect(noProjectHint('随便', [])).toContain('no projects yet');
  });
});
