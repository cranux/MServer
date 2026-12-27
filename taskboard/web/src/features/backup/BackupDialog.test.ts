import { describe, expect, it, vi } from 'vitest';
import type { BackupPublicConfig } from '../../api/types';

vi.mock('../board/useBoard', () => ({ useBoardContext: vi.fn() }));

import { backupConfigInput, createBackupForm, dropboxConnected, switchBackupProvider } from './BackupDialog';
import * as backupDialog from './BackupDialog';
import { backupReturn } from './backupReturn';

const saved: BackupPublicConfig = {
  instanceId: 'instance-1', provider: 'webdav', url: 'https://cloud.example/dav/',
  username: 'alice', appKey: '', directory: 'TaskBoard', projectIds: ['project-a'],
  enabled: true, time: '03:00', hasPassword: true, hasRefreshToken: false,
};
const savedDropbox: BackupPublicConfig = { ...saved, provider: 'dropbox', url: '', username: '', appKey: 'app-a', hasPassword: false, hasRefreshToken: true };

describe('backup form credential boundaries', () => {
  it('starts with the selected project and a daily local time', () => {
    const form = createBackupForm(null, 'project-b');
    expect(form).toMatchObject({ projectIds: ['project-b'], time: '03:00', directory: 'TaskBoard' });
    expect(form.password).toBe('');
  });

  it('sends all selected projects in one request while retaining saved credentials', () => {
    const form = createBackupForm(saved, 'project-c');
    const input = backupConfigInput({ ...form, projectIds: ['project-a', 'project-b'] });
    expect(input.projectIds).toEqual(['project-a', 'project-b']);
    expect(input).not.toHaveProperty('projectId');
    expect(input).not.toHaveProperty('password');
  });

  it('preserves a saved project combination when the current board has another project', () => {
    const form = createBackupForm({ ...saved, projectIds: ['project-a', 'project-b'] }, 'project-c');
    expect(form.projectIds).toEqual(['project-a', 'project-b']);
  });

  it('keeps the selected combination as a fallback after saving', () => {
    expect(createBackupForm(null, ['project-a', 'project-b']).projectIds).toEqual(['project-a', 'project-b']);
    expect(createBackupForm(null, '').projectIds).toEqual([]);
  });

  it('omits an unchanged saved credential but sends a replacement', () => {
    const form = createBackupForm(saved, 'project-b');
    expect(backupConfigInput(form)).not.toHaveProperty('password');
    expect(backupConfigInput({ ...form, password: 'new-password' }).password).toBe('new-password');
  });

  it('requires new credentials for another WebDAV endpoint or account', () => {
    const form = createBackupForm(saved, 'project-b');
    expect(backupConfigInput({ ...form, url: 'https://other.example/dav/' }).password).toBe('');
    expect(backupConfigInput({ ...form, username: 'bob' }).password).toBe('');
    expect(backupConfigInput({ ...form, directory: 'AnotherFolder' })).not.toHaveProperty('password');
  });

  it('clears secrets and saved flags on every provider switch, including switching back', () => {
    const form = { ...createBackupForm(saved, 'project-b'), password: 'typed-password' };
    const dropbox = switchBackupProvider(form, 'dropbox');
    expect(dropbox).toMatchObject({ password: '', appKey: '', saved: null });
    expect(backupConfigInput(switchBackupProvider(dropbox, 'webdav')).password).toBe('');
  });

  it('never sends a password or any token for Dropbox', () => {
    const form = { ...createBackupForm(savedDropbox, 'project-b'), appKey: ' app-a ', password: 'stale' };
    expect(backupConfigInput(form)).toEqual({
      provider: 'dropbox', url: '', username: '', appKey: 'app-a', directory: 'TaskBoard', projectIds: ['project-a'], enabled: true, time: '03:00',
    });
  });
});

describe('Dropbox connection state', () => {
  it('is connected only with a saved long-lived authorization for the same App key', () => {
    const form = createBackupForm(savedDropbox, 'project-b');
    expect(dropboxConnected(form)).toBe(true);
    expect(dropboxConnected({ ...form, appKey: ' app-a ' })).toBe(true);
    expect(dropboxConnected({ ...form, appKey: 'app-b' })).toBe(false);
    expect(dropboxConnected(createBackupForm({ ...savedDropbox, hasRefreshToken: false }, 'project-b'))).toBe(false);
    expect(dropboxConnected(switchBackupProvider(createBackupForm(saved, 'project-b'), 'dropbox'))).toBe(false);
  });

  it('can connect with no project while daily backup is off, so a new computer can restore', () => {
    const form = { ...switchBackupProvider(createBackupForm(null, ''), 'dropbox'), appKey: 'app-a' };
    expect(backupDialog.canConnectDropbox?.(form, [])).toBe(true);
    expect(backupDialog.canConnectDropbox?.({ ...form, enabled: true }, [])).toBe(false);
    expect(backupDialog.canConnectDropbox?.({ ...form, appKey: ' ' }, [])).toBe(false);
  });
});

describe('returning from Dropbox', () => {
  it('maps only the fixed callback outcomes to messages', () => {
    expect(backupReturn('dropbox-connected')).toMatchObject({ tone: 'success' });
    for (const outcome of ['dropbox-denied', 'dropbox-expired', 'dropbox-failed']) expect(backupReturn(outcome)).toMatchObject({ tone: 'error' });
    for (const value of [null, '', 'dropbox-other', '__proto__', 'toString']) expect(backupReturn(value)).toBeNull();
  });
});

describe('backup project selection validation', () => {
  const projects = [{ id: 'project-a' }, { id: 'project-b' }];

  it('blocks running an empty selection, and saving it while daily backup is on', () => {
    const form = createBackupForm(null, '');
    expect(backupDialog.backupProjectSelection?.({ ...form, enabled: true }, projects)).toMatchObject({ canSave: false, canRun: false, missingIds: [] });
  });

  it('allows saving only the cloud connection when daily backup is off (to restore on a new computer)', () => {
    const form = { ...createBackupForm(null, ''), enabled: false };
    expect(backupDialog.backupProjectSelection?.(form, [])).toMatchObject({ canSave: true, canRun: false });
  });

  it('allows a combination only when all selected projects exist', () => {
    const form = createBackupForm({ ...saved, projectIds: ['project-a', 'project-b'] }, 'project-c');
    expect(backupDialog.backupProjectSelection?.(form, projects)).toMatchObject({ canSave: true, canRun: true, missingIds: [] });
    expect(backupDialog.backupProjectSelection?.(form, [{ id: 'project-a' }])).toMatchObject({ canSave: false, canRun: false, missingIds: ['project-b'] });
  });

  it('allows disabling the same saved combination even after a project was deleted', () => {
    const form = { ...createBackupForm({ ...saved, projectIds: ['project-a', 'deleted'] }, 'project-b'), enabled: false, projectIds: ['deleted', 'project-a'] };
    expect(backupDialog.backupProjectSelection?.(form, projects)).toMatchObject({ canSave: true, canRun: false, missingIds: ['deleted'] });
  });

  it('rejects a missing project in a new or changed disabled combination', () => {
    const form = { ...createBackupForm(saved, 'project-b'), enabled: false, projectIds: ['project-a', 'deleted'] };
    expect(backupDialog.backupProjectSelection?.(form, projects)).toMatchObject({ canSave: false, canRun: false, missingIds: ['deleted'] });
    expect(backupDialog.backupProjectSelection?.({ ...form, saved: null }, projects)).toMatchObject({ canSave: false, canRun: false });
  });
});
