import { Box, Cloud, CloudUpload, FolderOpen, LoaderCircle, Server } from 'lucide-react';
import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import type { BackupConfigInput, BackupProvider, BackupPublicConfig, BackupStatus, Project } from '../../api/types';
import { Avatar } from '../../components/ui/Avatar';
import { Button } from '../../components/ui/Button';
import { Dialog } from '../../components/ui/Dialog';
import { Input } from '../../components/ui/Input';
import { MultiSelect } from '../../components/ui/MultiSelect';
import { Notice } from '../../components/ui/Notice';
import { RadioCards, type RadioCard } from '../../components/ui/RadioCards';
import { Select } from '../../components/ui/Select';
import { Switch } from '../../components/ui/Switch';
import { cn } from '../../lib/cn';
import { useBoardContext } from '../board/useBoard';
import { BackupRail, BackupTopBar, type BackupTab } from './BackupRail';
import { DropboxConnect } from './DropboxConnect';
import { Field, PanelBody, PanelFooter, PanelHeader, Section } from './Panel';
import { RestorePanel } from './RestorePanel';
import { scheduleTimes } from './schedule';
import { useRemoteBackups } from './useRemoteBackups';
import { selectionSummary } from './selection';

const JIANGUOYUN_URL = 'https://dav.jianguoyun.com/dav/';
const SAVED_PLACEHOLDER = '已保存，留空保持';
const PROVIDERS: RadioCard<BackupProvider>[] = [
  { value: 'jianguoyun', label: '坚果云', description: '国内直连，地址已内置', icon: <Cloud size={16} /> },
  { value: 'webdav', label: 'WebDAV', description: '任意 HTTPS WebDAV 服务', icon: <Server size={16} /> },
  { value: 'dropbox', label: 'Dropbox', description: '授权登录，不存密码', icon: <Box size={16} /> },
];

interface BackupForm extends Omit<BackupConfigInput, 'password'> {
  password: string;
  saved: BackupPublicConfig | null;
}

export function createBackupForm(config: BackupPublicConfig | null, defaultProjectIds: string | readonly string[]): BackupForm {
  const fallback = typeof defaultProjectIds === 'string' ? defaultProjectIds ? [defaultProjectIds] : [] : defaultProjectIds;
  return {
    provider: config?.provider ?? 'jianguoyun', url: config?.url ?? JIANGUOYUN_URL,
    username: config?.username ?? '', appKey: config?.appKey ?? '',
    directory: config?.directory ?? 'TaskBoard', projectIds: [...(config?.projectIds ?? fallback)],
    enabled: config?.enabled ?? false, time: config?.time ?? '03:00',
    password: '', saved: config,
  };
}

export function switchBackupProvider(form: BackupForm, provider: BackupProvider): BackupForm {
  return { ...form, provider, url: provider === 'jianguoyun' ? JIANGUOYUN_URL : '', username: '', appKey: '', password: '', saved: null };
}

function retainsPassword(form: BackupForm): boolean {
  const saved = form.saved;
  return form.provider !== 'dropbox' && saved?.provider === form.provider && saved.url === form.url && saved.username === form.username && saved.hasPassword;
}

/** 同一 Dropbox 应用已保存长期授权，服务端会在每次备份时自动续期。 */
export function dropboxConnected(form: BackupForm): boolean {
  const saved = form.saved;
  return form.provider === 'dropbox' && saved?.provider === 'dropbox' && saved.hasRefreshToken && saved.appKey === form.appKey.trim();
}

/** 省略密码代表保留；空字符串明确清除，避免换地址或账户后继续用旧凭据。Dropbox 不提交任何凭据。 */
export function backupConfigInput(form: BackupForm): BackupConfigInput {
  const dropbox = form.provider === 'dropbox';
  const input: BackupConfigInput = {
    provider: form.provider, url: form.provider === 'jianguoyun' ? JIANGUOYUN_URL : dropbox ? '' : form.url.trim(),
    username: dropbox ? '' : form.username.trim(), appKey: dropbox ? form.appKey.trim() : '',
    directory: form.directory.trim(), projectIds: [...form.projectIds], enabled: form.enabled, time: form.time,
  };
  if (!dropbox && (form.password || !retainsPassword(form))) input.password = form.password;
  return input;
}

