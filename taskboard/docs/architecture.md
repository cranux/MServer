# TaskBoard 技术架构

> 当前实现的权威说明。交互式总览图见 [architecture-diagram.html](architecture-diagram.html)（规范 `diagrams/taskboard.architecture.json`，用 archify 生成）。云效集成单独见 [yunxiao.md](yunxiao.md)，部署见 [deploy.md](deploy.md)。

## 1. 一个进程、三个入口

```
                     ┌──────────────────────── taskboard 进程 ────────────────────────────┐
  MCP 客户端 ─MCP─► │  /mcp            Streamable HTTP（无状态）                          │
                     │      │                                                              │
  浏览器 ───REST───► │  /api/*          REST ──┐                                           │
         ◄──SSE───── │  /api/events            ├─► Service（唯一写库入口）─► SQLite         │
         ◄──文件──── │  /api/files/:id         │         │                    data/files/  │
         ◄──静态──── │  /                web/dist        └─ EventBus ─► SSE 推给所有网页    │
                     └────────────────────────────────────────────────────────────────────┘
```

MCP 与 REST 共用同一份 Service、同一个进程，所以 AI 的写入能立刻通过 SSE 推给网页。代价是 AI 调工具要传项目名（进程不知道 AI 的工作目录），用「项目不存在自动创建」+ 在项目说明文件中写明项目名来抵消。上公网只是在前面加一层 HTTPS 反代，代码不变。

平时由 MServer 启动：`server/scripts/bundle.mjs` 把后端合成一个 `main.js`，连同网页和 SQLite 模块压成 `bundle/<系统>-<架构>.zip`，编译时嵌入 MServer（`crates/core/src/taskboard.rs` 负责解压、选 Node 和启动）。压缩包里的目录层级与仓库一致，所以 `main.ts` 找 `web/dist` 的方式不用变。MServer 传入两个环境变量：`TASKBOARD_HOME` 指定数据目录，`TASKBOARD_HIDE_SECRETS=1` 让启动信息不含 token 和密码。

## 2. 分层与目录

严格三层，调用单向向下；Store 与外部适配器是被业务层调用的「基座」。

| 层 | 目录 | 职责 | 禁止 |
|---|---|---|---|
| 用户层 | `http/` `mcp/` | 鉴权、参数校验、错误翻译、SSE 连接、把结果翻成响应 / MCP 块；每个入口一行调 Service | 碰 Store、写业务规则 |
| 业务层 | `service/` | 唯一写库入口：取数据 → 交逻辑层算 → 写回 → 发事件；持有全部业务判定（归属、上限、状态规则） | 直接 IO、自己实现算法、格式化输出 |
| 逻辑层 | `logic/` | 纯函数：状态推导、重排、AI 文本渲染、文件归属键与上限口径、zod schema | 感知调用方、读全局、发起 IO |
| 基座 | `store/`（SQLite CRUD）· `storage/`（文件字节）· `integrations/`（外部 HTTP） | 原子读写，无业务判断 | 业务规则、事件 |

```
server/src
  logic/        types(schema · 枚举) · status(父任务状态推导) · reorder(拖拽重排) · format(AI 大纲)
                files(ownerKey · parseFileId · suffixOf · 上限 · MIME · mediaKind) · yunxiao(映射与增量决策)
  store/        db(建表 / 迁移 / 触发器) · projects · tasks · files
  storage/      blobs(data/files 下的字节：save / read / size / delete)
  integrations/ yunxiao(云效 OpenAPI 适配器) · backup(WebDAV / Dropbox 上传·列目录·下载·删除) · dropbox-oauth(PKCE 授权地址 · 授权码换 Refresh token)
  service/      errors(AppError) · events(EventBus) · projects · tasks · files(FileService) · yunxiao · index(装配)
  http/         auth · routes(REST + SSE) · files(文件下载) · app(错误翻译 + 静态托管)
  mcp/          server(工具注册 · 信息边界) · route(无状态 transport)
  config.ts     data/config.json 与环境变量
  main.ts       装配并监听
```

