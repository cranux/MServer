import { describe, expect, it } from 'vitest';
import { parseRestoreManifest, planRestore, type RestoreConflicts } from '../../src/logic/backup-restore.js';

const project = (id: string, name = `name-${id}`) => ({ id, name, created_at: '2026-01-01T00:00:00.000Z' });
const task = (id: string, projectId: string, extra: Record<string, unknown> = {}) => ({
  id, project_id: projectId, parent_id: null, title: `task ${id}`, note: '', status: 'todo', priority: 'medium', source: 'human',
  position: 0, created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z', completed_at: null, external_id: null, note_hash: null, ...extra,
});
const file = (id: string, owner: string, extra: Record<string, unknown> = {}) => ({
  id, owner, source_key: id, name: `${id}.png`, suffix: 'png', size: 3, kind: 'image', created_at: '2026-01-01T00:00:00.000Z', path: `files/${id}.png`, ...extra,
});
const v2 = (extra: Record<string, unknown> = {}) => ({
  version: 2, createdAt: '2026-10-01T03:00:00.000Z',
  projects: [project('P1', 'Alpha'), project('P2', 'Beta')],
  tasks: [task('T1', 'P1'), task('T2', 'P1', { parent_id: 'T1' }), task('T3', 'P2', { external_id: 'yunxiao:9' })],
  files: [file('F1', 'T2'), file('F2', 'yunxiao:9')],
  ...extra,
});

describe('restore manifest', () => {
  it('normalizes version 1 and version 2 manifests', () => {
    const multi = parseRestoreManifest(v2());
    expect(multi.projects.map(p => p.id)).toEqual(['P1', 'P2']);
    expect(multi.tasks).toHaveLength(3);
    const single = parseRestoreManifest({ version: 1, createdAt: '2026-10-01T03:00:00.000Z', project: project('P1'), tasks: [task('T1', 'P1')], files: [file('F1', 'T1')] });
    expect(single).toMatchObject({ createdAt: '2026-10-01T03:00:00.000Z', projects: [{ id: 'P1' }], files: [{ id: 'F1', path: 'files/F1.png' }] });
  });

  it.each([
    ['unknown version', { version: 3 }],
    ['task in a project outside the backup', { tasks: [task('T1', 'P9')] }],
    ['missing parent', { tasks: [task('T1', 'P1', { parent_id: 'T9' })], files: [] }],
    ['parent in another project', { tasks: [task('T1', 'P2'), task('T2', 'P1', { parent_id: 'T1' })], files: [] }],
    ['grandchild task', { tasks: [task('T1', 'P1'), task('T2', 'P1', { parent_id: 'T1' }), task('T3', 'P1', { parent_id: 'T2' })], files: [] }],
    ['duplicate task id', { tasks: [task('T1', 'P1'), task('T1', 'P2')], files: [] }],
    ['external id that is not a Yunxiao link', { tasks: [task('T1', 'P1', { external_id: 'local-task-of-another-project' })], files: [] }],
    ['duplicate external id', { tasks: [task('T1', 'P1', { external_id: 'yunxiao:1' }), task('T2', 'P2', { external_id: 'yunxiao:1' })], files: [] }],
    ['file without an owning task', { files: [file('F1', 'nobody')] }],
    ['file path not derived from its id', { files: [file('F1', 'T1', { path: 'files/../../etc/passwd' })] }],
    ['unsafe file id', { files: [file('../F1', 'T1', { path: 'files/../F1.png' })] }],
    ['invalid status', { tasks: [task('T1', 'P1', { status: 'archived' })], files: [] }],
    ['negative file size', { files: [file('F1', 'T1', { size: -1 })] }],
    ['no projects', { projects: [] }],
  ])('rejects %s', (_name, change) => {
    expect(() => parseRestoreManifest(v2(change))).toThrow(/备份内容无效/);
  });
});

describe('restore plan', () => {
  const manifest = parseRestoreManifest(v2());
  const none = new Map<string, RestoreConflicts>();

  it('overwrites existing projects by id and creates missing ones with their original names', () => {
    const plan = planRestore(manifest, [{ id: 'P1', name: 'Alpha renamed' }], none);
    expect(plan).toEqual([
      { id: 'P1', name: 'Alpha', finalName: 'Alpha', action: 'overwrite', tasks: 2, files: 1 },
      { id: 'P2', name: 'Beta', finalName: 'Beta', action: 'create', tasks: 1, files: 1 },
    ]);
  });

  it('renames a restored project whose name belongs to another project', () => {
    const plan = planRestore(manifest, [{ id: 'X1', name: 'Alpha' }, { id: 'X2', name: 'Alpha（恢复）' }, { id: 'P2', name: 'Beta' }], none);
    expect(plan.map(item => [item.id, item.action, item.finalName])).toEqual([['P1', 'create', 'Alpha（恢复 2）'], ['P2', 'overwrite', 'Beta']]);
  });

  it('frees the names of projects that are being overwritten', () => {
    const plan = planRestore(manifest, [{ id: 'P1', name: 'Beta' }], none);
    expect(plan.map(item => item.finalName)).toEqual(['Alpha', 'Beta']);
  });

  it('keeps the names of unselected projects occupied', () => {
    const plan = planRestore(manifest, [{ id: 'P1', name: 'Beta' }], none, ['P2']);
    expect(plan.find(item => item.id === 'P2')?.finalName).toBe('Beta（恢复）');
  });

  it('blocks a project whose tasks, Yunxiao links or files belong elsewhere', () => {
    const conflicts = new Map<string, RestoreConflicts>([['P2', { taskIds: ['T3'], externalIds: ['yunxiao:9'], fileIds: ['F2'] }]]);
    const [first, second] = planRestore(manifest, [], conflicts);
    expect(first!.blocked).toBeUndefined();
    expect(second!.blocked).toBe('无法恢复：1 个任务已属于其他项目；1 个云效任务已在其他项目中；1 个附件已属于其他任务');
  });

  it('keeps restored names within the 100-character project name limit', () => {
    const long = 'n'.repeat(100);
    const plan = planRestore(parseRestoreManifest(v2({ projects: [project('P1', long), project('P2', 'Beta')] })), [{ id: 'X', name: long }], none);
    expect(plan[0]!.finalName).toHaveLength(100);
    expect(plan[0]!.finalName.endsWith('（恢复）')).toBe(true);
  });
});
