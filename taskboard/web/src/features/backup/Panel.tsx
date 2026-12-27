import type { ReactNode } from 'react';
import { cn } from '../../lib/cn';

/** 备份对话框右栏的三段：标题、可滚动内容、固定底栏。备份设置与恢复共用。
 *  宽屏只滚中间一段；窄屏整栏一起滚（标题跟着滚走），底栏 sticky 贴底。 */
export function PanelHeader({ title, description }: { title: string; description?: ReactNode }) {
  return (
    <header className="shrink-0 px-5 pb-3 pt-4 md:px-6 md:pb-4 md:pr-14 md:pt-5">
      <h2 className="text-[16px] font-bold tracking-tight text-ink">{title}</h2>
      {description && <p className="mt-1 text-[12.5px] leading-relaxed text-ink-3">{description}</p>}
    </header>
  );
}

export function PanelBody({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn('flex-1 space-y-6 px-5 pb-5 pt-1 md:min-h-0 md:overflow-y-auto md:overscroll-contain md:px-6 md:pb-6', className)}>{children}</div>;
}

export function PanelFooter({ children, className }: { children: ReactNode; className?: string }) {
  return <footer className={cn('sticky bottom-0 z-10 flex shrink-0 flex-col gap-3 border-t border-line bg-[color-mix(in_oklab,var(--bg)_50%,var(--card))] px-5 py-3.5 sm:flex-row sm:items-center md:px-6', className)}>{children}</footer>;
}

/** 表单分组：小标题 + 右侧附注 + 内容。 */
export function Section({ title, aside, children, labelId }: { title: string; aside?: ReactNode; children: ReactNode; labelId?: string }) {
  return (
    <section className="space-y-3">
      <div className="flex items-baseline justify-between gap-3">
        <h3 id={labelId} className="text-[13px] font-semibold text-ink">{title}</h3>
        {aside && <div className="text-[12px] text-ink-3">{aside}</div>}
      </div>
      {children}
    </section>
  );
}

/** 输入项：标签 + 控件 + 可选说明。 */
export function Field({ label, id, hint, children }: { label: string; id: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="min-w-0 space-y-1.5">
      <label htmlFor={id} className="block text-[12px] font-medium text-ink-2">{label}</label>
      {children}
      {hint && <p id={`${id}-hint`} className="text-[11.5px] leading-relaxed text-ink-3">{hint}</p>}
    </div>
  );
}
