import { useSortable } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import type { TaskTree } from '../../api/types';
import { TaskCard } from './TaskCard';

export function SortableCard({ task, fresh, selected, onOpen }: { task: TaskTree; fresh: boolean; selected: boolean; onOpen: (t: TaskTree) => void }) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({ id: task.id });
  return (
    <TaskCard
      ref={setNodeRef}
      task={task}
      fresh={fresh}
      selected={selected}
      onOpen={onOpen}
      dragging={isDragging}
      style={{ transform: CSS.Translate.toString(transform), transition }}
      className="cursor-grab active:cursor-grabbing"
      {...attributes}
      {...listeners}
    />
  );
}
