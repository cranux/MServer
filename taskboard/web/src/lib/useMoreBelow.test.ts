import { describe, expect, it } from 'vitest';
import { moreBelow } from './useMoreBelow';

describe('moreBelow', () => {
  it('is false when everything fits', () => {
    expect(moreBelow({ scrollTop: 0, clientHeight: 300, scrollHeight: 300 })).toBe(false);
  });

  it('is true while content continues below the visible part', () => {
    expect(moreBelow({ scrollTop: 0, clientHeight: 338, scrollHeight: 593 })).toBe(true);
    expect(moreBelow({ scrollTop: 200, clientHeight: 338, scrollHeight: 593 })).toBe(true);
  });

  it('is false at the end, tolerating sub-pixel rounding', () => {
    expect(moreBelow({ scrollTop: 255, clientHeight: 338, scrollHeight: 593 })).toBe(false);
    expect(moreBelow({ scrollTop: 254.5, clientHeight: 338, scrollHeight: 593 })).toBe(false);
  });
});
