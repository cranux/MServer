# TaskBoard

给编码 AI 用的任务看板。支持 MCP 的编码 AI 通过 MCP 建任务、改状态、做完打 ✅；人打开网页实时旁观、拖拽调整、往任务里放文件，AI 再把文件读回去看。

```
┌─ taskboard 进程（Node + Hono，一个端口）───────────────────────┐
│  /mcp            MCP Streamable HTTP          ◄── MCP 客户端   │
│  /api/*          REST（Bearer token）          ◄── 网页          │
│  /api/events     SSE 实时推送                  ──► 网页          │
│  /api/files/:id  文件（21 位随机 id 即凭证）    ◄── 网页 / AI     │
│  /               看板网页（React 构建产物）                      │
│  data/           taskboard.db · files/ · config.json            │
└─────────────────────────────────────────────────────────────────┘
```

单进程：AI 的写入经同一份业务层落库，再由 SSE 推给所有打开的网页。要改代码先读 [docs/architecture.md](docs/architecture.md)。

## 启动

TaskBoard 是 MServer 的一部分：在「软件」页安装，在「服务」页启动，点「打开」就会登录好。数据在 MServer 数据目录的 `taskboard` 里，本文说的 `data/` 就是它；由 MServer 启动时，日志不打印 token。

改代码，或者要单独部署到服务器时，直接在这个目录里运行：

```bash
pnpm install
pnpm build
pnpm start          # 默认 http://127.0.0.1:3777
```

首次启动生成两把 token 写入 `data/config.json`，并在终端打印：

| token | 能开什么 | 给谁 |
|---|---|---|
| `token` | `/api/*`（REST、SSE、上传）与网页 | 人：终端打印的网页地址已带上它 |
| `mcpToken` | 只有 `/mcp` | AI：注册 MCP 时用它 |

分开是为了让 AI 手上那把打不开 REST——REST 给网页用，会带上任务来源等内部字段。两把 token 生成后不再变化。

开发模式 `pnpm dev`（先在 MServer 里停掉 TaskBoard，两者用同一个端口）：server 用 tsx watch，web 用 vite（5173 端口，`/api` 与 `/mcp` 代理到 3777）。

## 接入 MCP 客户端

将以下信息填入支持 Streamable HTTP 的 MCP 客户端配置：

```text
URL: http://127.0.0.1:3777/mcp
Authorization: Bearer <mcpToken>
```

部署到公网后把 URL 换成 `https://<域名>/mcp`（见 [docs/deploy.md](docs/deploy.md)）。然后在你的项目说明文件里加一句，AI 就会自觉用它：

> 本项目在 TaskBoard 中的项目名为 `my-app`。开始一项工作前用 `create_tasks` 把计划建成任务（大步骤可带 `parent_id` 拆子任务），进行中用 `update_task` 标记 `doing`，做完用 `complete_task` 打 ✅，用 `list_tasks` 查看剩余。

## MCP 工具

| 工具 | 作用 |
|---|---|
| `list_projects` | 项目列表与 todo / doing / done 计数 |
| `list_tasks(project, status?, priority?, top_level_only?, limit?)` | 任务大纲（id、优先级、子任务进度、备注首行摘要）；默认最多列 50 条顶层任务，超出会写明还剩多少；项目名不存在时列出现有的项目，不会创建 |
| `search_tasks(query, project?, limit?)` | 跨项目按标题 / 备注检索（大小写不敏感子串），带上所属项目；子任务同时给出父任务标题。用于「那条任务叫什么 / 在哪个项目」 |
| `get_task(id)` | 单条任务全文：`note` 是完整 Markdown，图片按原位置内联；`attachments` 单独列文档 / 压缩包。文件引用本机部署给绝对路径，配了 `publicUrl` 给公网地址 |
| `read_file(file)` | 按 id 或 `get_task` 里看到的地址读一个文件：图片返回图片块（≤5MB），文本返回文本（≤1MB），其他类型报错并给下载地址 |
| `upload_file(task_id, path, kind?)` | 把本机磁盘上的文件挂到任务上（`kind=image` 作正文插图，默认作附件）。**只在本机模式提供**，且拒绝 `data/` 目录内的文件 |
| `create_tasks(project, tasks[])` | 批量建任务；`parent_id` 建子任务（只一层）；来源标记为 `ai` |
| `update_task(id, title?/note?/status?/priority?)` | 改任务 |
| `complete_task(id)` | 标记完成；父任务会连同子任务一起完成 |
| `delete_task(id)` | 删除（含子任务与它们的文件） |

规则：有子任务的父任务，状态由子任务推导（全完成 → 完成，有进展 → 进行中），不能手动设为待办 / 进行中，否则返回 `PARENT_STATUS_DERIVED`。

