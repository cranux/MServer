import { ownerKey } from '../logic/files.js';
import type { Project, Task } from '../logic/types.js';
import type { Db } from './db.js';
import type { StoredFile } from './files.js';

export interface ProjectBackupSnapshot {
  project: Project;
  tasks: Task[];
  files: StoredFile[];
}

export interface MultiProjectBackupSnapshot {
  projects: Project[];
  tasks: Task[];
  files: StoredFile[];
}

/** The consumer copies blobs while the same synchronous SQLite snapshot is held. */
export class BackupStore {
  constructor(private db: Db) {}

  capture<T>(projectId: string, consume: (snapshot: ProjectBackupSnapshot) => T): T | undefined {
    return this.captureMany([projectId], snapshot => consume({ project: snapshot.projects[0]!, tasks: snapshot.tasks, files: snapshot.files }));
  }

  captureMany<T>(projectIds: readonly string[], consume: (snapshot: MultiProjectBackupSnapshot) => T): T | undefined {
    if (!projectIds.length) return undefined;
    return this.db.transaction(() => {
      const findProject = this.db.prepare('SELECT * FROM projects WHERE id = ?');
      const projects: Project[] = [];
      // Validate every member before handing any snapshot to the blob-copying consumer.
      for (const id of new Set(projectIds)) {
        const project = findProject.get(id) as Project | undefined;
        if (!project) return undefined;
        projects.push(project);
      }
      const findTasks = this.db.prepare('SELECT * FROM tasks WHERE project_id = ? ORDER BY position, created_at, rowid');
      const tasks = projects.flatMap(project => findTasks.all(project.id) as Task[]);
      const findFiles = this.db.prepare('SELECT * FROM files WHERE owner = ? ORDER BY created_at, rowid');
      const owners = new Set(tasks.map(ownerKey));
      const files = new Map<string, StoredFile>();
      for (const owner of owners) {
        for (const file of findFiles.all(owner) as StoredFile[]) files.set(file.id, file);
      }
      return consume({ projects, tasks, files: [...files.values()] });
    })();
  }
}
