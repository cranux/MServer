import type { YunxiaoClient } from '../integrations/yunxiao.js';
import { nanoid } from 'nanoid';
import { EXTERNAL_PREFIX, extractImageRefs, isOpen, noteFingerprint, planSync, toDraft, type LocalImage } from '../logic/yunxiao.js';
import type { BlobStore } from '../storage/blobs.js';
import type { FileKind, FileStore, StoredFile } from '../store/files.js';
import type { TaskStore } from '../store/tasks.js';
import { AppError } from './errors.js';
import type { EventBus } from './events.js';
import type { ProjectService } from './projects.js';
import type { TaskService } from './tasks.js';

export interface SyncResult { project: string; created: number; updated: number; completed: number }

/** 并发受限地映射，避免一次几十个请求打爆云效。 */
async function mapPooled<T, R>(items: T[], limit: number, fn: (item: T) => Promise<R>): Promise<R[]> {
  const out: R[] = new Array(items.length);
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (next < items.length) {
      const i = next++;
      out[i] = await fn(items[i]!);
    }
  }));
  return out;
}

/** 把云效未完成工作项拉进看板：同名项目自动创建，按 external_id 幂等。云效是这些任务状态的权威。 */
export class YunxiaoService {
  constructor(
    private client: YunxiaoClient,
    private projects: ProjectService,
    private tasks: TaskService,
    private store: TaskStore,
    private events: EventBus,
    private files: FileStore,
    private blobs: BlobStore,
    private defaultSpaces: string[] = [],
  ) {}

  /**
   * 下载一个云效文件存到本地；已经存过就复用。
   * 列表接口给的签名地址 10 秒就过期，所以下载前一律现取一次单文件接口拿新地址和元信息。
   */
  private async keep(owner: string, workitemId: string, kind: FileKind, sourceKey: string): Promise<StoredFile | null> {
    const known = this.files.findBySource(owner, sourceKey);
    const complete = known && known.suffix !== null && known.size !== null;
    if (known && complete && this.blobs.exists(known.id, known.suffix)) { this.blobs.rename(known.id, known.suffix!); return known; }
    try {
      const fresh = await this.client.getFile(workitemId, sourceKey);
      const meta = {
        name: fresh.name ?? fresh.fileName ?? sourceKey,
        suffix: (fresh.suffix ?? null)?.replace(/^\./, '') ?? null,
        size: fresh.size ?? null,
      };
      const id = known?.id ?? nanoid(21);
      if (!known || !this.blobs.exists(id, meta.suffix)) {
        if (!fresh.url) return known ?? null;
        await this.blobs.save(id, await this.client.download(fresh.url), meta.suffix);
      }
      return known ? this.files.updateMeta(known.id, meta) : this.files.insert({ id, owner, source_key: sourceKey, kind, ...meta });
    } catch {
      // 单个文件失败不该让整次同步失败；本地没有副本就当作没有这个文件，避免正文里留下打不开的图
      return known && this.blobs.exists(known.id, known.suffix) ? known : null;
    }
  }

  /** 云效组织下全部项目名，给人在同步前挑选。 */
  async listSpaces(): Promise<string[]> {
    return (await this.client.listProjects()).map(s => s.name);
  }

  /** force：连人改过的备注也一起重写（转换逻辑改进后用得上）。 */
  async sync(spaceNames?: string[], { force = false }: { force?: boolean } = {}): Promise<SyncResult[]> {
    const wanted = spaceNames?.length ? spaceNames : this.defaultSpaces;
    const spaces = await this.client.listProjects();
    const targets = wanted.length ? wanted.map(name => {
      const s = spaces.find(s => s.name === name);
      if (!s) throw AppError.validation(`云效里没有名为「${name}」的项目`);
      return s;
    }) : spaces;

    const results: SyncResult[] = [];
    for (const space of targets) {
      const open = (await this.client.searchWorkitems(space.id)).filter(isOpen);
      // 搜索接口不返回描述，附件也要单独取
      const drafts = await mapPooled(open, 6, async w => {
        const [detail, attachments] = await Promise.all([
          this.client.getWorkitem(w.id).catch(() => w),
          this.client.listAttachments(w.id).catch(() => []),
        ]);
        const item = { ...w, ...detail };
        const owner = EXTERNAL_PREFIX + w.id;

        // 附件与正文插图都下载到本地，之后不再依赖云效
        for (const a of attachments) await this.keep(owner, w.id, 'attachment', a.fileId);
        const images = new Map<string, LocalImage>();
        for (const fileId of extractImageRefs(item.description)) {
          const stored = await this.keep(owner, w.id, 'image', fileId);
          if (stored) images.set(fileId, { url: `/api/files/${stored.id}`, name: stored.name });
        }
        return toDraft(item, images);
      });
      const project = this.projects.ensure(space.name);
      const existing = this.store.listByProject(project.id).filter(t => t.external_id?.startsWith(EXTERNAL_PREFIX));
      const plan = planSync(existing, drafts, { force });

      if (plan.create.length) this.tasks.createMany(space.name, plan.create.map(d => ({ ...d, source: 'ai' as const, note_hash: noteFingerprint(d.note) })));
      for (const { id, patch } of plan.update) {
        this.tasks.update(id, patch);
        if (patch.note !== undefined) this.tasks.setNoteFingerprint(id, noteFingerprint(patch.note));
      }
      for (const id of plan.complete) this.tasks.update(id, { status: 'done' });

      if (plan.create.length || plan.update.length || plan.complete.length) this.events.emit(project.id);
      results.push({ project: space.name, created: plan.create.length, updated: plan.update.length, completed: plan.complete.length });
    }
    return results;
  }
}
