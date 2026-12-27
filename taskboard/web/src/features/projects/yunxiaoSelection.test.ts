import { describe, expect, it } from 'vitest';
import { initialSpaces, toggleSpace } from './yunxiaoSelection';

const available = ['Demo', '促销', '官网'];

describe('initialSpaces', () => {
  it('prefers the projects picked at the last sync, in Yunxiao order', () => {
    expect(initialSpaces(available, ['官网', 'Demo'], ['促销'])).toEqual(['Demo', '官网']);
  });

  it('falls back to the configured projects when nothing was remembered', () => {
    expect(initialSpaces(available, null, ['促销', 'Demo'])).toEqual(['Demo', '促销']);
  });

  it('checks every project when neither a record nor a config exists, matching the old sync-all default', () => {
    expect(initialSpaces(available, null, [])).toEqual(available);
  });

  it('drops names that no longer exist in Yunxiao', () => {
    expect(initialSpaces(available, ['已删除'], [])).toEqual([]);
  });
});

describe('toggleSpace', () => {
  it('adds a project and keeps Yunxiao order', () => {
    expect(toggleSpace(available, ['官网'], 'Demo', true)).toEqual(['Demo', '官网']);
  });

  it('removes a project', () => {
    expect(toggleSpace(available, ['Demo', '官网'], 'Demo', false)).toEqual(['官网']);
  });
});
