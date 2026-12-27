import { ChevronLeft, ChevronRight, ExternalLink, X } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { cn } from '../../lib/cn';

interface Props { srcs: string[]; index: number; onIndex: (i: number) => void; onClose: () => void }
/** 放大档数：每点一次进一档，等比例递进，最后一档铺满窗口，再点缩回 */
const LEVELS = 2;
/** 放大态：level 当前档、width 该档的图片宽度 px；fx/fy 是点击点在图上的比例，用来把滚动定位到点的地方 */
interface Zoom { level: number; width: number; fx: number; fy: number }

/** 图片预览：Esc 关闭，左右键翻页，点背景关闭；点图片分两档放大到铺满窗口并可滚动，再点缩回。 */
export function Lightbox({ srcs, index, onIndex, onClose }: Props) {
  const src = srcs[index];
  const [zoom, setZoom] = useState<Zoom | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const go = (i: number) => { setZoom(null); onIndex(i); };
  const toggleZoom = (e: React.MouseEvent<HTMLImageElement>) => {
    e.stopPropagation();
    const level = ((zoom?.level ?? 0) + 1) % (LEVELS + 1);
    if (!level) return setZoom(null);
    const img = e.currentTarget, box = scroller.current!, r = img.getBoundingClientRect();
    // fit = 整图刚好放进窗口的比例，cover = 铺满窗口的比例；第 k 档取两者之间的等比插值
    const fit = Math.min(box.clientWidth / img.naturalWidth, box.clientHeight / img.naturalHeight);
    const cover = Math.max(box.clientWidth / img.naturalWidth, box.clientHeight / img.naturalHeight);
    const width = img.naturalWidth * fit * (cover / fit) ** (level / LEVELS);
    setZoom({ level, width, fx: (e.clientX - r.left) / r.width, fy: (e.clientY - r.top) / r.height });
  };
  // 放大后把点击的位置滚到视野中央
  useLayoutEffect(() => {
    const box = scroller.current, img = box?.firstElementChild as HTMLElement | null;
    if (!zoom || !box || !img) return;
    box.scrollLeft = zoom.fx * img.offsetWidth - box.clientWidth / 2;
    box.scrollTop = zoom.fy * img.offsetHeight - box.clientHeight / 2;
  }, [zoom]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.stopPropagation(); onClose(); }
      if (e.key === 'ArrowRight' && index < srcs.length - 1) go(index + 1);
      if (e.key === 'ArrowLeft' && index > 0) go(index - 1);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [index, srcs.length, onIndex, onClose]);

  if (!src) return null;
  const nav = (to: number, icon: React.ReactNode, label: string, side: string) => (
    <button
      onClick={e => { e.stopPropagation(); go(to); }} aria-label={label}
      className={cn('absolute top-1/2 z-10 grid size-10 -translate-y-1/2 place-items-center rounded-full bg-black/40 text-white/80 backdrop-blur transition-colors hover:bg-black/60 hover:text-white', side)}
    >{icon}</button>
  );

  return (
    <div
      role="dialog" aria-modal aria-label="图片预览" onClick={onClose}
      className="fixed inset-0 z-[60] flex flex-col bg-black/85 backdrop-blur-sm animate-fade-in"
    >
      <div className="relative flex h-14 shrink-0 items-center justify-end gap-2 px-4">
        {srcs.length > 1 && (
          <span className="pointer-events-none absolute left-1/2 -translate-x-1/2 font-mono text-[12px] text-white/60">{index + 1} / {srcs.length}</span>
        )}
        <a
          href={src} target="_blank" rel="noopener" onClick={e => e.stopPropagation()} aria-label="在新标签打开"
          className="grid size-9 place-items-center rounded-full text-white/70 transition-colors hover:bg-white/10 hover:text-white"
        ><ExternalLink size={16} /></a>
        <button onClick={onClose} aria-label="关闭预览" className="grid size-9 place-items-center rounded-full text-white/70 transition-colors hover:bg-white/10 hover:text-white"><X size={18} /></button>
      </div>
      <div className="relative min-h-0 flex-1">
        <div ref={scroller} className="absolute inset-x-3 top-0 bottom-6 flex overflow-auto">
          <img
            src={src} alt="" onClick={toggleZoom}
            style={zoom ? { width: zoom.width } : undefined}
            className={cn('m-auto shrink-0 rounded-card object-contain shadow-2', zoom ? 'max-h-none max-w-none' : 'min-h-0 max-h-full max-w-full', zoom?.level === LEVELS ? 'cursor-zoom-out' : 'cursor-zoom-in')}
          />
        </div>
        {index > 0 && nav(index - 1, <ChevronLeft size={20} />, '上一张', 'left-3')}
        {index < srcs.length - 1 && nav(index + 1, <ChevronRight size={20} />, '下一张', 'right-3')}
      </div>
    </div>
  );
}
