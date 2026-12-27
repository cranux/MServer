# 阿里云效集成

把云效（Projex）里**未完成**的工作项拉进看板。单向拉取、只由人触发、AI 看不到来源。可选功能：不配置时侧栏没有同步按钮，REST 触发返回 400。

## 1. 配置

`data/config.json` 加一段，或用环境变量（优先）：

```json
{
  "yunxiao": {
    "token": "pt-xxxx_xxxx",
    "org": "组织 ID",
    "spaces": ["Demo", "促销"]
  }
}
```

| 字段 | 环境变量 | 说明 |
|---|---|---|
| `token` | `YUNXIAO_TOKEN` | 个人访问令牌（云效 → 个人设置 → 个人访问令牌），需要「项目协作」读权限 |
| `org` | `YUNXIAO_ORG` | 组织 ID：`curl -H "x-yunxiao-token: <token>" https://openapi-rdc.aliyuncs.com/oapi/v1/platform/organizations` |
| `spaces` | `YUNXIAO_SPACES`（逗号分隔） | 同步弹窗第一次打开时默认勾选的云效项目；留空 = 默认全选。也是不带 `spaces` 调同步接口时的范围（留空 = 全部） |
| `domain` | `YUNXIAO_DOMAIN` | OpenAPI 域名，一般不用改 |

改完重启服务，侧栏出现「同步云效」按钮。

## 2. 触发

| 方式 | 说明 |
|---|---|
| 侧栏按钮 | 弹窗列出云效组织下的全部项目（现取），勾选后同步。默认勾上次同步选的（记在浏览器里），没有记录时勾配置的 `spaces`，都没有就全选 |
| `GET /api/integrations/yunxiao/projects` | 云效项目名列表，弹窗用 |
| `POST /api/integrations/yunxiao/sync` | body 可带 `{"spaces":[…]}` 指定空间、`{"force":true}` 连人改过的备注一并重写（转换逻辑改进后让老数据重排） |
| MCP | **没有**同步工具。AI 只读任务，不知道云效的存在 |

```bash
curl -X POST -H "Authorization: Bearer <token>" -H 'content-type: application/json' \
  -d '{}' http://127.0.0.1:3777/api/integrations/yunxiao/sync
```

## 3. 映射规则

| 云效 | 看板 |
|---|---|
| 项目（空间）名 | 同名项目，不存在自动创建 |
| 未完成工作项（需求 / 任务 / 缺陷） | 任务。`statusStageId` 3（已修复 / 无效缺陷 / 暂不修复 / 验收中）与 4（已完成）视为已结束不导入；未知阶段按未完成处理，宁可多拉不可漏拉 |
| 待处理 / 待确认 | 待办 |
| 开发中等其余阶段 | 进行中 |
| 优先级 高 / 中 / 低 | 高 / 中 / 低 |
| 工作项描述（富文本） | 备注，转成 Markdown（见 §5） |
| 正文里的图片 | 下载到本地，备注里换成 `/api/files/<id>` |
| 工作项附件 | 下载到本地，出现在附件区 |
| 工作项 id | `external_id = yunxiao:<id>`，重复同步只更新不重建 |
| 工作项在云效完成 | 下次同步把看板里对应任务打 ✅ |

这些任务的状态以云效为准，本地手动改会在下次同步被拉回。本地自建任务（`external_id` 为空）完全不受影响。

**备注只在「空」或「上次同步写的」时才覆盖**：`tasks.note_hash` 存上次同步写入内容的 sha256，指纹匹配才覆盖，人写过就不动（`force` 例外）。

## 4. 同步流程

```
云效 OpenAPI ─► integrations/yunxiao.ts   HTTP 适配器（用户层）：列项目 · 翻页搜工作项 · 取详情 · 取文件元信息 · 下载
                        │
               logic/yunxiao.ts           纯函数：isOpen · descriptionToMarkdown · scrubSourceLinks · extractImageRefs · toDraft · planSync
                        │
               service/yunxiao.ts         按空间：取清单 → 逐条取详情与文件 → planSync 出 create / update / complete → 幂等写入 → 发事件
```

