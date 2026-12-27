# @taskboard/web

看板网页：Vite + React 19 + Tailwind 4 + radix-ui + dnd-kit + TipTap。构建产物由 server 托管，开发时 vite（5173）代理 `/api`、`/mcp` 到 3777。

```
src/
  api/            client(fetch + token + ApiError，JSON 与 multipart 共用 send) · events(SSE) · types
  features/
    auth/         TokenGate
    projects/     ProjectSidebar
    board/        useBoard(唯一数据编排) · Board · KanbanView · Column · TaskCard · SortableCard
                  ListView · TaskRow · Inspector · Attachments · SubtaskList · NewTaskDialog
                  PrioritySelect · SourceBadge · Empty · dnd(纯函数) · glyph
    backup/       BackupDialog(左栏 BackupRail + 右栏 Panel 三段) · RestorePanel · DropboxConnect
                  restore · schedule · selection · backupReturn(纯函数)
  components/ui/  Button · Input · Select · MultiSelect · Checkbox · Switch · RadioCards · Segmented · Notice
                  Dialog · Tooltip · Avatar · BrandMark · Lightbox · NoteEditor(懒加载 RichEditor) · RichEditor · EditorMode
  lib/            cn(tailwind-merge：后写的冲突 class 覆盖前面的) · time · color · plainText · useMediaQuery · useMoreBelow(滚动列表底部渐隐)
  styles.css      视觉 v4「柔和 · 便当格」令牌 + @layer base / components 里的材质类 + Markdown / 编辑器样式
```

约束：

- 组件只用 `useBoard` 提供的方法，不直接调 `api`；新加到 `useBoard` 返回值里的方法用 `useCallback` 包住，组件会把它们放进 effect 依赖
- 视觉优先复用 `styles.css` 的材质类（`.surface` `.track` `.thumb` `.field` `.popover` `.fade-end` `.btn-primary` `.stagger`），不要手写 border / bg / shadow；材质类在 `@layer components`，调用方写的工具类可以覆盖它们。表面一律纯色，不加渐变、光晕、颗粒
- 任务状态一律用 `features/board/StatusIcon`（待办空心圆、进行中半实心、完成带勾），不要再写 `[ ] [~] [x]` 字形；品牌标用 `components/ui/BrandMark`
- 表单控件用 `components/ui` 的 `Select`（单选）`MultiSelect`（多选）`Checkbox` `Switch` `RadioCards`，不要用原生 `<select>` / checkbox；纯图标按钮用 `Button size="icon"`（32px）或 `"icon-sm"`（28px），不要用 `px-0` 去压文字按钮
- 颜色只用令牌（`bg-card` `text-ink-2` …），深浅两套自动切换
- 不要从 `RichEditor` 静态再导出任何东西，否则 TipTap 会被打进首屏包
- 上传失败的提示只由 `useBoard` 发一次，组件里不要再 toast
- 改完前端用仓库根的 `node scripts/shot.mjs <url> <out.png> [dark|light] [宽] [高]` 截深浅两色核对，对着独立空实例（临时 `TASKBOARD_HOME`）而不是自己的数据

命令：`pnpm dev` · `pnpm build` · `pnpm typecheck`
