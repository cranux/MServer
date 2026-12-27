import { createContext, useCallback, useContext, useState, type FormEvent, type ReactNode } from 'react';
import { ApiError, api } from '../../api/client';
import { BrandMark } from '../../components/ui/BrandMark';
import { Button } from '../../components/ui/Button';
import { Input } from '../../components/ui/Input';

const AuthContext = createContext<{ signOut: () => void }>({ signOut: () => {} });
export const useAuth = () => useContext(AuthContext);

/** 无 token 或收到 401 时展示输入页；其余时候渲染 children。 */
export function TokenGate({ children }: { children: ReactNode }) {
  const [ready, setReady] = useState(() => {
    const fromUrl = new URLSearchParams(location.search).get('token');
    if (fromUrl) { api.setToken(fromUrl); const u = new URL(location.href); u.searchParams.delete('token'); history.replaceState(null, '', u); }
    return api.getToken() !== '';
  });
  const signOut = useCallback(() => { api.clearToken(); setReady(false); }, []);
  if (!ready) return <TokenForm onDone={() => setReady(true)} />;
  return <AuthContext.Provider value={{ signOut }}>{children}</AuthContext.Provider>;
}

function TokenForm({ onDone }: { onDone: () => void }) {
  const [value, setValue] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true); setError('');
    api.setToken(value.trim());
    try { await api.projects.list(); onDone(); }
    catch (err) {
      api.clearToken();
      setError(err instanceof ApiError && err.status === 401 ? 'token 不正确，请核对 config.json 里的那一串。' : '连不上服务，确认 TaskBoard 已启动。');
    } finally { setBusy(false); }
  };
  return (
    <main className="flex min-h-full items-center justify-center p-6">
      <form onSubmit={submit} className="surface w-[min(420px,100%)] rounded-[24px] p-8 !shadow-2 animate-card-in">
        <div className="mb-6 flex items-center gap-3">
          <BrandMark size="md" />
          <div>
            <h1 className="text-xl font-bold tracking-tight">TaskBoard</h1>
            <p className="text-sm text-ink-2">AI 建任务，你看进度。</p>
          </div>
        </div>
        <label className="mb-1.5 block text-xs font-medium text-ink-2" htmlFor="token">访问 token</label>
        <Input id="token" autoFocus autoComplete="off" spellCheck={false} placeholder="config.json 里的 token" value={value} onChange={e => setValue(e.target.value)} className="font-mono text-[13px]" />
        {error && <p className="mt-2 text-sm text-danger">{error}</p>}
        <Button type="submit" variant="primary" className="mt-4 w-full" disabled={busy || !value.trim()}>{busy ? '验证中…' : '进入看板'}</Button>
        <p className="mt-4 text-xs leading-relaxed text-ink-3">在 MServer 的「服务」页点 TaskBoard 的「打开」会自动登录。token 在数据目录的 <code className="font-mono">config.json</code> 里，登录后只存在这台浏览器里。</p>
      </form>
    </main>
  );
}
