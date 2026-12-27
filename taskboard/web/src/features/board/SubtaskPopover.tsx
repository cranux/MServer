import { Popover as P } from 'radix-ui';
import type { ReactNode } from 'react';
import type { Task, TaskTree } from '../../api/types';
import { Label } from '../../components/ui/Label';
import { DeleteTask } from './DeleteTask';
import { TaskFields } from './TaskFields';

/** 子任务的详情：贴着它自己那张卡片 / 那一行开，字段与根任务一模一样。
 *  子任务不进右侧检视面板 —— 面板始终留给根任务。 */
export function SubtaskPopover({ task, parent, open, onClose, children }: { task: Task; parent: TaskTree; open: boolean; onClose: () => void; children: ReactNode }) {
  // 一层到底：子任务自己不会再有子任务
  const self: TaskTree = { ...task, children: [] };
  return (
    <P.Root open={open} onOpenChange={o => !o && onClose()}>
      <P.Anchor asChild>{children}</P.Anchor>
      <P.Portal>
        <P.Content
          side="right" align="start" sideOffset={8} collisionPadding={12} aria-label={task.title}
          className="popover z-50 max-h-[80vh] w-[380px] max-w-[calc(100vw-24px)] overflow-y-auto rounded-[20px] p-4 text-ink outline-none"
        >
          <Label className="mb-4">子任务<span className="min-w-0 truncate normal-case tracking-normal">· 属于 {parent.title}</span></Label>
          <TaskFields task={self} />
          <footer className="mt-5 flex justify-end border-t border-line pt-3">
            <DeleteTask task={self} onDone={onClose} />
          </footer>
        </P.Content>
      </P.Portal>
    </P.Root>
  );
}
