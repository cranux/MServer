import type { InputHTMLAttributes } from 'react';
import { cn } from '../../lib/cn';

export function Input({ className, ...props }: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={cn('field h-9 w-full rounded-control border border-line px-3 text-sm text-ink outline-none placeholder:text-ink-3 transition-[border-color,box-shadow] duration-150 hover:border-line-strong focus:border-accent/50 disabled:opacity-50', className)}
      {...props}
    />
  );
}
