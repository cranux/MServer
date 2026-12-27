import { describe, expect, it } from 'vitest';
import { followRemote } from './draft';

describe('followRemote', () => {
  it('草稿没动过：直接换成新库值，不提示冲突', () => {
    expect(followRemote('旧', '旧', 'AI 改的')).toEqual({ draft: 'AI 改的', conflict: null });
  });

  it('草稿改过且和新库值不同：保留草稿，新库值挂起等人选', () => {
    expect(followRemote('我在打的字', '旧', 'AI 改的')).toEqual({ draft: '我在打的字', conflict: 'AI 改的' });
  });

  it('新库值就是草稿（本地保存落地了）：没有冲突', () => {
    expect(followRemote('我在打的字', '旧', '我在打的字')).toEqual({ draft: '我在打的字', conflict: null });
  });
});
