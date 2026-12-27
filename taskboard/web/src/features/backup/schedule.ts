const pad = (n: number) => String(n).padStart(2, '0');

/** 每日备份可选的时间：每半小时一档；已保存的非整档时间（如 03:15）也保留在列表里。 */
export function scheduleTimes(current: string): string[] {
  const times = Array.from({ length: 48 }, (_, i) => `${pad(Math.floor(i / 2))}:${i % 2 ? '30' : '00'}`);
  return times.includes(current) ? times : [...times, current].sort();
}