云盘备份还包含 `logic/backup`（配置 schema、命名、保留 3 份、每日时间策略）、`store/backup`（项目事务快照）、`storage/backup-archive`（附件快照和流式 ZIP）、`storage/backup-settings`（原子配置/状态持久化）、`service/backup`（单飞编排与安全错误）、`service/backup-scheduler`（每 30 秒检查本机时区计划）和 `service/dropbox-auth`（Dropbox PKCE 离线授权：一次性 state、10 分钟有效，换到的 Refresh token 只交给备份设置保存）。`GET /api/backup/dropbox/callback` 是 `/api/*` 下唯一免 Bearer 的备份路径，回调后 303 跳回 `/?backup=dropbox-<结果>`，地址只带固定结果。备份上传前由 `storage/backup-crypto`（`.tbbak`：scrypt 派生密钥、AES-256-GCM 分块，文件头格式在 `logic/backup-crypto`）加密，密码来自 `config.json` 的 `backupPassword`。恢复由 `service/backup-restore` 编排：下载或接收上传 → 解密 → `storage/backup-reader`（yauzl，只读 manifest 与列出的附件）→ `logic/backup-restore`（manifest 校验、覆盖或新建计划、冲突判定）→ `store/restore`（单事务整体替换）。接口为 `/api/backup/restore/*`；云盘备份列表由服务端记在 `backup-state.json`（`logic/backup` 的 `recordRemoteList`，按云盘目录摘要区分），`GET /backup/restore/remote` 只返回记住的列表，`POST /backup/restore/remote/refresh` 才重新列目录，备份成功时用它清理旧备份时列到的结果更新。具体流程与用户设置见 [backup.md](backup.md)。

业务层内部按职责拆文件：`TaskService` 是用户层看到的门面，文件相关规则全在 `FileService`，`TaskService` / `ProjectService` 只转发或编排。前端没有独立业务层（业务都在服务端）：`web/src/api` 是外部适配器，`useBoard` 是唯一的数据编排点。

## 3. 数据模型

```
Project 1──N Task 1──N Task（子任务，仅一层）
                 │
                 └── files.owner = ownerKey(task)
```

| 表 | 关键字段 |
|---|---|
| `projects` | `id`(nanoid 10) · `name`(唯一) · `created_at` |
| `tasks` | `id` · `project_id` · `parent_id`(可空) · `title` · `note`(Markdown) · `status` · `priority` · `source` · `position` · `created_at` · `updated_at` · `completed_at` · `external_id`(外部来源，唯一，可空) · `note_hash`(上次同步写入内容的指纹) |
| `files` | `id`(21 位随机，同时是访问凭证) · `owner`(归属键) · `source_key`(与 owner 联合唯一) · `name` · `suffix` · `size` · `kind`(`attachment` / `image`) · `created_at` |

- `status` ∈ `todo` / `doing` / `done`；`priority` ∈ `high` / `medium` / `low`（默认 medium）；`source` ∈ `ai` / `human`
- 「子任务只一层」由触发器 `tasks_one_level` 在数据库层保证；项目 → 任务 → 子任务的删除级联由外键 `ON DELETE CASCADE` 保证
- `external` 不是表字段，是列表接口现算的：项目里存在 `external_id` 以 `yunxiao:` 开头的任务即为真。云效按名字认项目（`ensure(space.name)`），改了名下次同步会照旧名重建一个项目连任务一起翻倍，所以这类项目禁止改名
- `files` 与任务之间没有外键：`owner` 是字符串键（见 §5.1），文件回收由业务层做
- `position` 是同一 `(project_id, parent_id)` 组内的序号，拖拽后整组重排为 0..n-1
- 老库启动时补列（`external_id`、`note_hash`），`ALTER TABLE` 必须排在依赖新列的索引之前

### 状态规则（`logic/status.ts` + `service/tasks.ts`）

| 情形 | 结果 |
|---|---|
| 子任务全 done | 父任务 done，写 `completed_at` |
| 子任务全 todo | 父任务 todo |
| 其余（有 doing 或部分 done） | 父任务 doing |
| 直接把有子任务的父任务设 done | 级联把所有子任务设 done |
| 直接把有子任务的父任务设 todo / doing | 拒绝：`PARENT_STATUS_DERIVED`(409) |
| 任务离开 done | 清空 `completed_at` |
| 删除子任务 / 给已完成的父任务加子任务 | 重算父任务状态 |

## 4. 接口契约

### REST（`/api`，`Authorization: Bearer <token>`）

