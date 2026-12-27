import { describe, expect, it } from 'vitest';
import { coalesce } from './coalesce';

/** 一个手动放行的刷新：记录被调了几次、最多同时跑了几个 */
function gatedRefresh() {
  const gates: Array<() => void> = [];
  const stats = { calls: 0, active: 0, maxActive: 0 };
  const refresh = coalesce(async () => {
    stats.calls++; stats.active++; stats.maxActive = Math.max(stats.maxActive, stats.active);
    await new Promise<void>(open => gates.push(open));
    stats.active--;
  });
  const release = async () => { gates.shift()!(); await new Promise(r => setTimeout(r, 0)); };
  return { refresh, release, stats };
}

describe('coalesce', () => {
  it('空闲时一叫就跑', () => {
    const { refresh, stats } = gatedRefresh();
    refresh();
    expect(stats.calls).toBe(1);
  });

  it('跑着时再叫多少次，结束后都只补跑一次，且同时只有一个在跑', async () => {
    const { refresh, release, stats } = gatedRefresh();
    for (let i = 0; i < 100; i++) refresh();
    expect(stats.calls).toBe(1);
    await release();
    expect(stats.calls).toBe(2);
    await release();
    expect(stats.calls).toBe(2);
    expect(stats.maxActive).toBe(1);
  });

  it('补跑那次跑着时又被叫，再补一次：最后一次调用之后一定有一次完整的运行', async () => {
    const { refresh, release, stats } = gatedRefresh();
    refresh(); refresh();
    await release();
    refresh();
    await release();
    expect(stats.calls).toBe(3);
    await release();
    expect(stats.calls).toBe(3);
  });
});
