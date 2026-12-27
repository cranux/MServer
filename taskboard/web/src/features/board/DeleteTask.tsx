import { Trash2 } from 'lucide-react';
import { useState } from 'react';
import type { TaskTree } from '../../api/types';
import { Button } from '../../components/ui/Button';
import { useBoardContext } from './useBoard';

/** 删除任务：先问一句再动手。检视面板页脚与子任务弹层页脚共用这一份措辞。 */
export function DeleteTask({ task, onDone }: { task: TaskTree; onDone: () => void }) {
  const { removeTask } = useBoardContext();
  const [confirm, setConfirm] = useState(false);
  const child = task.parent_id !== null;

  if (!confirm) {
    return (
      <Button size="sm" variant="ghost" className="text-ink-3 hover:bg-danger/10 hover:text-danger" onClick={() => setConfirm(true)}>
        <Trash2 size={13} />{child ? '删除子任务' : '删除任务'}
      </Button>
    );
  }
  return (
    <div className="flex items-center gap-2 text-[12.5px] text-ink-2">
      <span>{task.children.length > 0 ? `连同 ${task.children.length} 个子任务一起删除？` : child ? '删除这个子任务？' : '确定删除这个任务？'}</span>
      <Button size="sm" onClick={() => setConfirm(false)}>取消</Button>
      <Button size="sm" variant="danger" onClick={async () => { await removeTask(task.id); onDone(); }}>确认删除</Button>
    </div>
  );
}