| 方法 | 路径 | 说明 |
|---|---|---|
| GET / POST | `/projects` | 列表（含顶层任务计数与 `external` 标记）／创建 |
| PATCH | `/projects/:id` | 改名；`external` 的项目拒绝改名（400） |
| DELETE | `/projects/:id` | 级联删任务，回收全部文件 |
| GET | `/projects/:id/tasks` | 任务树（顶层任务 + `children`） |
| POST | `/tasks` | `{project, title, note?, priority?, parent_id?, source?}`，项目自动创建 |
| PATCH / DELETE | `/tasks/:id` | 改／删（含子任务与文件） |
| POST | `/tasks/:id/move` | `{status?, before_id?}`，`before_id: null` = 放到末尾 |
| GET / POST | `/tasks/:id/files` | 附件列表／上传（multipart：`file` 必填，`kind=attachment|image`），201 返回 `{id,name,size,url}` |
| DELETE | `/tasks/:id/files/:fid` | 删一个文件；不属于该任务 → 404 |
| GET | `/integrations` | 云效是否已配置及空间列表 |
| GET | `/integrations/yunxiao/projects` | 云效组织下全部项目名，供同步弹窗勾选 |
| POST | `/integrations/yunxiao/sync` | 触发同步，`{"spaces":[…]}` 指定项目，`{"force":true}` 连人改过的备注一并重写 |
| GET / PUT | `/backup` | 备份状态 / 保存配置：提供商、项目 ID 数组 `projectIds`、目录、每日时间 `HH:mm`、启用开关；兼容旧 `projectId` 输入，数组去重排序；密码/token 只写不读，返回是否已保存的标志 |
| POST | `/backup/run` | 将已保存的所有选中项目合并为单个 ZIP 上传云盘，成功后只保留该实例同项目组合最近 3 份；单项目沿用 manifest v1，多项目 manifest v2 |
| GET | `/events` | SSE |

`/api/files/:id`（文件下载）不走 Bearer，见 §5.3。

错误统一 `{"error":{"code","message"}}`：

| code | HTTP | 触发 |
|---|---|---|
| `VALIDATION` | 400 | 参数不合法、JSON 解析失败、项目重名、`kind` 非法、文件超 50MB（业务层判定） |
| `NOT_FOUND` | 404 | 项目 / 任务 / 文件不存在，或文件不属于该任务 |
| `PARENT_STATUS_DERIVED` | 409 | 手动设置派生状态 |
| `BACKUP_BUSY` | 409 | 已有备份运行时再次启动或修改备份配置 |
| `BACKUP_FAILED` | 502 | 快照、上传、确认、清理或运行状态保存失败；错误不包含云盘凭据 |
| `PAYLOAD_TOO_LARGE` | 413 | 上传请求体超 50MB（HTTP 层提前拦下，不把大包读进内存） |
| —— | 401 | 无 token 或 token 错误 |

SSE：连接建立发 `event: ready`，每 15 秒 `event: ping` 保活，任何写操作后推 `{"type":"changed","project_id":"…"}`，网页收到后重拉该项目。事件不补发：网页每次收到 `ready`（首次连上与每次重连）都把项目列表和当前项目整体重拉一遍，断线期间的写入因此不会漏；浏览器放弃重连时（见第 9 节）由 `useLiveChanges` 重建连接，间隔 3 秒起、连续失败翻倍、封顶 30 秒；任何时刻只有一条连接、最多一个待重连的定时器。

### MCP（`/mcp`，Streamable HTTP）

每个请求新建 server + transport，Services 共享——无状态，多个客户端不会争用会话。十个工具的用途见 README；工具错误以 `isError` + 文本返回，便于 AI 自行纠正。两点随部署模式变化：`get_task` 里文件引用的形态，以及 `upload_file` 是否注册（§5.4）。

工具面按「AI 的上下文是稀缺资源」设计：

