import { Toaster } from 'sonner';
import { TooltipProvider } from './components/ui/Tooltip';
import { TokenGate } from './features/auth/TokenGate';
import { BackupDialog } from './features/backup/BackupDialog';
import { Board } from './features/board/Board';
import { Inspector } from './features/board/Inspector';
import { BoardContext, useBoard } from './features/board/useBoard';
import { ProjectSidebar } from './features/projects/ProjectSidebar';

function Shell() {
  const board = useBoard();
  return (
    <BoardContext.Provider value={board}>
      <div className="grid h-full grid-cols-1 md:grid-cols-[232px_minmax(0,1fr)] xl:grid-cols-[232px_minmax(0,1fr)_400px] 2xl:grid-cols-[232px_minmax(0,1fr)_460px]">
        <ProjectSidebar className="hidden md:flex" />
        <Board />
        <Inspector />
      </div>
      {/* 只挂一处：看板在「无项目 / 有项目」之间切换时对话框不能被卸载（恢复第一个项目时就会切换） */}
      <BackupDialog open={board.backupOpen} onOpenChange={board.setBackupOpen} />
    </BoardContext.Provider>
  );
}

export function App() {
  return (
    <TooltipProvider>
      <TokenGate><Shell /></TokenGate>
      <Toaster position="bottom-right" theme="system" toastOptions={{ className: '!bg-card !text-ink !border-line !shadow-2 !rounded-card !font-sans !text-[13px]' }} />
    </TooltipProvider>
  );
}
