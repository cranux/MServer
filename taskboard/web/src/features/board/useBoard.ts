import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';
import { ApiError, api, type CreateTaskInput, type MoveInput, type TaskPatch } from '../../api/client';
import { useLiveChanges } from '../../api/events';
import type { Attachment, BackupConfigInput, BackupRun, BackupStatus, DropboxAuthorization, ProjectWithCounts, RemoteBackupList, RestorePreview, RestoreResult, TaskTree } from '../../api/types';
import { backupReturn as parseBackupReturn, type BackupReturn } from '../backup/backupReturn';
import { coalesce } from '../../lib/coalesce';
import { useAuth } from '../auth/TokenGate';
import { applyMove } from './dnd';
import { stagedIn, withoutImages } from './stagedImages';
import { locate, type Located } from './tree';

const SELECTED_KEY = 'taskboard.project';
const MESSAGES: Record<string, string> = {
  PARENT_STATUS_DERIVED: '父任务的状态由子任务决定，请改子任务。',
  NOT_FOUND: '找不到这条记录，可能已被删除。',
};
const describe = (e: unknown) => (e instanceof ApiError && MESSAGES[e.code]) || (e instanceof Error ? e.message : String(e));
const initialParams = new URLSearchParams(location.search);
const initialBackupReturn = parseBackupReturn(initialParams.get('backup'));

export interface Yunxiao { configured: boolean; spaces: string[] }

export interface Board {
  projects: ProjectWithCounts[] | null;
  selected: ProjectWithCounts | null;
  select: (id: string) => void;
  tree: TaskTree[] | null;
  /** 当前打开的任务及其父子定位（子任务也能打开） */
  open: Located | null;
  openTaskId: string | null;
  setOpenTaskId: (id: string | null) => void;
  error: string | null;
  online: boolean;
  /** 当前项目的任务树每拉到一次新数据加一：不在树里的数据（附件列表）随它重拉，频率不会超过任务树刷新 */
  revision: number;
  reload: () => void;
  yunxiao: Yunxiao;
  syncing: boolean;
  /** 云效组织下全部项目名，同步前挑选用 */
  listYunxiaoSpaces: () => Promise<string[]>;
  syncYunxiao: (spaces: string[]) => Promise<void>;
  backupOpen: boolean;
  setBackupOpen: (open: boolean) => void;
  loadBackup: () => Promise<BackupStatus>;
  saveBackup: (input: BackupConfigInput) => Promise<BackupStatus>;
  runBackup: () => Promise<BackupRun>;
  authorizeDropbox: (input: BackupConfigInput) => Promise<DropboxAuthorization>;
  listRemoteBackups: () => Promise<RemoteBackupList>;
  refreshRemoteBackups: () => Promise<RemoteBackupList>;
  prepareRemoteRestore: (name: string) => Promise<RestorePreview>;
  prepareUploadRestore: (file: File) => Promise<RestorePreview>;
  applyRestore: (session: string, projectIds: string[]) => Promise<RestoreResult>;
  /** 放弃预览：失败不打扰用户，服务端 30 分钟后也会自己清掉 */
  discardRestore: (session: string) => void;
  /** 从 Dropbox 授权页跳回时的结果，备份对话框关闭后清除 */
  backupReturn: BackupReturn | null;
  dismissBackupReturn: () => void;
  createProject: (name: string) => Promise<void>;
  renameProject: (id: string, name: string) => Promise<void>;
  removeProject: (id: string) => Promise<void>;
  /** images：备注里 blob: 临时地址 → 待上传的图片（新建时还没有任务可挂文件） */
  createTask: (input: Omit<CreateTaskInput, 'project'>, images?: ReadonlyMap<string, File>) => Promise<void>;
  updateTask: (id: string, patch: TaskPatch) => Promise<void>;
  moveTask: (id: string, input: MoveInput) => Promise<void>;
  removeTask: (id: string) => Promise<void>;
  listFiles: (taskId: string) => Promise<Attachment[]>;
  uploadFile: (taskId: string, file: File, kind?: 'attachment' | 'image') => Promise<Attachment>;
  removeFile: (taskId: string, fileId: string) => Promise<void>;
}

