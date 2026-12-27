import { RefreshCw } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Button } from '../../components/ui/Button';
import { Checkbox } from '../../components/ui/Checkbox';
import { Dialog } from '../../components/ui/Dialog';
import { checkState } from '../backup/selection';
import { useBoardContext } from '../board/useBoard';
import { initialSpaces, rememberSpaces, rememberedSpaces, toggleSpace } from './yunxiaoSelection';

/** 同步云效前挑项目：列表每次现取自云效，默认勾上次同步选的。确认后关窗，进度看侧栏按钮。 */
export function YunxiaoSyncDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const { yunxiao, listYunxiaoSpaces, syncYunxiao } = useBoardContext();
  const [spaces, setSpaces] = useState<string[] | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    setSpaces(null);
    setFailed(false);
    listYunxiaoSpaces().then(all => {
      if (!alive) return;
      setSpaces(all);
      setSelected(initialSpaces(all, rememberedSpaces(), yunxiao.spaces));
    }, () => { if (alive) setFailed(true); });   // 具体原因已由 toast 提示
    return () => { alive = false; };
  }, [open, listYunxiaoSpaces, yunxiao.spaces]);

  const sync = () => {
    rememberSpaces(selected);
    onOpenChange(false);
    void syncYunxiao(selected);
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange} size="sm" title="同步云效" description="勾选要拉取的云效项目，只导入未完成的工作项。">
      {failed ? (
        <p className="py-3 text-[13px] text-ink-3">读不到云效项目列表，稍后再试。</p>
      ) : spaces === null ? (
        <div className="space-y-1">{[0, 1, 2].map(i => <div key={i} className="h-10 animate-pulse rounded-control bg-hover" />)}</div>
      ) : !spaces.length ? (
        <p className="py-3 text-[13px] text-ink-3">云效里还没有项目。</p>
      ) : (
        <fieldset className="min-w-0">
          <legend className="sr-only">选择要同步的云效项目</legend>
          <div className="field overflow-hidden rounded-xl border border-line">
            <label className="flex h-10 cursor-pointer items-center gap-2.5 border-b border-line px-3 text-[12.5px] font-medium text-ink-2 hover:text-ink">
              <Checkbox checked={checkState(selected.length, spaces.length)} onCheckedChange={all => setSelected(all ? spaces : [])} aria-label="全选云效项目" />
              全部项目
              <span className="ml-auto font-mono text-[11px] font-normal tabular-nums text-ink-3">{selected.length}/{spaces.length}</span>
            </label>
            <div className="max-h-80 space-y-px overflow-y-auto overscroll-contain p-1">
              {spaces.map(name => (
                <label key={name} className="flex min-h-10 cursor-pointer items-center gap-2.5 rounded-lg px-2 py-2 transition-colors duration-100 hover:bg-line">
                  <Checkbox checked={selected.includes(name)} onCheckedChange={checked => setSelected(current => toggleSpace(spaces, current, name, checked))} />
                  <span className="min-w-0 break-words text-[13px] font-medium text-ink">{name}</span>
                </label>
              ))}
            </div>
          </div>
        </fieldset>
      )}
      <div className="flex justify-end gap-2 pt-4">
        <Button onClick={() => onOpenChange(false)}>取消</Button>
        <Button variant="primary" icon={<RefreshCw size={14} />} disabled={!spaces || !selected.length} onClick={sync}>
          同步 {selected.length} 个项目
        </Button>
      </div>
    </Dialog>
  );
}
