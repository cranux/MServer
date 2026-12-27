import { Check, ChevronRight, Copy, Link2, Unlink } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { Button } from '../../components/ui/Button';
import { Input } from '../../components/ui/Input';
import { cn } from '../../lib/cn';
import { Field } from './Panel';

interface Props {
  id: string; appKey: string; onAppKey: (value: string) => void;
  connected: boolean; canConnect: boolean; connecting: boolean; onConnect: () => void;
  redirectUri: string; guideOpen: boolean; onGuideOpen: (open: boolean) => void;
}

const Code = ({ children }: { children: ReactNode }) => <code className="rounded-[5px] bg-hover px-1 py-px font-mono text-[11px] text-ink-2">{children}</code>;

function Step({ n, children }: { n: number; children: ReactNode }) {
  return (
    <li className="flex gap-3">
      <span className="grid size-5 shrink-0 place-items-center rounded-full bg-accent-soft text-[10.5px] font-bold text-accent">{n}</span>
      <div className="min-w-0 flex-1 space-y-2 pt-px">{children}</div>
    </li>
  );
}

/** Dropbox：填 App key → 跳转授权；首次使用的建应用步骤折叠在下面。 */
export function DropboxConnect({ id, appKey, onAppKey, connected, canConnect, connecting, onConnect, redirectUri, guideOpen, onGuideOpen }: Props) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try { await navigator.clipboard.writeText(redirectUri); setCopied(true); setTimeout(() => setCopied(false), 1200); }
    catch { /* 非安全上下文没有剪贴板权限；地址可直接选中复制 */ }
  };

  return (
    <div className="space-y-3">
      <Field label="App key" id={`${id}-key`} hint="Dropbox 应用的公开标识，不是密钥。不需要 App secret，也不用粘贴 token。">
        <Input id={`${id}-key`} required value={appKey} onChange={event => onAppKey(event.target.value)} autoComplete="off" spellCheck={false} placeholder="在 Dropbox 应用的 Settings 页复制" aria-describedby={`${id}-key-hint`} className="font-mono text-[13px] placeholder:font-sans" />
      </Field>

      <div className={cn('flex flex-wrap items-center gap-x-3 gap-y-2.5 rounded-card border p-3', connected ? 'border-done/30 bg-done/[0.07]' : 'track border-line')} role="status">
        <span className={cn('grid size-8 shrink-0 place-items-center rounded-full', connected ? 'bg-done/15 text-done' : 'bg-line text-ink-3')}>
          {connected ? <Check size={15} /> : <Unlink size={14} />}
        </span>
        <div className="min-w-0 flex-1 basis-44">
          <p className="text-[13px] font-medium text-ink">{connected ? '已连接 Dropbox' : '尚未连接'}</p>
          <p className="text-[11.5px] leading-relaxed text-ink-3">{connected ? '长期授权保存在本机，备份时自动续期，不会过期。' : '跳转 Dropbox 确认授权后自动回到这里，并保存当前设置。'}</p>
        </div>
        <Button type="button" size="sm" variant={connected ? 'outline' : 'primary'} disabled={!canConnect} loading={connecting} icon={<Link2 size={14} />} onClick={onConnect}>
          {connecting ? '正在跳转…' : connected ? '重新连接' : '连接 Dropbox'}
        </Button>
      </div>

      <details open={guideOpen} onToggle={event => onGuideOpen(event.currentTarget.open)} className="group rounded-card border border-line">
        <summary className="flex h-10 list-none items-center gap-2 rounded-card px-3 text-[12.5px] font-medium text-ink-2 transition-colors duration-150 hover:text-ink [&::-webkit-details-marker]:hidden">
          <ChevronRight size={14} className="text-ink-3 transition-transform duration-150 group-open:rotate-90" />
          首次使用：在 Dropbox 创建应用
          <span className="ml-auto text-[11.5px] font-normal text-ink-3">只需一次</span>
        </summary>
        <ol className="space-y-3.5 border-t border-line px-3.5 py-3.5 text-[12px] leading-relaxed text-ink-2">
          <Step n={1}>打开 <a href="https://www.dropbox.com/developers/apps" target="_blank" rel="noreferrer" className="text-accent underline decoration-accent/40 underline-offset-2 hover:decoration-accent">Dropbox App Console</a> → Create app，选择 Scoped access 和 App folder（只能访问自己的应用文件夹）。</Step>
          <Step n={2}>在 Permissions 页勾选 <Code>files.content.write</Code> <Code>files.content.read</Code> <Code>files.metadata.read</Code>，点 Submit。</Step>
          <Step n={3}>
            <p>在 Settings 页 OAuth 2 → Redirect URIs 添加这个地址：</p>
            <div className="field flex min-w-0 items-center gap-1 rounded-control border border-line py-1 pl-2.5 pr-1">
              <code className="min-w-0 flex-1 select-all truncate font-mono text-[11px] text-ink" title={redirectUri}>{redirectUri}</code>
              <Button type="button" variant="ghost" size="icon-sm" onClick={() => void copy()} aria-label="复制回调地址" title="复制">
                {copied ? <Check size={14} className="text-done" /> : <Copy size={14} />}
              </Button>
            </div>
            {redirectUri.startsWith('http://127.0.0.1') && <p className="text-ink-3">若 Dropbox 不接受 127.0.0.1，请改用 http://localhost 加端口打开 TaskBoard 再连接。</p>}
          </Step>
          <Step n={4}>复制同一页的 App key 填到上方，点「连接 Dropbox」。</Step>
        </ol>
      </details>
    </div>
  );
}