| 工具 | 约束 | 理由 |
|---|---|---|
| `list_tasks` | 默认最多 50 条顶层任务，返回里写明还剩多少 | 一个项目涨到几百条时，一次调用不该把整个项目灌进上下文；截断提示里点明 `status` / `priority` / `top_level_only` / `limit` 四种收窄方式 |
| `list_tasks` 的 `priority` / `top_level_only` | 过滤打在**顶层任务**上 | 状态由子任务推导，按子任务过滤会让父任务的出现与否变得难以解释 |
| `search_tasks` | 标题 / 备注的 `LIKE` 子串，跨项目，默认 20 条 | 「那条任务叫什么 / 在哪个项目」原本要 `list_projects` + 逐项目 `list_tasks`；按当前量级（百条）`LIKE` 扫全表是微秒级，不值得上 FTS5 |
| 只读工具不建项目 | `list_tasks` / `search_tasks` 都不 `ensure` | 只读动作不该有副作用。项目刚被改名时 AI 手里还是旧名字，这时该回一句「没有叫 X 的项目，现有的是…」让它自己纠正，而不是凭空多出一个空项目；建项目只由 `create_tasks` 负责 |

## 5. 文件

### 5.1 归属

`files.owner` 由 `logic/files.ts` 的 `ownerKey(task) = task.external_id ?? task.id` 唯一定义。云效任务是 `yunxiao:<工作项 id>`（同步是先下文件再建任务，所以不能用任务 id），本地任务是任务 id。`detail` / `attach` / `detach` / 回收都调它，没有第二套规则。上传的 `source_key` 就是文件 id；云效文件的 `source_key` 是云效的文件 id，用于查重。

### 5.2 存储

字节落在 `data/files/<id>.<扩展名>`（`storage/blobs.ts`；老数据可能没有扩展名，读时两种名字都认）。扩展名来自文件名（`logic/files.ts` 的 `suffixOf`，`weird.` 这类算没有），落盘前只保留字母数字。带扩展名落地是为了让本机的工具（编辑器、AI 的读文件能力）直接认出类型。

### 5.3 进与出

```
网页附件区 / 编辑器粘贴拖入 ─┐
REST POST /tasks/:id/files    ├─► TaskService.attach ─► FileService.attach（≤50MB → 落盘 → 写行；写行失败收回 blob）
MCP upload_file（仅本机）      ┘
云效同步 ────────────────────────► YunxiaoService（下载 → 写行，同一张 files 表）

GET /api/files/:id ─► TaskService.file(id) ─► 流式返回
```

`/api/files/:id` 不走 Bearer：网页里的 `<img>` 带不了请求头，21 位随机 id 本身就是凭证。响应带 `Content-Security-Policy: sandbox` 与 `X-Content-Type-Options: nosniff`，SVG / HTML 之类不在内联白名单里的类型强制 `attachment` 下载——上传文件不会变成同源脚本执行面。元信息缺后缀时按魔数嗅探 MIME。

### 5.4 AI 怎么看

| 模式 | `get_task` 里的文件引用 | AI 怎么看 | `upload_file` |
|---|---|---|---|
| 本机（未配 `publicUrl`） | `data/files/<id>.<ext>` 绝对路径 | 直接读文件 | 提供；拒绝 `data/` 目录内的路径，读入前先查大小 |
| 远程（配了 `publicUrl`） | `<publicUrl>/api/files/<id>` | 调 `read_file` | 不注册 |

`read_file` 的「能不能内联给 AI」是 `FileService.read` 的业务判定：图片（png/jpg/gif/webp）≤5MB 原样 base64，文本（txt/md/csv/json/log）≤1MB，其他类型或超限抛错，MCP 层只负责把内容翻成 image / text 块并在错误后附上当前模式下的下载地址。不缩放图片：按需取图不会撑爆上下文，缩放反而丢批注细节。

`upload_file` 读的是服务器本机磁盘，只对与服务同机的 AI 有意义；远程模式若保留它，MCP token 就等于「读服务器任意文件」的权限，两步（`upload_file` 挂上 `config.json`，`read_file` 读回）就能拿到网页 token，所以远程干脆不注册。备注里库存 `/api/files/<id>`，给 AI 时按模式换成路径或公网地址，AI 写回时两种形态都被 `parseFileId` 认出并换回。

### 5.5 回收与上限

删任务（含子任务）和删项目（含全部任务）都回收文件：`FileService.forget(tasks)` 在调用方事务内删 files 行并返回它们，事务提交后 `FileService.purge` 清磁盘。磁盘删除失败只记日志——库已提交，不能回滚。

