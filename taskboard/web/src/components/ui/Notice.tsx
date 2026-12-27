import { CircleAlert, CircleCheck, Info, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '../../lib/cn';

type Tone = 'success' | 'error' | 'warn' | 'info';
const tones: Record<Tone, { box: string; icon: ReactNode }> = {
  success: { box: 'border-done/30 bg-done/[0.08]', icon: <CircleCheck size={15} className="text-done" /> },
  error: { box: 'border-danger/30 bg-danger/[0.08]', icon: <CircleAlert size={15} className="text-danger" /> },
  warn: { box: 'border-doing/35 bg-doing/[0.08]', icon: <TriangleAlert size={15} className="text-doing" /> },
  info: { box: 'track border-line', icon: <Info size={15} className="text-ink-3" /> },
};

/** 一行提示条：成功 / 出错 / 提醒 / 说明。出错用 alert，其余用 status。 */
export function Notice({ tone, children, action, className }: { tone: Tone; children: ReactNode; action?: ReactNode; className?: string }) {
  return (
    <div role={tone === 'error' ? 'alert' : 'status'} className={cn('flex items-start gap-2.5 rounded-card border px-3.5 py-3 text-[12.5px] leading-relaxed text-ink', tones[tone].box, className)}>
      <span className="mt-[2px] shrink-0">{tones[tone].icon}</span>
      <div className="min-w-0 flex-1 break-words">{children}</div>
      {action && <div className="-my-1 shrink-0">{action}</div>}
    </div>
  );
}
