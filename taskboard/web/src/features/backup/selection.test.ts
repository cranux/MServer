import { describe, expect, it } from 'vitest';
import { checkState, selectionSummary } from './selection';

describe('checkState', () => {
  it('summarises a partial selection for a select-all control', () => {
    expect(checkState(0, 3)).toBe(false);
    expect(checkState(1, 3)).toBe('indeterminate');
    expect(checkState(3, 3)).toBe(true);
    expect(checkState(0, 0)).toBe(false);
  });
});

describe('selectionSummary', () => {
  it('is empty when nothing is selected, so the placeholder shows', () => {
    expect(selectionSummary([], 3)).toBe('');
  });

  it('names one or two projects', () => {
    expect(selectionSummary(['官网改版'], 3)).toBe('官网改版');
    expect(selectionSummary(['官网改版', '移动端 App'], 3)).toBe('官网改版、移动端 App');
  });

  it('shortens three or more to the first name and a count', () => {
    expect(selectionSummary(['官网改版', '移动端 App', '数据平台'], 4)).toBe('官网改版 等 3 个项目');
  });

  it('says all projects when every existing project is chosen', () => {
    expect(selectionSummary(['官网改版', '移动端 App', '数据平台'], 3)).toBe('全部项目（3 个）');
    expect(selectionSummary(['官网改版'], 1)).toBe('官网改版');
  });
});