| 上限 | 值 | 定义处 |
|---|---|---|
| 单文件上传 | 50MB | `FileService.attach`；HTTP `bodyLimit` 与 MCP 的 `statSync` 预检只是提前失败 |
| `read_file` 图片 | 5MB | `FileService.read` |
| `read_file` 文本 | 1MB | `FileService.read` |

## 6. 鉴权与信息边界

首次启动生成两把 32 字节随机 token 存 `data/config.json`：`token` 管 `/api/*`，`mcpToken` 管 `/mcp`，互不通用（老配置启动时自动补上 `mcpToken`）。鉴权中间件同时接受 `?token=`（为 `EventSource` 不能带请求头而设，对所有受保护路径都有效）。静态资源不拦（页面本身不含数据）。服务默认只监听 `127.0.0.1`，公网流量经反代进来。

这是一道「不让顺手拿到」的边界，不是安全隔离：同一台机器上有 shell 的进程仍能读 `data/config.json` 或 SQLite。本机模式的 `upload_file` 能读本机任意文件（`data/` 除外），所以 `mcpToken` 在本机 ≈ 进程用户的文件读取权，与本机 shell 的能力一致；远程模式不注册该工具，两把 token 的边界才真正成立。

AI 应当只看到「任务」，不该看到任务从哪来：

| 泄漏点 | 处理 |
|---|---|
| 入口 | `mcpToken` 打不开会返回 `external_id` 的 REST，也触发不了同步 |
| 工具面 | MCP 不注册任何集成方的工具，工具名 / 描述里不出现集成方名字 |
| 任务 JSON | `mcp/server.ts` 的 `clean()` 递归剔除 `external_id` `note_hash` `owner` `source_key`，所有工具输出都过这一层 |
| 备注内容 | 不写来源行；图片在文中原位；描述里指向来源系统的链接只留文字（见 [yunxiao.md](yunxiao.md)） |
| 网页 | 不受限制，卡片上的来源徽标与同步按钮由 `external_id` 驱动 |

## 7. 前端

```
web/src
  api/            client(fetch + token + ApiError，JSON 与 multipart 共用一层) · events(SSE 订阅) · types
  features/
    auth/         TokenGate：首次输入 token，401 时退回
    projects/     ProjectSidebar
    board/        useBoard（唯一数据编排）· Board（头部 / 筛选 / 快捷键）
                  KanbanView + Lane（泳道：抬头 + 三格 + 添加行）+ SubtaskCard · TaskCard + SortableCard
                  ListView + TaskRow（子任务缩进行）· SubtaskPopover（子任务详情，贴着卡片 / 行）
                  Inspector（检视面板，只认根任务，可放大成居中弹窗）· TaskFields（字段体，面板与弹层共用）
                  DeleteTask · AddSubtask · Attachments（附件区）
                  ProgressRail（三色进度轨）· NewTaskDialog
                  dnd(拖拽换算纯函数) · tree(定位 / 计数纯函数) · glyph(状态文案与色) · StatusIcon(圆形状态图标)
  components/ui/  Button · Input · Label · Segmented · Dialog · Tooltip · Avatar · Lightbox
                  NoteEditor → RichEditor（懒加载）· EditorMode
  lib/            cn · time · color · plainText · useMediaQuery · shortcut（单键快捷键是否该响应）
  styles.css      设计令牌 + 精修类 + Markdown / 编辑器样式
```

