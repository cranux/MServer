import type { Project } from '../logic/types.js';
import type { ProjectStore } from '../store/projects.js';
import type { TaskStore } from '../store/tasks.js';
import { AppError } from './errors.js';
import type { EventBus } from './events.js';
import type { FileService } from './files.js';

export class ProjectService {
  constructor(private store: ProjectStore, private events: EventBus, private tasks: TaskStore, private files: FileService) {}

  list() { return this.store.list(); }

  get(id: string): Project {
    const p = this.store.getById(id);
    if (!p) throw AppError.notFound('project');
    return p;
  }

  /** 重名是新建和改名共同的拒绝理由，提示只写一处。 */
  private refuseIfTaken(name: string) {
    if (this.store.getByName(name)) throw AppError.validation(`已经有叫「${name}」的项目了`);
  }

  create(name: string): Project {
    this.refuseIfTaken(name);
    const p = this.store.insert(name);
    this.events.emit(p.id);
    return p;
  }

  /** 改名。云效同步来的项目按名字寻址，改了名下次同步会重建一个同名项目，所以拒绝。 */
  rename(id: string, name: string): Project {
    const p = this.get(id);
    if (p.name === name) return p;
    if (this.store.isExternal(id)) throw AppError.validation(`「${p.name}」的任务同步自云效，名字请到云效里改`);
    this.refuseIfTaken(name);
    const next = this.store.rename(id, name)!;
    this.events.emit(id);
    return next;
  }

  /** 按名取项目，不存在则创建。 */
  ensure(name: string): Project { return this.store.getByName(name) ?? this.create(name); }

  /** 按名查，找不到给 undefined：只读场景不该顺手建项目（和 `ensure` 的区别就在这）。 */
  getByName(name: string): Project | undefined { return this.store.getByName(name); }

  /** 删项目：任务靠外键级联，文件按与删任务同一套规则回收（行在事务内，磁盘在提交后）。 */
  remove(id: string) {
    this.get(id);
    const owned = this.tasks.transaction(() => {
      const files = this.files.forget(this.tasks.listByProject(id));
      this.store.remove(id);
      return files;
    });
    this.files.purge(owned);
    this.events.emit(id);
  }
}
