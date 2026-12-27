import { EventEmitter } from 'node:events';

export interface ChangedEvent { type: 'changed'; project_id: string }

/** 变更广播：任何写操作后 emit，SSE 订阅它推给网页。 */
export class EventBus {
  private ee = new EventEmitter();
  on(fn: (e: ChangedEvent) => void) { this.ee.on('changed', fn); return () => { this.ee.off('changed', fn); }; }
  emit(project_id: string) { this.ee.emit('changed', { type: 'changed', project_id } satisfies ChangedEvent); }
}
