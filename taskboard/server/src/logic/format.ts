import { STATUSES, type Status, type Task, type TaskTree } from './types.js';

/** 备注摘要：只取首个有内容的行，够 AI 判断这条任务讲什么。 */
export function notePreview(note: string, max = 60): string {
  const line = note.split('\n').map(l => l.replace(/^[#>\-*\s]+/, '').trim()).find(Boolean) ?? '';
  return line.length > max ? `${line.slice(0, max)}…` : line;
}

const mark: Record<Status, string> = { todo: '[ ]', doing: '[~]', done: '[x]' };
const line = (t: Task, withPriority: boolean) => {
  const preview = notePreview(t.note);
  return `${mark[t.status]} ${t.id}${withPriority ? ` [${t.priority}]` : ''} ${t.title}${preview ? ` — ${preview}` : ''}`;
};

/** 把任务树渲染成 AI 易读的 markdown 大纲。 */
export function formatTasksForAI(project: string, tree: TaskTree[]): string {
  const out = [`# ${project}`];
  if (tree.length === 0) out.push('(no tasks)');
  for (const status of STATUSES) {
    const group = tree.filter(t => t.status === status);
    out.push(`## ${status} (${group.length})`);
    for (const t of group) {
      const done = t.children.filter(c => c.status === 'done').length;
      const progress = t.children.length ? ` (${done}/${t.children.length})` : '';
      out.push(`- ${line(t, true)}${progress}`);
      for (const c of t.children) out.push(`  - ${line(c, false)}`);
    }
  }
  return out.join('\n');
}

/**
 * 截断提示：`list_tasks` 只列了前 N 条顶层任务时，把「还剩多少、怎么拿」明确写出来。
 * 子任务不计入 `shown`——只有顶层任务占行，父任务下面的子任务跟着父任务一起出现。
 */
export function moreHint(shown: number, total: number, project: string): string {
  const rest = total - shown;
  return rest <= 0
    ? ''
    : `\n… ${rest} more top-level task(s) in "${project}". Narrow it down with \`status\`, \`priority\` or \`top_level_only\`, or raise \`limit\`.`;
}

/**
 * `list_tasks` 拿到一个不存在的项目名时的回话。只读动作不该有副作用，所以不建项目，
 * 而是把现有的名字摆出来——项目刚被改名时，AI 手里的旧名字就靠这句自己纠正过来。
 */
export function noProjectHint(asked: string, existing: string[]): string {
  return existing.length === 0
    ? `There is no project named "${asked}" — the board has no projects yet. \`create_tasks\` starts one.`
    : `There is no project named "${asked}". The board has: ${existing.map(n => `"${n}"`).join(', ')}. Use one of those, or \`create_tasks\` to start "${asked}".`;
}

/**
 * 跨项目检索结果：每条都带项目名（也许正是要找的东西），子任务带 `↳` 与父任务标题。
 * 按项目分组，组内保持入参顺序（已经在 store 层按「进行中 → 待办 → 完成、更新时间倒序」排好）。
 */
export function formatSearchForAI(items: Array<{ project: string; task: Task; parent: Task | null }>): string {
  if (items.length === 0) return '(no matches)';
  const out: string[] = [];
  let current = '';
  for (const { project, task, parent } of items) {
    if (project !== current) { current = project; out.push(`## ${project}`); }
    const bullet = parent ? '- ↳ ' : '- ';
    const parentRef = parent ? ` ← ${parent.title}` : '';
    out.push(`${bullet}${line(task, true)}${parentRef}`);
  }
  return out.join('\n');
}