export function backupProjectSelection(form: Pick<BackupForm, 'projectIds' | 'enabled' | 'saved'>, projects: readonly Pick<Project, 'id'>[] | null) {
  const selectedIds = new Set(form.projectIds);
  const existingIds = new Set(projects?.map(project => project.id));
  const missingIds = [...selectedIds].filter(projectId => !existingIds.has(projectId));
  const savedIds = new Set(form.saved?.projectIds);
  const sameSavedSelection = !!form.saved && selectedIds.size === savedIds.size && [...savedIds].every(projectId => selectedIds.has(projectId));
  const canRun = selectedIds.size > 0 && missingIds.length === 0;
  return {
    missingIds, canRun,
    // 关闭每日备份时可以不选项目，只保存云盘连接：新电脑先连上云盘再恢复。
    canSave: canRun || (!form.enabled && (selectedIds.size === 0 || sameSavedSelection)),
  };
}

/** 连接 Dropbox 会一并保存当前设置，所以沿用保存设置的项目规则，不要求先有项目。 */
export function canConnectDropbox(form: BackupForm, projects: readonly Pick<Project, 'id'>[] | null): boolean {
  return backupProjectSelection(form, projects).canSave && /^[!-~]+$/.test(form.appKey.trim());
}

const errorMessage = (e: unknown) => e instanceof Error ? e.message : String(e);

