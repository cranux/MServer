import { FolderPlus, Plus } from 'lucide-react';
import { Button } from '../../components/ui/Button';
import { StatusIcon } from './StatusIcon';

export function EmptyProjects() {
  return (
    <main className="grid min-w-0 place-items-center p-8">
      <div className="max-w-md text-center animate-card-in">
        <div className="mx-auto mb-5 grid size-12 place-items-center rounded-[14px] bg-accent-soft text-accent"><FolderPlus size={22} /></div>
        <h1 className="text-[20px] font-bold tracking-tight">还没有项目</h1>
        <p className="mt-2 text-[13.5px] leading-relaxed text-ink-2">让支持 MCP 的编码 AI 直接建任务，项目会自动出现。比如在对话里说：</p>
        <p className="mt-3 rounded-card border border-line bg-card px-4 py-3 text-left text-[13px] leading-relaxed text-ink-2 shadow-1">「把这个项目的开发计划用 taskboard 建成任务，项目名叫 <span className="text-ink">my-app</span>」</p>
        <p className="mt-3 text-[12.5px] text-ink-3">也可以在左侧手动新建项目。</p>
      </div>
    </main>
  );
}

export function EmptyTasks({ onCreate, projectName }: { onCreate: () => void; projectName: string }) {
  return (
    <div className="grid flex-1 place-items-center px-6 pb-10">
      <div className="max-w-sm text-center animate-card-in">
        <div className="mx-auto mb-4 flex justify-center gap-1.5"><StatusIcon status="todo" size={18} /><StatusIcon status="doing" size={18} /><StatusIcon status="done" size={18} /></div>
        <h2 className="text-[17px] font-bold tracking-tight">「{projectName}」还没有任务</h2>
        <p className="mt-2 text-[13px] leading-relaxed text-ink-2">让 AI 用 <code className="font-mono text-ink">create_tasks</code> 建，或者你先起个头。</p>
        <Button variant="primary" size="sm" className="mt-5 rounded-full px-4" icon={<Plus size={14} />} onClick={onCreate}>新任务</Button>
      </div>
    </div>
  );
}