AI 只看到「任务」，看不到任务从哪来：内部字段（来源、指纹、文件归属）在输出前剔除，MCP 里也没有任何集成方的工具。

## 网页

第一次打开需要输入 token（终端打印的地址已带 `?token=`，点开即登录），之后存在浏览器本地。

| 能力 | 说明 |
|---|---|
| 两种视图 | 看板（泳道 + 三列拖拽）／列表（按状态分组、可折叠），右上角切换，快捷键 `V`，选择会记住 |
| 实时 | AI 通过 MCP 改动后网页 1 秒内刷新（SSE），无需手动刷新 |
| 看板泳道 | **一个父任务一条泳道**：抬头是父任务（推导出的状态、进度轨 + 逐档计数、悬停出现的「全部完成」、可收起，做完的默认收起），下面三格按状态摆它的子任务。没拆子任务的任务归到最后一条「未拆分的任务」泳道，还是原来的三列卡片；整个项目都没拆过，看板就是经典三列 |
| 拖拽 | 子任务在自己泳道里横着拖改状态、格内拖动排序；未拆分任务在三列之间拖。拖不进别人家的泳道；有子任务的父任务不能靠拖改状态（状态由子任务推导） |
| 检视面板 | 宽屏常驻右侧，窄屏变抽屉，**只管根任务**：改标题、状态、优先级、备注、附件，复制任务 id，看创建 / 更新 / 完成时间。有子任务的父任务，这里只显示推导出来的状态，不给改。标题栏的「弹窗编辑」把当前任务放大到居中弹窗，只管这一次，弹窗里可以收回侧栏 |
| 子任务 | 就在看板上：点状态图标循环 待办 → 进行中 → 完成；**点卡片在它旁边弹出详情** —— 标题 / 状态 / 优先级 / 备注 / 附件 / 删除，和普通任务一模一样；待办格末尾回车连着加下一条。未拆分的卡片悬停有「＋ 子任务」，加第一条它就变成一条泳道。列表视图里子任务缩进挂在父行下面，点一行开同一个弹层 |
| 备注编辑器 | 所见即所得（标题、列表、任务清单、代码块、表格、链接、图片、高亮），底层存 Markdown，可切到源码模式；停止输入 0.9 秒自动保存。**AI 在你正打字时改了同一条备注，不会盖掉你写的字**，只在下面出一条提示条，由你选留谁的版本 |
| 附件区 | 每个任务都有：点「上传」或把文件拖进来；行尾悬停出现删除；图片 / PDF / 文本在新标签打开，其余下载 |
| 编辑器里的图片 | 粘贴截图、从网页 / 飞书 / 微信复制的图片，或拖入图片文件，即上传并插到光标处（Markdown 模式同样可以）；工具栏「图片」菜单可上传图片或输入图片地址；新建任务时先本地预览，点「创建任务」后随任务上传。点图片弹出预览（← → 翻页、Esc 关闭、点图分档放大） |
| 筛选 | 关键词搜索（≥768px 就有）、优先级（≥1024px）、来源 AI / 人（≥1400px） |
| 快捷键 | `N` 新建任务 · `V` 切换视图 · `Esc` 关掉子任务弹层（父任务留在面板），再按一次关闭面板 · `⌘/Ctrl + Enter` 提交新任务。在输入框、备注编辑器里打字或用输入法拼字时，单键快捷键不响应 |
| 来源标识 | 卡片上 `AI` = AI 建的，`云效` = 从云效导入，无标识 = 手动建的 |
| 主题 | 跟随系统深浅色 |

网址记录当前项目与任务（`?project=…&task=…`），刷新或分享链接可直达。

## 文件

文件属于任务，随任务一起消亡。进出口一共四个：

| 入口 | 谁用 | 走哪 |
|---|---|---|
| 网页附件区 / 编辑器粘贴拖入 | 人 | `POST /api/tasks/:id/files`（multipart，`kind=attachment|image`） |
| REST 直接调 | 脚本 | 同上 |
| MCP `upload_file` | 与服务同机的 AI | 读本机路径后走同一条上传 |
| 云效同步 | 人触发 | 同步时把工作项的附件与正文插图下载下来 |

- 单个文件上限 50MB；`data/files/<id>.<扩展名>` 落地；`/api/files/<id>` 提供，地址本身即凭证（网页里的 `<img>` 带不了请求头），带 CSP sandbox 与 nosniff。
- **AI 怎么看图**：本机部署时 `get_task` 给绝对路径，AI 直接读文件；配了 `publicUrl` 的远程部署给公网地址，AI 用 `read_file` 按需取回。不做 OCR——带批注的界面截图、脑图这类内容，多模态直接看比 OCR 完整。
- **回收**：删任务（含子任务）或删项目，其文件一并删掉，库里的行在事务内删、磁盘在提交后清。

