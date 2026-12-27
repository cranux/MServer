# 部署到公网（宝塔）

TaskBoard 是单进程 Node 服务，上公网只需要一层 HTTPS 反向代理，代码零改动。与本机运行的差别只有一个配置 `publicUrl`：它让 MCP 给 AI 的文件引用变成公网地址（AI 用 `read_file` 看图），并关掉只对同机有意义的 `upload_file`。

> 为什么不是 Vercel 之类 Serverless：数据是一个 SQLite 文件加本地文件目录，需要持久磁盘；SSE 长连接也受函数时长限制。

## 服务器

1. 准备：Node ≥ 22，`corepack enable`（拿到 pnpm）。better-sqlite3 用预编译二进制，常见 Linux x64 无需编译工具。
2. 拉代码并构建：
   ```bash
   git clone https://github.com/cranux/MServer /www/wwwroot/mserver && cd /www/wwwroot/mserver/taskboard
   pnpm install --frozen-lockfile && pnpm build
   ```
3. 宝塔 →「网站」→「Node 项目」→ 添加：
   - 项目目录 `/www/wwwroot/mserver/taskboard`，启动命令 `node server/dist/main.js`
   - 环境变量 `TASKBOARD_PUBLIC_URL=https://tb.example.com`
   - 端口 3777。服务默认只监听 `127.0.0.1`，公网流量全部经反代进来（`host` / `TASKBOARD_HOST` 可改，公网部署不需要）
4. 首次启动看项目日志，记下「网页 token」与「MCP token」（也可直接看 `data/config.json`）。
5. 宝塔 →「网站」→ 添加站点 `tb.example.com`（任意类型，只用它做反代）→「反向代理」→ 目标 `http://127.0.0.1:3777`，发送域名 `$host`。
6. 在该反代配置文件（站点设置 → 配置文件，或 `/www/server/panel/vhost/nginx/proxy/tb.example.com/*.conf`）的 `location /` 里追加：
   ```nginx
   proxy_http_version 1.1;
   proxy_set_header Connection "";
   proxy_buffering off;          # SSE (/api/events) 与 MCP 流式响应不能被缓冲
   proxy_read_timeout 3600s;     # 长连接不被 60s 默认超时切断
   client_max_body_size 55m;     # 略大于服务端的 50MB，让超限由应用返回 413 JSON 而不是 nginx 的 HTML 页
   ```
7. 站点 →「SSL」→ Let's Encrypt 申请并开启「强制 HTTPS」。
8. 防火墙只放行 443（和 80 给证书验证），**不要放行 3777**。

更新版本：`git pull && pnpm install --frozen-lockfile && pnpm build`，然后在 Node 项目里重启。

## 客户端

将以下信息填入支持 Streamable HTTP 的 MCP 客户端配置：

```text
URL: https://tb.example.com/mcp
Authorization: Bearer <MCP token>
```

网页：`https://tb.example.com/?token=<网页 token>`。

## 远程模式与本机模式的差别

| | 本机（未配 `publicUrl`） | 远程（配了 `publicUrl`） |
|---|---|---|
| `get_task` 里的文件引用 | 本机绝对路径，AI 直接读文件 | `https://tb.example.com/api/files/<id>`，AI 调 `read_file` 取回（图片 ≤5MB、文本 ≤1MB） |
| `upload_file` | 提供 | **不提供**：它读服务器本机磁盘，对远程 AI 没有意义，保留则 MCP token 等于读服务器任意文件的权限 |
| 往任务里放文件 | 网页 / REST / `upload_file` | 网页附件区、编辑器粘贴，或 `POST /api/tasks/:id/files` |

## 备份与迁移

只需拷走 `data/`（`config.json` + `taskboard.db` + `files/`）。

自动项目备份在网页「云盘备份」配置：坚果云 / 自定义 WebDAV / Dropbox、勾选一个或多个项目和每日时间，所选项目合并为单个 ZIP，上传后远端每个项目组合保留 3 份，见 [backup.md](backup.md)。时间使用服务所在机器的时区，进程需要持续运行。公网部署使用 Dropbox 时，在 Dropbox 应用登记 `<publicUrl>/api/backup/dropbox/callback` 作为回调地址（必须是 HTTPS）。云盘备份已加密，密码是 `config.json` 的 `backupPassword`；迁移或重装时要连同它一起保留，否则无法恢复云盘里的备份。上传恢复文件最大 4 GiB，nginx 若要支持网页上传大备份，需相应调大 `client_max_body_size`。自动 ZIP 不包含 `config.json` 的凭据或未选项目，整体迁移仍需另外保留本地配置。

## 排错

| 现象 | 原因 | 处理 |
|---|---|---|
| 网页右上角显示离线 / 任务不实时刷新 | 反代缓冲了 SSE | 确认 `proxy_buffering off` 生效（`nginx -t && nginx -s reload`） |
| MCP 客户端连 MCP 报超时 | `proxy_read_timeout` 太短或 HTTP/1.0 | 按第 6 步补全 |
| 上传报 413 且是 nginx 页面 | nginx `client_max_body_size` 默认 1m | 第 6 步 |
| 上传报 500 且日志 `ENOSPC` / `EACCES` | `data/files` 不可写 | `chown -R www:www data` |
| AI 说 `upload_file` 不存在 | 远程模式本就没有 | 用网页或 REST 上传 |
| 直接访问 `http://IP:3777` 连不上 | 服务只监听 127.0.0.1 | 这是预期，走域名 |
