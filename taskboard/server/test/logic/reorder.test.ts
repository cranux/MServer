import { describe, expect, it } from 'vitest';
import { reorder } from '../../src/logic/reorder.js';
describe('reorder', () => {
  const ids = ['a', 'b', 'c', 'd'];
  it('moves to end when beforeId null', () => expect(reorder(ids, 'a', null)).toEqual(['b', 'c', 'd', 'a']));
  it('inserts before target', () => expect(reorder(ids, 'd', 'b')).toEqual(['a', 'd', 'b', 'c']));
  it('moving before itself is a no-op', () => expect(reorder(ids, 'b', 'b')).toEqual(ids));
  it('appends new id not yet in list', () => expect(reorder(ids, 'z', 'a')).toEqual(['z', 'a', 'b', 'c', 'd']));
  it('unknown beforeId appends to end', () => expect(reorder(ids, 'a', 'nope')).toEqual(['b', 'c', 'd', 'a']));
});