## 配置

`data/config.json`（首次启动自动生成）：

| 字段 | 默认 | 说明 | 环境变量 |
|---|---|---|---|
| `token` / `mcpToken` | 随机生成 | 见「启动」 | —— |
| `port` | `3777` | 监听端口 | —— |
| `host` | `127.0.0.1` | 监听地址；公网部署靠反代，局域网直连才需要改成 `0.0.0.0` | `TASKBOARD_HOST` |
| `publicUrl` | 无 | 如 `https://tb.example.com`；填了 MCP 给 AI 的文件引用改为公网地址，且不再提供 `upload_file` | `TASKBOARD_PUBLIC_URL` |
| `yunxiao` | 无 | 云效集成，见 [docs/yunxiao.md](docs/yunxiao.md) | `YUNXIAO_TOKEN` / `YUNXIAO_ORG` / `YUNXIAO_SPACES` |

数据全在仓库里的 `data/`（已在 `.gitignore`）：`config.json`（含凭据）、`taskboard.db`（SQLite，含 WAL）、`files/`。换位置用 `TASKBOARD_HOME=/路径`；备份或迁移就是拷走这一个目录。

浏览器本地存 `taskboard.token`（登录）、`taskboard.project`（上次项目）、`taskboard.view`（视图偏好）。

## 阿里云效（可选）

把云效里未完成的工作项拉进看板：同名项目、状态与优先级映射、描述转 Markdown、附件与图片下载到本地；单向拉取，只由人触发，AI 看不到来源。配置与规则见 [docs/yunxiao.md](docs/yunxiao.md)。

## 云盘备份（可选）

点击「云盘备份」，勾选一个或多个项目，选择坚果云 / WebDAV / Dropbox，并设置每日执行时间（本机时区，默认 03:00）。每次生成一个 ZIP，包含所选项目的任务、子任务和附件；上传成功后远端每个项目组合只保留最近 3 份，也可以立即手动备份。本地服务需运行，配置凭据不上传。Dropbox 只需填 App key 并点「连接 Dropbox」授权，程序自动保存长期凭据并在每次备份时续期。备份上传前强制加密（密码在 `data/config.json` 的 `backupPassword`，启动时终端会显示，请另外保存），也可以在对话框的「从备份恢复」页从云盘或本机文件恢复项目。设置、Dropbox 首次创建应用和压缩包说明见 [docs/backup.md](docs/backup.md)。

## 部署到公网

宝塔 Node 项目 + 站点反代 + 面板 SSL，代码零改动，只多一个 `publicUrl`。步骤与 nginx 要点见 [docs/deploy.md](docs/deploy.md)。

## 开发

```bash
pnpm dev         # server(tsx watch) + web(vite)
pnpm test        # server：vitest，33 个文件 / 439 条，内存 SQLite，无需起服务
pnpm typecheck   # 两个包类型检查
pnpm build       # web 构建产物由 server 托管
pnpm bundle      # 构建并压成 bundle/*.zip，编译 MServer 时嵌入
node scripts/shot.mjs <url> <out.png> [dark|light] [宽] [高]   # 本机 Chrome 截图，视觉核对
```

端到端验证请起独立空实例（`TASKBOARD_HOME=$(mktemp -d) node server/dist/main.js`），不要对着自己的数据目录点。

| 文档 | 给谁 |
|---|---|
| [docs/architecture.md](docs/architecture.md) | 要改代码的人：分层、数据模型、接口契约、文件、鉴权、测试、决策 |
| [docs/architecture-diagram.html](docs/architecture-diagram.html) | 同一套架构的交互图（浏览器打开：四个引导视图、路径追踪、深浅色），规范在 `docs/diagrams/` |
| [docs/yunxiao.md](docs/yunxiao.md) | 接云效的人：配置、映射、同步流程、富文本转换的坑 |
| [docs/backup.md](docs/backup.md) | 配置云盘备份的人：提供商、凭据、可选时间、项目 ZIP 与保留 3 份 |
| [docs/deploy.md](docs/deploy.md) | 上公网的人：宝塔步骤、nginx、排错 |
| [server/README.md](server/README.md) · [web/README.md](web/README.md) | 两个包的目录与硬约束 |

## 路线图

- [x] 一期：MCP + REST + SSE + 网页 · 云效同步
- [x] 二期 ①：远程部署 · 文件上传 · AI 远程看图 · 删除回收文件
- [ ] 二期：多 token / 多用户 → 任务活动日志 → 项目归档
