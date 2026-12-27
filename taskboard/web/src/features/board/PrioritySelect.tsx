import type { Priority } from '../../api/types';
import { cn } from '../../lib/cn';
import { PRIORITY_BAR, PRIORITY_LABEL } from './glyph';

const ORDER: Priority[] = ['high', 'medium', 'low'];

/** 三段优先级选择。 */
export function PrioritySelect({ value, onChange }: { value: Priority; onChange: (p: Priority) => void }) {
  return (
    <div role="radiogroup" aria-label="优先级" className="track inline-flex h-8 items-center rounded-full p-0.5">
      {ORDER.map(p => (
        <button
          key={p} type="button" role="radio" aria-checked={value === p}
          onClick={() => onChange(p)}
          className={cn('inline-flex h-7 items-center gap-1.5 rounded-full px-2.5 text-[12.5px] font-medium transition-colors', value === p ? 'thumb text-ink' : 'text-ink-3 hover:text-ink-2')}
        >
          <span className={cn('size-1.5 rounded-full', PRIORITY_BAR[p])} />{PRIORITY_LABEL[p]}
        </button>
      ))}
    </div>
  );
}
