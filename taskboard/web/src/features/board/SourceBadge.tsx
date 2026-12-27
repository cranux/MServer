import type { Task } from '../../api/types';

/** 来源徽标：云效导入 > AI 创建 > 人（不显示）。 */
export function SourceBadge({ task }: { task: Task }) {
  if (task.external_id?.startsWith('yunxiao:')) {
    return <span title={`云效 · ${task.external_id.slice(8)}`} className="rounded-full bg-doing-soft px-1.5 text-[10.5px] font-semibold leading-[18px] text-doing">云效</span>;
  }
  if (task.source === 'ai') {
    return <span title="AI 创建" className="rounded-full bg-accent-soft px-1.5 text-[10.5px] font-semibold leading-[18px] text-accent">AI</span>;
  }
  return null;
}
