import { ArrowLeft, ChevronRight, CircleCheck, CloudDownload, CloudOff, FileLock2, FolderOpen, Inbox, RefreshCw, Settings2, Upload } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import type { BackupStatus, RestorePreview, RestoreResult } from '../../api/types';
import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Notice } from '../../components/ui/Notice';
import { cn } from '../../lib/cn';
import { useBoardContext } from '../board/useBoard';
import { PanelBody, PanelFooter, PanelHeader } from './Panel';
import { defaultRestoreSelection, formatBackupTime, planBadge, restoreSummary } from './restore';
import { checkState } from './selection';
import type { RemoteBackups } from './useRemoteBackups';

const errorMessage = (e: unknown) => e instanceof Error ? e.message : String(e);
const TONES = { new: 'border-done/30 bg-done/[0.08] text-done', warn: 'border-doing/40 bg-doing/10 text-doing', blocked: 'border-danger/40 bg-danger/10 text-danger' } as const;

function Tag({ children, className }: { children: string; className?: string }) {
  return <span className={cn('inline-flex h-5 items-center whitespace-nowrap rounded-md border px-1.5 text-[11px] font-medium leading-none', className ?? 'border-line text-ink-3')}>{children}</span>;
}

/** 恢复：选云盘备份或上传文件 → 预览勾选项目 → 确认后服务端整体替换。 */
export function RestorePanel({ status, remote, onConfigure }: { status: BackupStatus | null; remote: RemoteBackups; onConfigure: () => void }) {
  const { prepareRemoteRestore, prepareUploadRestore, applyRestore, discardRestore } = useBoardContext();
  const [busy, setBusy] = useState<string | null>(null);
  const [preview, setPreview] = useState<RestorePreview | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<RestoreResult | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const session = useRef<string | null>(null);
  const id = useId();
  const configured = !!status?.config;
  const timeZone = status?.timeZone ?? Intl.DateTimeFormat().resolvedOptions().timeZone;

  const { list, error: listError, refreshing, load: loadRemembered, refresh: readCloud } = remote;
  const backups = list?.backups;
  const lastRunAt = status?.lastRun?.finishedAt;
  // 只取服务端记住的列表（备份完会更新），从不自动读云盘；读云盘只走刷新按钮。
  useEffect(() => { if (configured) void loadRemembered(); }, [configured, lastRunAt, loadRemembered]);
  // 关闭对话框或切走时放弃未完成的预览，服务端立即删掉解密出的临时文件。
  useEffect(() => () => { if (session.current) discardRestore(session.current); }, [discardRestore]);

  const open = async (key: string, prepare: () => Promise<RestorePreview>) => {
    if (busy) return;
    setBusy(key); setError(null); setDone(null);
    try {
      const next = await prepare();
      session.current = next.session;
      setPreview(next); setSelected(defaultRestoreSelection(next.projects));
    } catch (e) { setError(errorMessage(e)); }
    finally { setBusy(null); }
  };
  const back = () => {
    if (session.current) discardRestore(session.current);
    session.current = null; setPreview(null); setError(null);
  };
  const apply = async () => {
    if (!preview || busy) return;
    setBusy('apply'); setError(null);
    try {
      const result = await applyRestore(preview.session, selected);
      session.current = null; setPreview(null); setDone(result);
    } catch (e) { setError(errorMessage(e)); }
    finally { setBusy(null); }
  };

  if (done) {
    return (
      <>
        <PanelHeader title="恢复完成" />
        <PanelBody className="flex flex-col items-center justify-center pt-0 text-center">
          <span className="grid size-12 place-items-center rounded-full bg-done/15 text-done ring-1 ring-done/25 animate-check"><CircleCheck size={22} /></span>
          <div className="space-y-1" role="status">
            <p className="text-[15px] font-semibold text-ink">已恢复 {done.projects.length} 个项目</p>
            <p className="max-w-sm break-words text-[12.5px] leading-relaxed text-ink-2">{done.projects.map(p => `「${p.name}」`).join('、')}，看板已更新。</p>
          </div>
          <Button type="button" icon={<ArrowLeft size={14} />} onClick={() => setDone(null)}>返回备份列表</Button>
        </PanelBody>
      </>
    );
  }

  if (preview) {
    const summary = restoreSummary(preview.projects, selected);
    const selectable = preview.projects.filter(item => !item.blocked).map(item => item.id);
    return (
      <>
        <PanelHeader title="预览备份" description={<>备份于 <span className="tabular-nums text-ink-2">{formatBackupTime(preview.createdAt, timeZone, true)}</span> · {preview.encrypted ? '已用本机备份密码解密' : '未加密的旧备份'} · 预览 30 分钟内有效</>} />
        <PanelBody className="space-y-4">
          <Button type="button" variant="ghost" size="sm" className="-ml-2" icon={<ArrowLeft size={14} />} onClick={back} disabled={busy === 'apply'}>返回备份列表</Button>
          <fieldset disabled={busy === 'apply'} className="min-w-0">
            <legend className="sr-only">选择要恢复的项目</legend>
            <div className="field overflow-hidden rounded-xl border border-line">
              <label className="flex h-10 cursor-pointer items-center gap-2.5 border-b border-line px-3 text-[12.5px] font-medium text-ink-2 hover:text-ink">
                <Checkbox checked={checkState(selected.length, selectable.length)} disabled={!selectable.length} onCheckedChange={all => setSelected(all ? selectable : [])} aria-label="全选可恢复的项目" />
                全部可恢复的项目
                <span className="ml-auto font-mono text-[11px] font-normal tabular-nums text-ink-3">{selected.length}/{selectable.length}</span>
              </label>
              <div className="max-h-80 space-y-px overflow-y-auto overscroll-contain p-1">
                {preview.projects.map(item => {
                  const badge = planBadge(item);
                  return (
                    <label key={item.id} className={cn('flex min-h-11 gap-2.5 rounded-lg px-2 py-2 transition-colors duration-100', item.blocked ? 'cursor-not-allowed' : 'cursor-pointer hover:bg-line')}>
                      <Checkbox disabled={!!item.blocked} checked={!item.blocked && selected.includes(item.id)} aria-describedby={`${id}-${item.id}`} className="mt-0.5"
                        onCheckedChange={checked => setSelected(current => checked ? [...new Set([...current, item.id])] : current.filter(value => value !== item.id))} />
                      <span className="min-w-0 flex-1 space-y-1">
                        <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                          <span className={cn('min-w-0 break-words text-[13px] font-medium', item.blocked ? 'text-ink-3' : 'text-ink')}>{item.name}</span>
                          <Tag className={TONES[badge.tone]}>{badge.text}</Tag>
                        </span>
                        <span id={`${id}-${item.id}`} className="block text-[11.5px] tabular-nums text-ink-3">
                          {item.tasks} 个任务 · {item.files} 个附件
                          {item.blocked && <span className="mt-0.5 block text-danger">{item.blocked}</span>}
                        </span>
                      </span>
                    </label>
                  );
                })}
              </div>
            </div>
          </fieldset>
          {summary.warning && <Notice tone="warn">{summary.warning}</Notice>}
        </PanelBody>
        <PanelFooter>
          <div className="min-w-0 flex-1 text-[12px]">
            {error ? <p role="alert" className="line-clamp-2 break-words text-danger" title={error}>{error}</p> : <p className="text-ink-3">确认后才会写入看板。</p>}
          </div>
          <div className="grid shrink-0 grid-cols-2 gap-2 sm:flex">
            <Button type="button" onClick={back} disabled={busy === 'apply'}>取消</Button>
            <Button type="button" variant="primary" loading={busy === 'apply'} disabled={!summary.count || busy !== null} onClick={() => void apply()}>
              {busy === 'apply' ? '正在恢复…' : summary.label}
            </Button>
          </div>
        </PanelFooter>
      </>
    );
  }

  const uploadButton = <Button type="button" size="sm" icon={<Upload size={14} />} loading={busy === 'upload'} disabled={busy !== null} onClick={() => fileInput.current?.click()}>上传备份文件</Button>;

  return (
    <>
      <PanelHeader title="从备份恢复" description="选一份备份先预览里面的项目，确认后才写入看板。" />
      <PanelBody className="space-y-4">
        <input ref={fileInput} type="file" accept=".tbbak,.zip" className="hidden" onChange={event => {
          const file = event.target.files?.[0];
          event.target.value = '';
          if (file) void open('upload', () => prepareUploadRestore(file));
        }} />
        {configured && (
          <div className="flex flex-wrap items-center gap-2">
            <p className="flex min-w-0 flex-1 items-center gap-1.5 text-[12px] text-ink-3">
              <FolderOpen size={13} className="shrink-0" /><span className="truncate">云盘目录 <span className="text-ink-2">{status?.config?.directory}</span></span>
            </p>
            <Button type="button" variant="ghost" size="icon" onClick={() => void readCloud()} disabled={refreshing || busy !== null} aria-label="从云盘重新读取列表" title="从云盘重新读取列表">
              <RefreshCw size={14} className={cn(refreshing && 'animate-spin')} />
            </Button>
            {uploadButton}
          </div>
        )}

        {configured && listError && backups && <Notice tone="error">{listError}。下面仍是上次读到的列表。</Notice>}

        {!configured ? (
          <div className="flex flex-col items-center gap-3 rounded-xl border border-dashed border-line-strong px-6 py-10 text-center">
            <span className="track grid size-11 place-items-center rounded-full text-ink-3"><CloudOff size={19} /></span>
            <div className="space-y-1">
              <p className="text-[14px] font-semibold text-ink">还没有连接云盘</p>
              <p className="mx-auto max-w-xs text-[12.5px] leading-relaxed text-ink-3">可以直接上传从云盘下载的备份文件；或者先连接云盘，从列表里挑一份。换电脑时不用选项目，只连云盘就行。</p>
            </div>
            <div className="flex flex-wrap justify-center gap-2 pt-1">
              {uploadButton}
              <Button type="button" size="sm" variant="ghost" icon={<Settings2 size={14} />} onClick={onConfigure}>去连接云盘</Button>
            </div>
          </div>
        ) : listError && !backups ? (
          <Notice tone="error" action={<Button type="button" size="sm" disabled={refreshing} onClick={() => void readCloud()}>重试</Button>}>{listError}</Notice>
        ) : !list || (refreshing && !backups) ? (
          <div className="space-y-1.5" role="status" aria-label="读取云盘备份">
            {[0, 1, 2].map(i => <div key={i} className="h-14 animate-pulse rounded-xl bg-line" />)}
          </div>
        ) : !backups ? (
          <div className="flex flex-col items-center gap-3 rounded-xl border border-dashed border-line-strong px-6 py-10 text-center">
            <span className="track grid size-11 place-items-center rounded-full text-ink-3"><CloudDownload size={19} /></span>
            <div className="space-y-1">
              <p className="text-[14px] font-semibold text-ink">还没读取这个云盘目录</p>
              <p className="mx-auto max-w-xs text-[12.5px] leading-relaxed text-ink-3">列表只在你点击时从云盘读取，读过会记住，刷新页面也不会再读。每次备份成功后会自动更新。</p>
            </div>
            <Button type="button" size="sm" variant="primary" icon={<RefreshCw size={14} />} disabled={busy !== null} onClick={() => void readCloud()}>读取云盘备份</Button>
          </div>
        ) : !backups.length ? (
          <div className="flex flex-col items-center gap-2 rounded-xl border border-dashed border-line-strong px-4 py-10 text-center">
            <Inbox size={20} className="text-ink-3" />
            <p className="text-[13px] font-medium text-ink-2">云盘里还没有备份</p>
            <p className="text-[12px] text-ink-3">在「备份设置」里点「立即备份」，或上传从别处下载的备份文件。</p>
          </div>
        ) : (
          <ul className="field divide-y divide-line overflow-hidden rounded-xl border border-line">
            {backups.map(backup => (
              <li key={backup.name} className="flex min-h-14 items-center gap-3 px-3 py-2 transition-colors duration-100 hover:bg-line/60">
                <span className="track grid size-8 shrink-0 place-items-center rounded-lg text-ink-3"><FileLock2 size={15} /></span>
                <div className="min-w-0 flex-1 space-y-1">
                  <p className="text-[13px] font-medium tabular-nums text-ink">{formatBackupTime(backup.createdAt, timeZone, true)}</p>
                  <Tag className={backup.local ? 'border-accent/30 bg-accent-soft text-accent' : undefined}>{backup.local ? '本机' : '其他安装'}</Tag>
                </div>
                <Button type="button" size="sm" loading={busy === backup.name} disabled={busy !== null} onClick={() => void open(backup.name, () => prepareRemoteRestore(backup.name))}>
                  预览<ChevronRight size={14} className="-mr-1 text-ink-3" />
                </Button>
              </li>
            ))}
          </ul>
        )}

        {configured && list?.listedAt && (
          <p className="flex flex-wrap items-center gap-x-1 text-[11.5px] text-ink-3">
            列表读取于 <span className="tabular-nums text-ink-2">{formatBackupTime(list.listedAt, timeZone)}</span> · 点 <RefreshCw size={11} aria-hidden /> 才会重新读取云盘
          </p>
        )}

        {error && <Notice tone="error">{error}</Notice>}
      </PanelBody>
      <PanelFooter>
        <p className="min-w-0 flex-1 text-[11.5px] leading-relaxed text-ink-3">云盘备份用本机 <code className="font-mono text-ink-2">backupPassword</code> 解密；换过密码或换了电脑时，把当时的密码填回 <code className="font-mono text-ink-2">data/config.json</code> 并重启。旧版明文 ZIP 只能下载后上传恢复。</p>
      </PanelFooter>
    </>
  );
}