- **useBoard**：拉取、乐观更新、错误提示（toast）、SSE 刷新、URL 与 localStorage 同步。组件只调它，不直接碰 `api`。暴露给组件的方法引用稳定（`useCallback`），可以安全放进 effect 依赖。项目列表与任务树的刷新都经 `lib/coalesce`：同时只跑一个，跑着时再被触发只在结束后补跑一次，所以 AI 连写几百次，网页的在途请求也是每类最多一个，结果按发出顺序落地；拉树途中切了项目，旧项目的树不落地。任务树每拉到一次新数据 `revision` 加一，不在树里的数据（附件列表）随它重拉。页面里的任何轮询 / 重连都要守住这一条：开多久都不能越积越多。
- **拖拽**：`@dnd-kit`；`dnd.ts` 的 `resolveDrop` / `applyMove` 是纯函数，认得整棵树，看板与列表共用。投放区两种：`col:<状态>`（未拆分任务的三列）和 `cell:<父任务 id>:<状态>`（泳道里的一格）。只在同一个父任务下重排——子任务落到别的泳道、落到根任务上，或把有子任务的父任务拖去换状态，都返回 `null`（服务端也会 409）。`applyMove` 只动被拖的那一条，父任务的推导状态等服务端回话。
- **子任务不进检视面板**：面板永远显示根任务（打开的是子任务就显示它的父任务），子任务的详情贴着它自己的卡片 / 行弹出（radix Popover，开着才挂载，TipTap 不白背）。两处用的是同一个 `TaskFields`，所以备注草稿与 AI 改动的冲突处理只有一份实现。
- **备注编辑器**：TipTap v3，`RichEditor` 经 `React.lazy` 拆成独立 chunk。内容始终以 Markdown 存取，人和 AI 写的备注互通。粘贴 / 拖入图片用 ProseMirror 的 `handlePaste` / `handleDrop`（源码模式用 textarea 的 paste / drop）：`lib/transferImages` 先取图片文件，没有文件时把 HTML `<img>` 或纯文本里的 `data:image/…;base64` 还原成文件（飞书、微信、部分网页和截图工具只给这种），粘贴 / 拖入的当下就把字节读进内存（拖进来的可能是截图缩略图、微信给的临时文件，拖完即被系统删掉），一律上传成功后才在光标处插入，base64 不进备注；图文混排时文字照常粘贴，图片传完接在后面。失败只提示一次（由 `useBoard` 统一报错）。工具栏「图片」是菜单：上传图片 / 输入图片地址。新建任务时文件还无处可挂：编辑器先插 `blob:` 地址预览，`useBoard.createTask` 先建任务（临时地址不入库）、再逐张上传、最后把正式地址写回备注；没传上去的图从备注去掉并提示。图片预览由 `Lightbox` 承担：Esc 关闭、左右翻页、点图分档放大到铺满窗口并可滚动。
- **设计系统**（`styles.css`，视觉 v4「柔和 · 便当格」）：令牌 `--bg/--panel/--card/--line/--ink*/--accent/--todo/--doing/--done/--p-*/--col-*/--field/--track/--thumb/--hover` 浅色为基础、深色跟随系统覆盖，经 `@theme inline` 暴露给 Tailwind；材质类 `.surface` `.surface-hover` `.surface-selected` `.track/.thumb` `.field` `.popover` `.btn-primary` `.stagger` `.hairline-b` 在 `@layer components`；字体 Plus Jakarta Sans + JetBrains Mono（等宽只用于 ID / 代码 / 计数）；网页状态用圆形图标 `StatusIcon`（待办空心、进行中半实心、完成带勾），AI 文本输出仍用 `[ ]` / `[~]` / `[x]`；`prefers-reduced-motion` 下动效全关。新组件优先复用材质类，不手写 border / bg / shadow。

## 8. 测试

| 层 | 方式 |
|---|---|
| logic | vitest 单测：状态推导全分支、重排边界、AI 大纲渲染、文件归属 / id 解析 / 后缀 / 上限口径、云效富文本转换 |
| store + service | 内存 SQLite：级联、拒绝规则、事件发出、项目自动创建、附件上传 / 删除 / 回收 / 读取策略、云效同步（假客户端，不触网） |
| http | `app.request()` 打每个端点，含 401 / 400 / 404 / 409 / 413 与 SSE、multipart 上传 |
| mcp | MCP SDK Client + InMemoryTransport：十个工具、两种部署模式下的文件引用、信息边界 |
| web | 纯函数 vitest 单测（`features/board/tree.ts` 定位 / 计数、`dnd.ts` 投放判定与乐观重排、`draft.ts` 草稿跟随库值、`lib/coalesce.ts` 刷新合并）；UI 用 Playwright（本机 Chrome）做交互与视觉核对，见 `scripts/shot.mjs` |

`pnpm test` = 服务端 33 个文件 / 439 条 + 网页 14 个文件 / 90 条，全部在内存库与临时目录里跑，无需启动服务。端到端验证用独立空实例（临时 `TASKBOARD_HOME`），不碰真实数据目录。

## 9. 决策与坑

