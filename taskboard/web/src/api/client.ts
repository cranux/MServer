import type { Priority, Project, ProjectWithCounts, Status, Task, TaskTree, Attachment, BackupConfigInput, BackupRun, BackupStatus, DropboxAuthorization, RemoteBackupList, RestorePreview, RestoreResult } from './types';

export class ApiError extends Error {
  constructor(public status: number, public code: string, message: string) { super(message); }
}

const KEY = 'taskboard.token';
let token = localStorage.getItem(KEY) ?? '';

export interface CreateTaskInput { project: string; title: string; note?: string; priority?: Priority; parent_id?: string | null }
export type TaskPatch = Partial<Pick<Task, 'title' | 'note' | 'status' | 'priority'>>;
export interface MoveInput { status?: Status; before_id?: string | null }

export const api = {
  getToken: () => token,
  setToken(t: string) { token = t; localStorage.setItem(KEY, t); },
  clearToken() { token = ''; localStorage.removeItem(KEY); },
  projects: {
    list: () => call<ProjectWithCounts[]>('GET', '/api/projects'),
    create: (name: string) => call<{ id: string }>('POST', '/api/projects', { name }),
    rename: (id: string, name: string) => call<Project>('PATCH', `/api/projects/${id}`, { name }),
    remove: (id: string) => call<void>('DELETE', `/api/projects/${id}`),
  },
  integrations: {
    status: () => call<{ yunxiao: { configured: boolean; spaces: string[] } }>('GET', '/api/integrations'),
    yunxiaoProjects: () => call<string[]>('GET', '/api/integrations/yunxiao/projects'),
    syncYunxiao: (spaces?: string[]) => call<Array<{ project: string; created: number; updated: number; completed: number }>>('POST', '/api/integrations/yunxiao/sync', { spaces }),
  },
  backup: {
    status: () => call<BackupStatus>('GET', '/api/backup'),
    save: (input: BackupConfigInput) => call<BackupStatus>('PUT', '/api/backup', input),
    run: () => call<BackupRun>('POST', '/api/backup/run', {}),
    authorizeDropbox: (input: BackupConfigInput) => call<DropboxAuthorization>('POST', '/api/backup/dropbox/authorize', input),
    restore: {
      /** 服务端记住的列表，不读云盘 */
      remote: () => call<RemoteBackupList>('GET', '/api/backup/restore/remote'),
      /** 重新列云盘目录：只由用户点击触发 */
      refreshRemote: () => call<RemoteBackupList>('POST', '/api/backup/restore/remote/refresh', {}),
      prepareRemote: (name: string) => call<RestorePreview>('POST', '/api/backup/restore/remote', { name }),
      /** 文件本身作为请求体，服务端流式落盘 */
      prepareUpload: (file: File) => send<RestorePreview>('POST', '/api/backup/restore/upload', file, { 'content-type': 'application/octet-stream' }),
      apply: (session: string, projectIds: string[]) => call<RestoreResult>('POST', `/api/backup/restore/${encodeURIComponent(session)}/apply`, { projectIds }),
      discard: (session: string) => call<void>('DELETE', `/api/backup/restore/${encodeURIComponent(session)}`),
    },
  },
  tasks: {
    tree: (projectId: string) => call<TaskTree[]>('GET', `/api/projects/${projectId}/tasks`),
    create: (input: CreateTaskInput) => call<Task>('POST', '/api/tasks', input),
    update: (id: string, patch: TaskPatch) => call<Task>('PATCH', `/api/tasks/${id}`, patch),
    move: (id: string, input: MoveInput) => call<void>('POST', `/api/tasks/${id}/move`, input),
    remove: (id: string) => call<void>('DELETE', `/api/tasks/${id}`),
    files: (id: string) => call<Attachment[]>('GET', `/api/tasks/${id}/files`),
    upload: (id: string, file: File, kind: 'attachment' | 'image' = 'attachment') => {
      const fd = new FormData(); fd.append('file', file, file.name); fd.append('kind', kind);
      return send<Attachment>('POST', `/api/tasks/${id}/files`, fd);
    },
    removeFile: (id: string, fid: string) => call<void>('DELETE', `/api/tasks/${id}/files/${fid}`),
  },
};

function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  return send<T>(method, path, body === undefined ? undefined : JSON.stringify(body), { 'content-type': 'application/json' });
}

/** multipart 不能自带 content-type（浏览器要填 boundary），所以 JSON 与表单共用这一层。 */
async function send<T>(method: string, path: string, body?: BodyInit, headers: Record<string, string> = {}): Promise<T> {
  const res = await fetch(path, { method, headers: { ...headers, authorization: `Bearer ${token}` }, body });
  if (res.status === 204) return undefined as T;
  const data = (await res.json().catch(() => ({}))) as { error?: { code?: string; message?: string } };
  if (!res.ok) throw new ApiError(res.status, data.error?.code ?? 'HTTP', data.error?.message ?? res.statusText);
  return data as T;
}
