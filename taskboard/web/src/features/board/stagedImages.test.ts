import { describe, expect, it } from 'vitest';
import { stagedIn, withoutImages } from './stagedImages';

const A = 'blob:http://localhost:5173/0f1e-aa';
const B = 'blob:http://localhost:5173/9c2d-bb';
const file = (name: string) => new File(['x'], name, { type: 'image/png' });

describe('stagedIn', () => {
  it('只留备注里还在用的暂存图', () => {
    const a = file('a.png');
    expect(stagedIn(`说明\n\n![a.png](${A})`, new Map([[A, a], [B, file('b.png')]]))).toEqual([[A, a]]);
  });
});

describe('withoutImages', () => {
  it('去掉指定地址的图片，别的内容和图片不动', () => {
    expect(withoutImages(`前 ![a.png](${A}) 中 ![b.png](${B}) 后`, [A])).toBe(`前  中 ![b.png](${B}) 后`);
  });

  it('alt 里有转义的方括号、带 title、出现多次都能去掉', () => {
    expect(withoutImages(`![a \\[1\\].png](${A})|![x](${A} "t")`, [A])).toBe('|');
  });

  it('地址里的正则字符按字面匹配', () => {
    expect(withoutImages(`![x](${A})`, ['blob:http://localhost:5173/0f1e.aa'])).toBe(`![x](${A})`);
  });
});
