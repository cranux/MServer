import { useCallback, useRef, useState } from 'react';
import type { RemoteBackupList } from '../../api/types';
import { useBoardContext } from '../board/useBoard';

export interface RemoteBackups {
  /** 服务端记住的列表；null = 还没取到 */
  list: RemoteBackupList | null;
  /** 最近一次读取失败的原因；记住的列表照常保留 */
  error: string | null;
  /** 正在重新读取云盘 */
  refreshing: boolean;
  /** 取服务端记住的列表，不读云盘 */
  load: () => Promise<void>;
  /** 重新读取云盘：只由用户点击触发 */
  refresh: () => Promise<void>;
}

/** 云盘备份列表：服务端记住上次读到的结果（备份时也会顺手更新），这里只取记住的那份，
 *  刷新页面也不会去读云盘。挂在常驻的 BackupDialog 上，切页、关掉再开时先显示上次的结果。 */
export function useRemoteBackups(): RemoteBackups {
  const { listRemoteBackups, refreshRemoteBackups } = useBoardContext();
  const [list, setList] = useState<RemoteBackupList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  // 每次取列表或刷新都换一代，只采用最新一代的结果：刷新前发出的 load 可能带回旧列表
  const generation = useRef(0);
  const refreshingRef = useRef(false);

  const load = useCallback(async () => {
    if (refreshingRef.current) return;
    const current = ++generation.current;
    try {
      const next = await listRemoteBackups();
      if (current === generation.current) { setList(next); setError(null); }
    } catch (e) {
      if (current === generation.current) setError(e instanceof Error ? e.message : String(e));
    }
  }, [listRemoteBackups]);

  const refresh = useCallback(async () => {
    if (refreshingRef.current) return;
    refreshingRef.current = true;
    ++generation.current;
    setRefreshing(true); setError(null);
    try {
      const next = await refreshRemoteBackups();
      ++generation.current;
      setList(next);
    } catch (e) { setError(e instanceof Error ? e.message : String(e)); }
    finally { refreshingRef.current = false; setRefreshing(false); }
  }, [refreshRemoteBackups]);

  return { list, error, refreshing, load, refresh };
}
