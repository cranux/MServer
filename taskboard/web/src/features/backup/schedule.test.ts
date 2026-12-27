import { describe, expect, it } from 'vitest';
import { scheduleTimes } from './schedule';

describe('scheduleTimes', () => {
  it('offers every half hour of the day', () => {
    const times = scheduleTimes('03:00');
    expect(times).toHaveLength(48);
    expect(times.slice(0, 3)).toEqual(['00:00', '00:30', '01:00']);
    expect(times.at(-1)).toBe('23:30');
  });

  it('keeps a saved time that is not on the half hour, in order', () => {
    const times = scheduleTimes('03:15');
    expect(times).toHaveLength(49);
    expect(times.slice(6, 9)).toEqual(['03:00', '03:15', '03:30']);
  });
});
