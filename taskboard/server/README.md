# @taskboard/server

单进程后端：REST + MCP + SSE + 文件服务 + 托管网页构建产物。

```
src/
  logic/         纯函数
                 types(zod schema · 枚举) · status(父任务状态推导) · reorder(拖拽重排) · format(AI 大纲)
                 files(ownerKey · parseFileId · suffixOf · 上限口径 · MIME · mediaKind) · yunxiao(映射 · 富文本转换 · 增量决策)
  store/         SQLite 原子 CRUD：db(建表 / 迁移 / 触发器) · projects · tasks · files
  storage/       blobs(data/files 下的字节：save / read / size / delete)
  integrations/  yunxiao(云效 OpenAPI 适配器：列项目 · 搜工作项 · 取详情 · 取文件 · 下载)
  service/       业务规则与事件
                 errors(AppError) · events(EventBus) · projects · tasks(门面) · files(FileService：归属 / 上传 / 删除 / 回收 / 读内容)
                 yunxiao(同步编排) · index(装配)
  http/          auth(Bearer / ?token=) · routes(REST + SSE) · files(文件下载) · app(错误翻译 + 静态托管)
  mcp/           server(工具注册 · clean 信息边界) · route(无状态 Streamable HTTP)
  config.ts      data/config.json 与环境变量（token · mcpToken · port · host · publicUrl · yunxiao）
  main.ts        装配并监听（默认 127.0.0.1:3777）
```

约束（改动前必读）：

- Service 是唯一写库入口；http / mcp 每个入口一行调 Service，不碰 store / storage
- 逻辑层是纯函数，不 import service / store，不做 IO
- 文件的所有规则（归属键、50MB 上限、可内联的类型与大小、回收顺序）只在 `service/files.ts`；`TaskService` / `ProjectService` 只转发或编排，HTTP 与 MCP 只翻译
- 回收文件分两步：`FileService.forget` 在事务内删行，事务提交后 `purge` 清磁盘；新增删除路径必须沿用
- 任何写操作后必须 `events.emit(project_id)`，否则网页收不到实时更新
- 业务错误一律抛 `AppError`，由 `http/app.ts` 统一翻译成 `{error:{code,message}}`
- MCP 是给 AI 的面：输出一律经 `mcp/server.ts` 的 `clean()`，新增内部字段要同时加进 `INTERNAL`；工具名 / 描述里不出现集成方的名字；只对同机有意义的工具（`upload_file`）在远程模式不注册
- 外部集成分三段：`integrations`(HTTP) → `logic`(映射与增量决策，纯函数) → `service`(编排写入)，客户端以接口注入，测试不触网
- 改数据库表结构时，迁移（ALTER TABLE）必须排在依赖新列的索引之前

命令：`pnpm dev`（tsx watch）· `pnpm test`（vitest，内存 SQLite + 临时目录）· `pnpm typecheck` · `pnpm build`

接口、数据模型、文件与鉴权见 [../docs/architecture.md](../docs/architecture.md)。