/** 看板唯一的数据编排点：拉取、乐观更新、错误提示、SSE 刷新、URL 同步。 */
export function useBoard(): Board {
  const { signOut } = useAuth();
  const [projects, setProjects] = useState<ProjectWithCounts[] | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(() => initialParams.get('project') ?? localStorage.getItem(SELECTED_KEY));
  const [openTaskId, setOpenTaskId] = useState<string | null>(() => initialParams.get('task'));
  const [tree, setTree] = useState<TaskTree[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [yunxiao, setYunxiao] = useState<Yunxiao>({ configured: false, spaces: [] });
  const [syncing, setSyncing] = useState(false);
  const [backupReturn, setBackupReturn] = useState(initialBackupReturn);
  const [backupOpen, setBackupOpen] = useState(initialBackupReturn !== null);
  const dismissBackupReturn = useCallback(() => setBackupReturn(null), []);
  const selectedRef = useRef(selectedId);
  selectedRef.current = selectedId;

  const fail = useCallback((e: unknown) => {
    if (e instanceof ApiError && e.status === 401) { signOut(); return; }
    setError(describe(e));
  }, [signOut]);

  // 两个刷新都经 coalesce：SSE 事件来得再密（AI 批量写），在途请求各最多一个、排队最多一个，页面开多久都不会越积越多
  const refreshProjects = useMemo(() => coalesce(async () => {
    try {
      const list = await api.projects.list();
      setProjects(list); setError(null);
      const current = selectedRef.current;
      if (!current || !list.some(p => p.id === current)) setSelectedId(list[0]?.id ?? null);
    } catch (e) { fail(e); }
  }), [fail]);

  const [revision, setRevision] = useState(0);
  const refreshTree = useMemo(() => coalesce(async () => {
    const id = selectedRef.current;
    if (!id) { setTree([]); return; }
    try {
      const next = await api.tasks.tree(id);
      // 拉的途中切了项目：旧项目的树不落地，切换时排上的那次会拉新项目
      if (id !== selectedRef.current) return;
      setTree(next); setError(null); setRevision(r => r + 1);
    }
    catch (e) { if (e instanceof ApiError && e.status === 404) refreshProjects(); else fail(e); }
  }), [fail, refreshProjects]);

  useEffect(() => { refreshProjects(); }, [refreshProjects]);
  useEffect(() => { void api.integrations.status().then(s => setYunxiao(s.yunxiao)).catch(() => {}); }, []);
  useEffect(() => {
    if (selectedId) localStorage.setItem(SELECTED_KEY, selectedId);
    setTree(null);
    refreshTree();
  }, [selectedId, refreshTree]);

  // URL 反映当前项目与任务（可刷新 / 分享）
  useEffect(() => {
    const u = new URL(location.href);
    selectedId ? u.searchParams.set('project', selectedId) : u.searchParams.delete('project');
    openTaskId ? u.searchParams.set('task', openTaskId) : u.searchParams.delete('task');
    u.searchParams.delete('backup'); // 授权结果只显示一次，刷新不再弹出
    history.replaceState(null, '', u);
  }, [selectedId, openTaskId]);

  // pid 为 null：连接刚（重新）建立，断线期间的变更没有事件，当前项目也要重拉
  const onChange = useCallback((pid: string | null) => {
    refreshProjects();
    if (pid === null || pid === selectedRef.current) refreshTree();
  }, [refreshProjects, refreshTree]);
  const online = useLiveChanges(onChange);

  const reload = useCallback(() => { refreshProjects(); refreshTree(); }, [refreshProjects, refreshTree]);

  const run = useCallback(async (fn: () => Promise<unknown>) => {
    try { await fn(); }
    catch (e) {
      if (e instanceof ApiError && e.status === 401) { signOut(); return; }
      toast.error(describe(e));
    } finally { reload(); }
  }, [reload, signOut]);

  /** 有返回值的调用：错误提示 + 401 退出，但不整板刷新（文件列表由组件自己维护） */
  const call = useCallback(async <T,>(fn: () => Promise<T>): Promise<T> => {
    try { return await fn(); }
    catch (e) {
      if (e instanceof ApiError && e.status === 401) signOut(); else toast.error(describe(e));
      throw e;
    }
  }, [signOut]);

  // 引用稳定：Attachments 把 listFiles 放在 effect 依赖里，不能随每次渲染变
  const listFiles = useCallback((id: string) => call(() => api.tasks.files(id)), [call]);
  const uploadFile = useCallback((id: string, file: File, kind?: 'attachment' | 'image') => call(() => api.tasks.upload(id, file, kind)), [call]);
  const removeFile = useCallback((id: string, fid: string) => call(() => api.tasks.removeFile(id, fid)), [call]);
  const loadBackup = useCallback(() => call(() => api.backup.status()), [call]);
  const saveBackup = useCallback((input: BackupConfigInput) => call(() => api.backup.save(input)), [call]);
  const runBackup = useCallback(() => call(() => api.backup.run()), [call]);
  const authorizeDropbox = useCallback((input: BackupConfigInput) => call(() => api.backup.authorizeDropbox(input)), [call]);
  const listRemoteBackups = useCallback(() => call(() => api.backup.restore.remote()), [call]);
  const refreshRemoteBackups = useCallback(() => call(() => api.backup.restore.refreshRemote()), [call]);
  const prepareRemoteRestore = useCallback((name: string) => call(() => api.backup.restore.prepareRemote(name)), [call]);
  const prepareUploadRestore = useCallback((file: File) => call(() => api.backup.restore.prepareUpload(file)), [call]);
  const applyRestore = useCallback(async (session: string, projectIds: string[]) => {
    const result = await call(() => api.backup.restore.apply(session, projectIds));
    refreshProjects();
    return result;
  }, [call, refreshProjects]);
  const discardRestore = useCallback((session: string) => { void api.backup.restore.discard(session).catch(() => {}); }, []);

  const patchLocal = useCallback((id: string, patch: TaskPatch) => {
    setTree(t => t && t.map(root => root.id === id ? { ...root, ...patch } : { ...root, children: root.children.map(c => c.id === id ? { ...c, ...patch } : c) }));
  }, []);

  const selected = useMemo(() => projects?.find(p => p.id === selectedId) ?? null, [projects, selectedId]);
  const open = useMemo(() => (tree && openTaskId ? locate(tree, openTaskId) : null), [tree, openTaskId]);

  const select = useCallback((id: string) => { setSelectedId(id); setOpenTaskId(null); }, []);

  const listYunxiaoSpaces = useCallback(() => call(() => api.integrations.yunxiaoProjects()), [call]);
  const syncYunxiao = useCallback(async (spaces: string[]) => {
    setSyncing(true);
    try {
      const rs = await api.integrations.syncYunxiao(spaces);
      const sum = rs.reduce((a, r) => ({ created: a.created + r.created, updated: a.updated + r.updated, completed: a.completed + r.completed }), { created: 0, updated: 0, completed: 0 });
      toast.success(sum.created + sum.updated + sum.completed === 0 ? '云效已是最新，没有变化' : `云效同步完成：新增 ${sum.created} · 更新 ${sum.updated} · 完成 ${sum.completed}`);
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) { signOut(); return; }
      toast.error(describe(e));
    } finally { setSyncing(false); reload(); }
  }, [reload, signOut]);

  return {
    projects, selected, tree, error, online, revision, reload, select, open, openTaskId, setOpenTaskId, yunxiao, syncing, listYunxiaoSpaces, syncYunxiao,
    backupOpen, setBackupOpen, loadBackup, saveBackup, runBackup, authorizeDropbox, backupReturn, dismissBackupReturn,
    listRemoteBackups, refreshRemoteBackups, prepareRemoteRestore, prepareUploadRestore, applyRestore, discardRestore,
    createProject: name => run(async () => { const p = await api.projects.create(name); select(p.id); }),
    renameProject: (id, name) => run(async () => {
      await api.projects.rename(id, name);
      toast.success(`已改名为「${name}」。记得在对话里也用新名字 —— MCP 客户端按名字找项目。`);
    }),
    removeProject: id => run(() => api.projects.remove(id)),
    createTask: (input, images = new Map()) => run(async () => {
      if (!selected) throw new Error('先选择一个项目');
      // 文件挂在任务下：先建任务（临时地址不进库），再逐张上传，最后把正式地址写回备注
      let note = input.note ?? '';
      const staged = stagedIn(note, images);
      const task = await api.tasks.create({ ...input, note: withoutImages(note, staged.map(([src]) => src)), project: selected.name });
      if (!staged.length) return;
      for (const [src, file] of staged) {
        try { note = note.replaceAll(src, (await api.tasks.upload(task.id, file, 'image')).url); }
        catch (e) {
          if (e instanceof ApiError && e.status === 401) throw e;
          note = withoutImages(note, [src]);
          toast.error(`${file.name} 没传上去，已从备注里去掉：${describe(e)}`);
        }
      }
      await api.tasks.update(task.id, { note });
    }),
    updateTask: (id, patch) => { patchLocal(id, patch); return run(() => api.tasks.update(id, patch)); },
    moveTask: (id, input) => { setTree(t => t && applyMove(t, id, input)); return run(() => api.tasks.move(id, input)); },
    removeTask: id => { if (id === openTaskId) setOpenTaskId(null); return run(() => api.tasks.remove(id)); },
    listFiles, uploadFile, removeFile,
  };
}

export const BoardContext = createContext<Board | null>(null);
export function useBoardContext(): Board {
  const b = useContext(BoardContext);
  if (!b) throw new Error('BoardContext missing');
  return b;
}