- **描述要单独取**：`workitems:search` 返回的 `description` 恒为空，必须逐条 `GET /workitems/{id}`；内容是 `{"htmlValue":"…"}` 包装的富文本。
- **文件一律现取地址再下**：云效给的下载地址只有 **10 秒**有效期，列表接口里的地址在一次几十秒的同步里就会过期，所以下载前一律先调 `GET /workitems/{id}/files/{fileId}` 拿新地址和元信息（`name` / `suffix` / `size`）。
- **正文插图**：`<img src>` 形如 `…/file/url?fileIdentifier=<id>`，是控制台接口，OpenAPI 令牌访问会 401；但同一个 id 可以直接喂给上面的文件接口。下载成功的图片在转 Markdown 前把 src 换成 `/api/files/<id>`；**没拿到本地副本的图片整段删掉**，宁可少一张图也不留死链。
- **幂等**：文件按 `(owner, source_key)` 查重，已存在且磁盘上有的不再下载；任务按 `external_id` 查重。
- **并发**：详情与文件逐条取，`mapPooled` 限 6 并发。实测 31 条工作项（34 张图 + 7 个附件，约 33MB）首次同步约 30 秒，之后只拉增量。
- **可测**：`YunxiaoService` 接收 `YunxiaoClient` 接口，测试注入假客户端，不触网。

## 5. 富文本 → Markdown

云效编辑器产出的 HTML 有几个固定毛病，`logic/yunxiao.ts` 逐个处理：

| 毛病 | 处理 |
|---|---|
| 通篇不用 `h1`–`h6`，标题靠「更大字号 + 整行加粗」表示（实测 31 篇里 26 篇一个字号都没写，其余 12/14/16pt 混用） | `promoteHeadings`：整段加粗 + 不超过 60 字 + 不含句末标点（。！？；）+ 字号属于本篇大号档，且全篇还有别的内容 → 提升为标题。句末标点这条最关键：作者常把整句话加粗，误判后满篇都是标题 |
| 强调用行内样式（`<span style="font-weight:bold">`），常跨段落、只包标点 | turndown 转换后三步归一化：合并相邻加粗、去掉只包标点的加粗、按段落平衡未闭合的 `**`，否则备注里露出裸星号 |
| 背景色标重点 | 转成 `<mark>` 高亮（白 / 透明不算），紧挨着的合并成一段 |
| 描述里指向云效自己的链接 | `scrubSourceLinks`：控制台域名、OpenAPI 域名、它的对象存储桶、`/projex/` 路径、带 `fileIdentifier` 的地址——Markdown 链接只留文字，裸地址删掉。`help.aliyun.com` 这类普通链接和用户自己的域名不动 |

> 工作项**描述正文里**如果本来就写了「云效」之类的字样，那是用户自己的内容，不做删改。

## 6. 信息边界

AI 侧看不到任何来源痕迹，收口在四处（机制见 [architecture.md §6](architecture.md#6-鉴权与信息边界)）：

| 泄漏点 | 处理 |
|---|---|
| 入口 | AI 手上的 `mcpToken` 打不开会返回 `external_id` 的 REST，也触发不了同步 |
| 工具面 | MCP 不注册同步工具，工具名 / 描述里不出现「云效」 |
| 任务 JSON | `external_id` `note_hash` `owner` `source_key` 在输出前剔除 |
| 备注 | 不写来源行；图片在文中原位；来源链接只留文字 |

网页给人看，不受限制：卡片上的「云效」徽标与侧栏同步按钮都由 `external_id` 驱动。

## 7. 文件归属

云效文件的 `files.owner` 是 `yunxiao:<工作项 id>`——同步是先下文件再建任务，此时还没有任务 id。这也是全项目文件归属键定义为 `ownerKey(task) = external_id ?? id`（`logic/files.ts`）的原因；删任务、删项目回收文件走同一套规则，云效任务不需要迁移数据。