export function BackupDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const { projects, selected, loadBackup, saveBackup, runBackup, authorizeDropbox, backupReturn, dismissBackupReturn } = useBoardContext();
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const [form, setForm] = useState<BackupForm | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<'saving' | 'running' | 'connecting' | null>(null);
  const [tab, setTab] = useState<BackupTab>('backup');
  const remote = useRemoteBackups();
  const [guideOpen, setGuideOpen] = useState(false);
  const [pollVersion, setPollVersion] = useState(0);
  const openRef = useRef(open);
  const selectedRef = useRef(selected?.id ?? '');
  const submitting = useRef(false);
  const needsHydration = useRef(true);
  const statusRevision = useRef(0);
  const id = useId();
  openRef.current = open;
  selectedRef.current = selected?.id ?? '';

  // 关闭时丢掉草稿和输入的秘密；再次打开从脱敏状态重新初始化。
  useEffect(() => {
    needsHydration.current = true;
    setForm(null); setLoadError(null); setSubmitError(null); setNotice(null);
    setGuideOpen(false);
    setTab('backup');
    if (open) setLoading(true);
    else dismissBackupReturn();
  }, [open, dismissBackupReturn]);

  // 从 Dropbox 授权页按「返回」回到缓存页面时，解除「正在跳转」状态。
  useEffect(() => {
    const restore = (event: PageTransitionEvent) => { if (event.persisted) { submitting.current = false; setBusy(null); } };
    window.addEventListener('pageshow', restore);
    return () => window.removeEventListener('pageshow', restore);
  }, []);

  const shouldPoll = open || status?.running === true;
  useEffect(() => {
    if (!shouldPoll) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const revision = statusRevision.current;
        const next = await loadBackup();
        if (!active) return;
        if (revision === statusRevision.current) {
          setStatus(next); setLoadError(null); setLoading(false);
          if (openRef.current && needsHydration.current) {
            needsHydration.current = false;
            setForm(createBackupForm(next.config, selectedRef.current));
            setGuideOpen(!(next.config?.provider === 'dropbox' && next.config.hasRefreshToken));
          }
        }
        timer = setTimeout(() => void poll(), 3000);
      } catch (e) {
        if (active) { setLoadError(errorMessage(e)); setLoading(false); }
        // useBoard 已提示错误；停止轮询，等用户重试或重新打开，避免重复提示。
      }
    };
    void poll();
    return () => { active = false; clearTimeout(timer); };
  }, [open, shouldPoll, loadBackup, pollVersion]);

  const retainedPassword = form ? retainsPassword(form) : false;
  const disabled = busy !== null || status?.running === true;
  const selection = form ? backupProjectSelection(form, projects) : null;
  const connected = form ? dropboxConnected(form) : false;
  const needsConnection = form?.provider === 'dropbox' && !connected;
  const canConnect = form ? canConnectDropbox(form, projects) : false;
  const redirectUri = status?.dropboxRedirectUri ?? '';
  const setField = <K extends keyof BackupForm>(key: K, value: BackupForm[K]) => setForm(current => current && { ...current, [key]: value });
  const setProjectSelected = (projectId: string, checked: boolean) => setForm(current => current && {
    ...current,
    projectIds: checked ? [...new Set([...current.projectIds, projectId])] : current.projectIds.filter(value => value !== projectId),
  });

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!form || disabled || submitting.current) return;
    const immediate = (event.nativeEvent as SubmitEvent).submitter?.getAttribute('data-action') === 'run';
    if (needsConnection || (immediate ? !selection?.canRun : !selection?.canSave)) return;
    submitting.current = true;
    dismissBackupReturn();
    statusRevision.current++;
    setBusy('saving'); setSubmitError(null); setNotice(null);
    try {
      const saved = await saveBackup(backupConfigInput(form));
      statusRevision.current++;
      setStatus(saved);
      if (openRef.current) setForm(createBackupForm(saved.config, form.projectIds));
      if (immediate) {
        setBusy('running');
        setStatus(current => current && { ...current, running: true });
        const result = await runBackup();
        statusRevision.current++;
        setStatus(current => current && { ...current, running: false, lastRun: result });
        if (result.status === 'success') setNotice('备份完成');
      } else setNotice('设置已保存');
    } catch (e) {
      statusRevision.current++;
      setSubmitError(errorMessage(e));
      setStatus(current => current && { ...current, running: false });
    } finally { submitting.current = false; setBusy(null); }
  };

  // 跳转 Dropbox 确认授权；回调保存长期凭据后带着结果回到看板并重新打开本对话框。
  const connect = async () => {
    if (!form || disabled || submitting.current || !canConnect) return;
    submitting.current = true;
    dismissBackupReturn();
    setBusy('connecting'); setSubmitError(null); setNotice(null);
    try {
      const { authorizationUrl } = await authorizeDropbox(backupConfigInput(form));
      window.location.assign(authorizationUrl);
    } catch (e) {
      submitting.current = false; setBusy(null);
      setSubmitError(errorMessage(e));
    }
  };

  const running = status?.running === true || busy === 'running';
  const retryLoad = () => { setLoading(true); setLoadError(null); setPollVersion(v => v + 1); };
  const retryButton = <Button type="button" size="sm" onClick={retryLoad}>重试</Button>;
  const changeTab = (next: BackupTab) => { setTab(next); setSubmitError(null); setNotice(null); };
  const changeProvider = (provider: BackupProvider) => {
    if (!form || provider === form.provider) return;
    setForm(switchBackupProvider(form, provider)); setGuideOpen(provider === 'dropbox'); setSubmitError(null); setNotice(null);
  };
  const chosenProjects = form ? projects?.filter(project => form.projectIds.includes(project.id)) ?? [] : [];
  const projectHint = !form ? null : form.projectIds.length === 0
    ? { danger: form.enabled, text: form.enabled ? '开启每日备份时至少选择一个项目。' : '未选项目时只保存云盘连接（换电脑时先连云盘再恢复），不会备份。' }
    : selection?.missingIds.length
      ? { danger: true, text: '部分所选项目已不存在。请取消勾选，或关闭每日自动备份后保存原组合。' }
      : { danger: false, text: '所选项目合并为一个加密备份；之后新建的项目需要回来勾选。' };

  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="云盘备份" description="所选项目和附件打包后加密上传，每个项目组合保留最近 3 份；也可以从备份恢复项目。" hideTitle size="lg"
      className="h-[min(720px,calc(100dvh-32px))] overflow-hidden p-0 md:w-[min(800px,calc(100vw-32px))]">
      <div className="flex h-full min-h-0 flex-col md:flex-row">
        <BackupRail className="hidden md:flex" tab={tab} onTab={changeTab} ready={!!form} status={status} running={running} projects={projects} />
        <BackupTopBar className="md:hidden" tab={tab} onTab={changeTab} ready={!!form} status={status} running={running} projects={projects} />
        {/* relative：Radix 给表单控件配的隐藏 input 是绝对定位，要留在这一栏的滚动区里，不然会把整个对话框撑出可滚动的溢出 */}
        <div className="relative flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto overscroll-contain md:overflow-hidden">
          {!form ? (
            <PanelBody className="pt-6">
              {loadError ? (
                <Notice tone="error" action={retryButton}>
                  无法读取备份状态：{loadError}
                </Notice>
              ) : loading && (
                <p className="flex items-center gap-2 py-6 text-[13px] text-ink-2" role="status"><LoaderCircle size={14} className="animate-spin" />加载备份设置…</p>
              )}
            </PanelBody>
          ) : tab === 'restore' ? <RestorePanel status={status} remote={remote} onConfigure={() => changeTab('backup')} /> : (
            <form onSubmit={event => void submit(event)} className="flex flex-1 flex-col md:min-h-0">
              <PanelHeader title="备份设置" description="选择要备份的项目和云盘。备份会先加密，再上传到云盘目录。" />
              <PanelBody>
                {backupReturn && <Notice tone={backupReturn.tone === 'success' ? 'success' : 'error'}>{backupReturn.message}</Notice>}
                {loadError && <Notice tone="error" action={retryButton}>无法刷新备份状态：{loadError}</Notice>}
                <fieldset disabled={disabled} className="min-w-0 space-y-7 disabled:opacity-60">
                  <Section title="备份范围" labelId={`${id}-projects`}>
                    <MultiSelect
                      id={`${id}-projects-trigger`} aria-labelledby={`${id}-projects`} aria-describedby={`${id}-projects-hint`} disabled={disabled}
                      value={form.projectIds} onValueChange={projectIds => setField('projectIds', projectIds)}
                      placeholder={projects?.length ? '选择要备份的项目' : '还没有项目，先在左侧新建一个'} allLabel="全部项目"
                      display={<>
                        {chosenProjects.length > 0 && (
                          <span className="flex shrink-0 -space-x-1">{chosenProjects.slice(0, 3).map(project => <Avatar key={project.id} name={project.name} size="sm" className="outline-2 outline-card" />)}</span>
                        )}
                        <span className="min-w-0 truncate">{selectionSummary(chosenProjects.map(project => project.name), projects?.length ?? 0)}</span>
                        {!!selection?.missingIds.length && <span className="shrink-0 text-[12px] text-danger">{chosenProjects.length ? '+ ' : ''}{selection.missingIds.length} 个已删除</span>}
                      </>}
                      options={[
                        ...(projects ?? []).map(project => ({
                          value: project.id, textValue: project.name,
                          label: <><Avatar name={project.name} size="sm" /><span className="truncate">{project.name}</span></>,
                          hint: `${project.counts.todo + project.counts.doing + project.counts.done} 个任务`,
                        })),
                        ...(selection?.missingIds ?? []).map(projectId => ({
                          value: projectId, textValue: projectId, danger: true,
                          label: <span className="min-w-0 break-all">已删除的项目（{projectId}）</span>,
                        })),
                      ]}
                    />
                    {projectHint && <p id={`${id}-projects-hint`} className={cn('text-[11.5px] leading-relaxed', projectHint.danger ? 'text-danger' : 'text-ink-3')}>{projectHint.text}</p>}
                  </Section>

                  <Section title="云盘" labelId={`${id}-provider`}>
                    <RadioCards aria-labelledby={`${id}-provider`} disabled={disabled} value={form.provider} onValueChange={changeProvider} options={PROVIDERS} />
                    {form.provider !== 'dropbox' ? (
                      <div className="space-y-4 pt-1">
                        {form.provider === 'webdav' && (
                          <Field label="WebDAV 地址" id={`${id}-url`} hint="填写 HTTPS 地址；更换地址或账户后需重新填写密码。">
                            <Input id={`${id}-url`} type="url" required pattern="https://.*" placeholder="https://cloud.example/dav/" value={form.url} onChange={event => setField('url', event.target.value)} aria-describedby={`${id}-url-hint`} autoComplete="off" />
                          </Field>
                        )}
                        <div className="grid gap-4 sm:grid-cols-2">
                          <Field label={form.provider === 'jianguoyun' ? '坚果云账号' : '用户名'} id={`${id}-username`}>
                            <Input id={`${id}-username`} required value={form.username} onChange={event => setField('username', event.target.value)} autoComplete="off" placeholder={form.provider === 'jianguoyun' ? '账号邮箱' : 'WebDAV 用户名'} />
                          </Field>
                          <Field label={form.provider === 'jianguoyun' ? '应用密码' : '密码'} id={`${id}-password`}>
                            <Input id={`${id}-password`} type="password" required={!retainedPassword} value={form.password} onChange={event => setField('password', event.target.value)} autoComplete="new-password" placeholder={retainedPassword ? SAVED_PLACEHOLDER : '填写密码'} />
                          </Field>
                        </div>
                        {form.provider === 'jianguoyun' && <p className="-mt-1 text-[11.5px] leading-relaxed text-ink-3">使用坚果云「安全选项 → 第三方应用管理」生成的应用密码。</p>}
                      </div>
                    ) : (
                      <div className="pt-1">
                        <DropboxConnect id={id} appKey={form.appKey} onAppKey={value => setField('appKey', value)} connected={connected} canConnect={canConnect}
                          connecting={busy === 'connecting'} onConnect={() => void connect()} redirectUri={redirectUri} guideOpen={guideOpen} onGuideOpen={setGuideOpen} />
                      </div>
                    )}
                    <Field label="云盘目录" id={`${id}-directory`} hint="每个项目组合保留最近 3 份成功备份；上传成功后清理更早的。">
                      <div className="relative">
                        <FolderOpen size={14} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-3" />
                        <Input id={`${id}-directory`} required value={form.directory} onChange={event => setField('directory', event.target.value)} placeholder="TaskBoard" aria-describedby={`${id}-directory-hint`} autoComplete="off" className="pl-8" />
                      </div>
                    </Field>
                  </Section>

                  <Section title="自动备份">
                    <div className="overflow-hidden rounded-xl border border-line">
                      <div className="flex items-center gap-4 px-3.5 py-3">
                        <div className="min-w-0 flex-1">
                          <label htmlFor={`${id}-enabled`} className="block cursor-pointer text-[13px] font-medium text-ink">每日自动备份</label>
                          <p id={`${id}-enabled-hint`} className="mt-0.5 text-[11.5px] leading-relaxed text-ink-3">按服务本机时区 {status?.timeZone} 执行；到点时需要 TaskBoard 进程在运行。</p>
                        </div>
                        <Switch id={`${id}-enabled`} checked={form.enabled} onCheckedChange={checked => setField('enabled', checked)} aria-describedby={`${id}-enabled-hint`} />
                      </div>
                      {form.enabled && (
                        <div className="flex items-center justify-between gap-3 border-t border-line bg-[color-mix(in_oklab,var(--panel)_40%,transparent)] px-3.5 py-2.5 animate-fade-in">
                          <label htmlFor={`${id}-time`} className="text-[12.5px] text-ink-2">每天执行时间</label>
                          <Select id={`${id}-time`} size="sm" disabled={disabled} className="w-28 font-mono tabular-nums" value={form.time} onValueChange={value => setField('time', value)}
                            options={scheduleTimes(form.time).map(time => ({ value: time, label: time }))} />
                        </div>
                      )}
                    </div>
                  </Section>
                </fieldset>
              </PanelBody>
              <PanelFooter>
                <div className="min-w-0 flex-1 text-[12px] leading-relaxed" aria-live="polite">
                  {submitError ? <p role="alert" className="line-clamp-2 break-words text-danger" title={submitError}>{submitError}</p>
                    : notice ? <p role="status" className="text-done">{notice}</p>
                    : <p className="text-ink-3">{needsConnection ? '先连接 Dropbox：连接时会一并保存当前设置。' : '立即备份会先保存当前设置。'}</p>}
                </div>
                <div className="grid shrink-0 grid-cols-2 gap-2 sm:flex">
                  <Button type="submit" loading={busy === 'saving'} disabled={disabled || needsConnection || !selection?.canSave}>{busy === 'saving' ? '保存中…' : '保存设置'}</Button>
                  <Button type="submit" data-action="run" variant={needsConnection ? 'outline' : 'primary'} icon={<CloudUpload size={14} />} loading={running}
                    disabled={disabled || needsConnection || !selection?.canRun}>
                    {running ? '备份中…' : '立即备份'}
                  </Button>
                </div>
              </PanelFooter>
            </form>
          )}
        </div>
      </div>
    </Dialog>
  );
}
