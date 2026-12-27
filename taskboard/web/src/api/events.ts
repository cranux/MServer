import { useEffect, useState } from 'react';
import { api } from './client';

/** 浏览器放弃重连后自己重建连接的间隔：3 秒起，连续失败翻倍，封顶 30 秒（服务长时间停着，页面也只是偶尔问一下） */
const RETRY_MS = 3000;
const RETRY_MAX_MS = 30_000;

/** 订阅 /api/events；返回连接状态（用于「在线」指示）。
 *  服务端不补发断线期间的事件，所以每次（重新）连上都以 null 通知：任何项目都可能变过，全部重拉。 */
export function useLiveChanges(onChange: (projectId: string | null) => void) {
  const [online, setOnline] = useState(false);
  useEffect(() => {
    let es: EventSource | undefined;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let delay = RETRY_MS;
    // 任何时刻只有一条连接、最多一个待重连的定时器：重建前先撤掉旧的，页面开多久都不会叠加
    const connect = () => {
      clearTimeout(retry); es?.close();
      const source = es = new EventSource(`/api/events?token=${encodeURIComponent(api.getToken())}`);
      source.addEventListener('ready', () => { delay = RETRY_MS; setOnline(true); onChange(null); });
      source.onmessage = e => { const { project_id } = JSON.parse(e.data) as { project_id: string }; onChange(project_id); };
      source.onerror = () => {
        setOnline(false);
        // 网络断开时浏览器自己会重连；但重连拿到非 SSE 响应（服务重启时代理回的 502 / 500）它就永久关闭，得我们重建
        if (source.readyState !== EventSource.CLOSED) return;
        clearTimeout(retry);
        retry = setTimeout(connect, delay);
        delay = Math.min(delay * 2, RETRY_MAX_MS);
      };
    };
    connect();
    return () => { clearTimeout(retry); es?.close(); };
  }, [onChange]);
  return online;
}