| 决策 | 理由 |
|---|---|
| 单进程而非 stdio 代理 | 少一个进程，远程零改动；代价（要传项目名）用自动建项目抵消 |
| MCP 无状态 | 每请求独立 transport，避免多客户端会话冲突 |
| 顶层任务才计入项目计数 | 子任务进度在泳道抬头单独显示，避免大任务拆得细就显得进度虚高 |
| 子任务留在看板上，不进检视面板 | 面板一次只装得下一条，子任务进去就看不见兄弟和父任务的全貌；泳道让「这个父任务还剩什么」一眼可见，详情用贴着卡片的弹层就够 |
| 备注存 Markdown | AI 通过 MCP 读写的是纯文本，人和 AI 用同一份数据 |
| 文件归属用字符串键而非外键 | 云效先下文件再建任务；代价是回收要业务层做，`FileService.forget/purge` 是唯一的实现 |
| AI 看图不做 OCR、不缩放 | 界面截图与脑图的意思在红框、箭头、层级里，OCR 与缩放都会丢 |
| `upload_file` 只在本机模式 | 远程时它把 MCP token 放大成服务器文件读取权 |
| 代码与数据同目录（`data/`） | 备份 / 迁移只拷一个目录；代价是必须靠 `.gitignore` 挡住二进制与凭据 |
| 放弃 shadcn CLI，直接用 radix-ui primitives | 视觉完全可控，无脚手架依赖 |

| 坑 | 处理 |
|---|---|
| TipTap 挂载后连抢两帧焦点 | `RichEditor` 用 `onFocus` + 时间窗把「非用户操作」的聚焦交还调用方（`onReady`），`NewTaskDialog` 连续几帧把焦点按回标题输入框 |
| TipTap 未挂载完成时 `editor.commands` 为 null | 同步外部内容用 `editor.chain()…run()` |
| 从 `RichEditor` 静态再导出任何东西会破坏懒加载分包 | 模式切换按钮单独放 `components/ui/EditorMode.tsx` |
| `useBoard` 返回的方法若每次渲染都是新函数 | 放进 effect 依赖的组件会随每次 SSE 刷新重拉；文件方法已 `useCallback` |
| `EventSource` 不能带 header | 鉴权中间件额外接受 `?token=` |
| 服务重启时代理（Vite 开发代理 / nginx）回 500 / 502 | 浏览器只在网络断开时自动重连，重连拿到非 SSE 响应就把 `EventSource` 永久关闭，网页从此不再实时刷新。`useLiveChanges` 见到 `CLOSED` 就退避重建（3 秒起、封顶 30 秒），重建前先关旧连接、清旧定时器 |
| 每个 SSE 事件都并发重拉 | AI 批量写入时请求随写入次数线性增长（实测 100 次写入 → 网页 216 个请求、185 个同时在途），旧响应还可能后到、覆盖新数据。刷新改经 `coalesce` 合并后同样 100 次写入只剩 9 个请求、最多 3 个在途 |
| 给老库加列时索引顺序 | `CREATE INDEX … (external_id)` 必须排在 `ALTER TABLE ADD COLUMN` 之后，否则老库启动即崩（有回归测试） |
| 同一毫秒写入的行 `updated_at` 相同 | `search_tasks` 的排序末尾加 `id` 兜底，否则结果顺序会随 SQLite 的扫描方式变化 |
| 人正在写的备注被 AI 改掉，或反过来 AI 改的被网页写回旧值 | `TaskFields` 的标题与备注草稿都记着起点（上一次采用的库值），库值变了按 `draft.ts` 的 `followRemote` 走：草稿还等于起点 → 直接换成新库值；改过 → 保留草稿，备注挂起远端版本 + 提示条，人来选。只拿草稿和新库值比会把没动过的草稿当成人改的，防抖保存随即把 AI 的改动写回旧值。`RichEditor` 因此不再看焦点：光标留在编辑器里、人切去终端让 AI 改备注，回来也看到新内容 |
| nginx 与应用上限相等 | multipart 有信封开销，正好 50MB 会被 nginx 以 HTML 页拦下；nginx 设 55m 让应用先报 JSON 413 |

## 10. 路线图

- [x] 一期：MCP + REST + SSE + 网页 · 云效同步
- [x] 二期 ①：远程部署 · 文件上传 · AI 远程看图 · 删除回收文件
- [ ] 二期：多 token / 多用户 → 任务活动日志 → 项目归档
- 待评估：给 `files` 加可空 `task_id` 列，云效同步落地后回填，让回收回到外键级联
