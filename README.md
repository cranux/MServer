# MServer

Windows 和 macOS 上的本地 Web 环境管理工具：Nginx、PHP、MySQL、Redis、MongoDB、Memcached、Node.js、Python、Java，一个窗口管理。
用 Rust + [Slint](https://slint.dev) 编写，原生绘制界面，不带浏览器内核，空闲时几乎不占 CPU。

## 功能

- **服务**：启动、停止、重启，一键启停，直接打开目录、配置文件和日志
- **网站**：多域名、端口、PHP 版本、备注、URL 重写模板、HTTPS、强制 HTTPS、自动写 hosts
- **软件**：安装和卸载 Nginx、PHP 5.6–8.5、MySQL、Redis、MongoDB、Memcached、Composer、uv、micromamba；下载进度、取消、离线安装；PHP 扩展（redis、mongodb、memcached、swoole、xdebug 等）
- **Node.js**：同时安装多个版本，设一个全局版本，也可以给每个项目指定版本；进入目录后 `node`、`npm`、`npx` 自动切换
- **Python**：通过 [uv](https://docs.astral.sh/uv/) 安装多个版本，已经用 uv 装好的直接列出来；全局版本和项目版本写在 uv 自己的文件里，和直接用 uv 完全一致；也能新建、选用和删除 conda 环境
- **Java**：通过 conda 安装多个版本（OpenJDK），电脑上已有的 Java 也能选用；设一个全局版本，也可以给每个项目指定版本，`java`、`javac` 等命令自动切换
- **TaskBoard**：给编码 AI 用的任务看板，AI 通过 MCP 建任务、改状态，你在浏览器里查看和调整；随 MServer 附带，安装时不用下载
- **本机软件**：自动找出电脑上已经安装的 Nginx、Apache、MySQL、MariaDB、PostgreSQL、Redis、MongoDB、Memcached，以及 Node、Python、Go、Rust、Java、PHP 等；服务可以直接启动、停止、重启。Mac 上包括 Homebrew 安装的软件，按用途分组（数据库、语言、开发工具、网络、音视频等），每组可以折叠，并通过 Homebrew 升级；随其他软件一起装上的单独放在最后一组
- **自定义程序**：把已有的服务、PHP、工具加进来，带 PHP / MySQL / PostgreSQL / Node 模板
- **工具**：编辑 hosts、重设 MySQL 密码、查看并结束占用端口的程序
- **设置**：中文 / English / Français，浅色 / 深色，六种主题色（用在按钮和选中的项目上），定时重启，命令行 PHP、Composer、Node、Python 和 Java，Windows 服务
- **AI 助手**：Claude Code、Codex、Cursor 等可以通过 MCP 或命令行使用 MServer 的全部功能：启停服务、添加网站、安装软件、修改配置、查看日志
- **版本更新**：在「关于」页检查 GitHub 上的新版本，下载、安装并重新打开
- 关闭窗口后留在托盘；命令行 `mserver --service=start` / `--service=stop`

## 使用

在 [Releases](https://github.com/cranux/MServer/releases) 下载对应系统的安装包。

**Windows**：运行 `…-setup.exe`，不需要管理员权限。安装目录要用纯英文、不含空格的路径（默认 `C:\MServer`），数据在其中的 `data` 目录。安装包没有代码签名，如果出现「Windows 已保护你的电脑」，点「更多信息 → 仍要运行」。升级时直接运行新的安装包；卸载时会保留 `data` 里的网站和数据库。

**macOS**：Apple 芯片下载 `…-apple-silicon.dmg`，Intel 芯片下载 `…-intel.dmg`，打开后双击里面的 `MServer`，它会自己装进「应用程序」，替换旧版本，再推出磁盘映像；也可以自己拖进去。程序没有经过苹果公证，第一次打开会被拦下：到「系统设置 → 隐私与安全性」点「仍要打开」。「应用程序」里有几份 MServer 时（例如拖的时候选了「保留两者」），打开最新的一份，旧的会移到废纸篓。0.3.1 及更早的版本不会这样做，只能自己拖，并选择「替换」。数据在 `~/MServer`；Nginx、PHP、Redis 通过 [Homebrew](https://brew.sh) 安装，需要先装好 Homebrew。Homebrew 里已经有的会直接使用，只另外生成一份 MServer 的配置；在 MServer 里卸载时，不会删除不是由它安装的程序。MySQL 使用官方安装包：macOS 14 及以上是最新版，macOS 13、12 是官方最后支持的旧版（macOS 12 没有 MySQL 8.4）。Homebrew 已不再为 Intel Mac 提供编译好的软件，在 Intel Mac 上安装和升级会现场编译，可能需要很久。

**更新**：在「关于」页点「检查更新」，有新版本时会下载并核对校验值，然后点「安装并重启」。更新期间正在运行的 Nginx、MySQL 等服务不受影响，数据也不变。只在点按钮时才联网检查。Mac 上如果没有权限替换「应用程序」里的 MServer，会打开下载好的磁盘映像，由你自己拖进去。0.3.0 及更早的版本没有这个按钮，需要手动安装一次新版本。

用 `--data <目录>` 或环境变量 `MSERVER_DATA` 可以指定别的数据目录。

| 服务 | 默认端口 |
|---|---|
| Nginx | Windows：80，macOS：8080（HTTPS 默认分别是 443、8443） |
| PHP x.y | 90xy，例如 8.4 是 9084 |
| MySQL | 3306，用户 `root`，密码 `root` |
| Redis | 6379 |
| MongoDB | 27017，初始没有密码，只接受本机连接 |
| Memcached | 11211，没有密码，只接受本机连接，缓存 64 MB |
| TaskBoard | 3777，只接受本机连接，网页和 MCP 各用一个 token |

端口在各自的配置文件里修改。端口被占用时会显示是哪个程序，由你决定是否结束它。

PHP 5.6 需要 [Visual C++ 2012 运行库](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist)，MySQL 5.7 需要 2013，其余需要 2015–2022。

MongoDB 用官方安装包；Intel 和 AMD 处理器要支持 AVX（2011 年以后的大多支持）。macOS 14 及更早的系统只能用 7.0，8.0 和 9.0 需要 macOS 15。安装包里没有命令行工具 `mongosh`，需要时到 [MongoDB 官网](https://www.mongodb.com/try/download/shell) 下载。

Memcached 没有官方的 Windows 版本，用的是 [nono303/memcached](https://github.com/nono303/memcached) 的编译版，下载后会核对校验值；macOS 上通过 Homebrew 安装。它本身没有配置文件，启动参数写在 MServer 生成的 `memcached.conf` 里，一行一个，改完重启生效。

Windows 上的 Swoole 扩展支持 PHP 8.2–8.5，更早的 PHP 没有官方的 Windows 版本。Swoole 服务要在终端里用 `php` 命令运行，不经过 Nginx 的 PHP。

### TaskBoard

在「软件」页安装，在「服务」页启动，然后点「打开」，会用浏览器打开看板并自动登录。它需要 Node.js 22 或更高版本：优先用全局版本，其次是 MServer 安装的最新版本，最后是电脑上原有的；都没有时，先到「Node.js」页安装一个。

让编码 AI 接入时，在「服务」页点 TaskBoard 卡片上的「…」，选「复制 MCP 配置」，即可复制标准的 `mcpServers` 配置（默认地址 `http://127.0.0.1:3777/mcp`，请求头 `Authorization: Bearer <mcpToken>`；`mcpToken` 保存在 `config.json` 里，同一个菜单可以打开它）。

- 任务、附件和配置都在数据目录的 `taskboard` 里，卸载时保留。备份或换电脑时复制这个目录即可。
- 以前单独运行过 TaskBoard 的，先停掉它，把它的 `data` 目录里的内容复制到数据目录的 `taskboard`，再从 MServer 启动；token 和端口不变，浏览器和 AI 的设置都不用改。
- 更新 MServer 后，重启 TaskBoard 就会用上新版本。

看板的用法、MCP 工具、云盘备份和云效同步见 [taskboard/README.md](taskboard/README.md)。

### Node 版本

在「Node.js」页安装版本并点「在终端中使用」，之后新开的终端就会按当前目录选择版本，先找到的优先：

1. 在 MServer 里给这个目录（或它的上级目录）指定的版本
2. 目录或上级目录里的 `.node-version`、`.nvmrc`
3. 全局版本

都没有时，使用电脑上原来的 Node。

这些原有的 Node（官网安装包、Homebrew、Vite+ 等）也会列在「Node.js」页，同样可以设为全局版本或指定给项目；它们升级后，选择仍然有效。`.node-version`、`.nvmrc` 要求的版本先在 MServer 安装的里面找，没有再用它们。nvm 安装的不列出，仍由 nvm 自己切换。

每个版本的全局 npm 包互相独立（自己改过 npm 的 `prefix` 时，仍然用你设置的位置）。

### Python 版本

Python 都由 uv 安装、卸载和选择，MServer 不另存一份：

- 电脑上已有 uv（0.8 及以上）就直接用它，它装过的版本会全部列出；没有的话，在「Python」页点「安装 uv」，MServer 会装一个自己用的。
- 点版本卡片上的「设为全局」，相当于 `uv python pin --global`；给项目选版本，会写入项目目录的 `.python-version`，uv 和 pyenv 也认这个文件。项目的 `pyproject.toml` 不允许的版本，uv 会拒绝。
- uv 项目可以没有 `.python-version`：`pyproject.toml` 里写了 `requires-python` 时，由 uv 选出合适的版本，和 `uv run` 用的一致；「Python」页会显示成「3.12.13 (pyproject.toml)」。`requires-python` 通常是一个范围，要固定用某个版本，再给项目选版本。项目外层目录里的 `.python-version`，和 uv 一样只在同一个工作区里算数。
- 在终端里用 uv 安装或选择的版本，回到「Python」页就能看到。
- 点「Python」页右上角的「uv 命令」，会列出常用的 uv 命令（初始化项目、装依赖、运行脚本等），点「复制」后到项目目录的终端里粘贴运行。

点「在终端中使用」后，新开的终端里 `python`、`python3`、`pip`、`pip3` 会按当前目录选择版本，先找到的优先：给目录（或它的上级目录）选的 conda 环境或 `.python-version`，然后是 `pyproject.toml` 的 `requires-python`，最后是全局版本；都没有时，使用电脑上原来的 Python。激活了虚拟环境或 conda 环境时，用的是激活的那个。

uv 安装的 Python 不允许用 `pip install` 直接装包，这是 uv 的规定：先建虚拟环境（`uv venv` 或 `python -m venv .venv`），再在里面安装。

卸载一个版本前，会列出正在使用它的项目和 `uv tool` 安装的工具。

### conda 环境

「Python」页的「conda 环境」一栏会列出电脑上 conda 的全部环境，和 uv 的版本一样可以设为全局，也可以只给某个项目用。

- Miniconda、Anaconda、Miniforge、mamba、micromamba 都能识别。都没有时，点「安装 conda」，MServer 会装一个自己用的 [micromamba](https://mamba.readthedocs.io)，环境放在数据目录的 `conda` 里。
- 「新建环境」可以选 Python 版本，会一起装上 pip；软件包来自 conda-forge，不使用 Anaconda 的 defaults 频道。
- 选用环境只记在 MServer 里，不修改 conda 的设置，也不影响 `conda activate`。
- 删除环境会连同里面装过的包一起删除，动手前会列出正在使用它的项目。conda 的 base 环境不能在这里删除。

### Java 版本

「Java」页的版本由 conda 安装，每个版本是一个单独的环境（如 `java-21.0.2`）；没有 conda 时同样会先装 micromamba。电脑上原有的 Java 也会列出来，可以设为全局版本或指定给项目。

点「在终端中使用」后，新开的终端里 `java`、`javac`、`jar` 等命令会按当前目录选择版本，先找到的优先：

1. 在 MServer 里给这个目录（或它的上级目录）指定的版本
2. 目录或上级目录里的 `.java-version`、`.sdkmanrc`
3. 全局版本

都没有时，使用电脑上原来的 Java。`.java-version` 里写的版本没有安装时，会用同一个大版本的 Java。

MServer 不修改系统的 `JAVA_HOME`。Maven、Gradle 会优先用它，如果它和全局版本不同，「Java」页会提示；没有设置时，它们用的就是上面选择的版本。

Windows 的路径不能超过 260 个字符，而 Java 的软件包里有很长的文件名，所以 conda 的目录不能太深；放不下时会直接提示，不会装到一半。

### 本机软件

- 扫描只读取信息，不移动、不修改已有的软件。结果会保存，点「重新扫描」更新。
- 重启一个不是由 MServer 启动的服务时，会沿用它原来的启动参数。
- Windows 系统服务由系统启停，需要管理员权限时会弹出确认。
- Homebrew 安装的服务用 `brew services` 启停，用 `brew upgrade` 升级。其他方式安装的软件，MServer 不负责升级。
- 每个软件都可以卸载，动手前会先说明会发生什么：
  - 有卸载程序的交给它：Homebrew、Windows 登记的卸载程序、Scoop、rustup；uv 安装的 Python 交给 uv。
  - nvm 安装的 Node 和免安装的软件（解压即用的 Nginx、Redis 等），整个目录移到回收站或废纸篓，可以找回。
  - 正在运行的服务会先停止；数据库停不下来时，不会强行结束。
  - 分不清哪些文件属于它时，MServer 不会动手，只说明原因。

### AI 助手

在「设置 → AI 助手」打开「允许 AI 助手控制 MServer」（默认关闭），AI 助手就能做窗口里能做的事：启停服务，添加和修改网站，安装软件和 PHP 扩展，读写配置文件、查看日志，选择 Node、Python、Java 版本等。它操作的就是正在运行的 MServer，窗口里会立刻显示结果。

- **接入**：MServer 是一个通用的 MCP 服务器，任何支持 MCP 的 AI 助手都能用，启动命令是 `MServer.exe mcp`。在「接入 AI 助手」一栏点「复制配置」，得到标准的 `mcpServers` 配置，Cursor、Claude Desktop、Claude Code、Cline、Windsurf、Gemini CLI 等可以直接粘贴到 MCP 设置里；配置格式不同的（例如 Codex），把它发给 AI 助手，让它自己添加。
- **只能填网址的程序**：用设置里显示的地址（默认 `http://127.0.0.1:9393/mcp`），点「复制（含令牌）」得到带令牌的配置。改了端口要重新复制。
- **不支持 MCP 的助手**：用命令行 `mserver call <工具> [参数]`，不带参数时列出全部工具。「技能」一栏可以把使用说明 `SKILL.md` 添加到 Claude Code，或保存到别的助手的目录；也可以运行 `mserver skill [<目录>]`。

通过命令接入时，如果 MServer 没有运行，会在托盘里启动它，不打开窗口；关掉 AI 助手后，服务照常运行。

- 只接受本机连接，每个请求都要带上随机生成的令牌，来自网页的请求一律拒绝。
- 网站目录由 AI 助手自己读写；在 MServer 这边，它只能读写数据目录、服务和网站的配置文件与日志，以及 hosts。
- 删除网站、卸载软件等操作不会再弹出确认框。给 AI 助手的说明要求它动手前先问你，多数 AI 助手默认也会请你批准每一次操作。

## 编译

需要 [Rust](https://rustup.rs)。Windows 上还需要 Visual Studio 的 C++ 生成工具；或者用 MinGW，把 [w64devkit](https://github.com/skeeto/w64devkit) 解压到 `.toolchain/`，然后先执行 `. scripts/env.sh`。

```sh
sh scripts/bundle-taskboard.sh   # 可选：打包 TaskBoard，需要 Node 22.12 以上
cargo build --release            # target/release/mserver
pwsh scripts/package-windows.ps1 # Windows：dist 里的安装程序，需要 Inno Setup
sh scripts/bundle-macos.sh       # macOS：dist 里的 dmg
cargo test --workspace
```

没有先打包 TaskBoard 时照样能编译，只是编译出来的 MServer 里没有它。两个打包脚本会自动先打包它。

`crates/core/examples/e2e.rs` 用真实安装包测试 Nginx、PHP、MySQL 和 Redis，`mongodb.rs` 测试 MongoDB 和 Swoole，`memcached.rs` 测试 Memcached 和它的 PHP 扩展，`python.rs` 测试 uv 和 Python 版本切换，`conda.rs` 测试 conda 环境和 Java 版本切换，`taskboard.rs` 测试 TaskBoard 的安装、启动、接口和更新，`local.rs` 测试 Node 版本切换和本机软件的启停，用法见文件开头。

## 发布

推送一个 `v` 开头的标签，GitHub 就会自动打包并放到 Releases 页：

```sh
git tag v0.3.0
git push origin v0.3.0
```

- Windows 和 macOS 是两个独立的流程（`windows.yml`、`macos.yml`），Mac 的两种芯片也分别打包：谁先完成谁先上传，一个失败不影响其他。失败的可以在 Actions 页单独重新运行。
- 程序的版本号以标签为准。带后缀的标签（如 `v0.3.0-beta.1`）会标为预发布版。
- 平时推送代码不会触发任何 GitHub 流程。测试要到 Actions 页手动运行（Run workflow），只有推送标签才会打包和发布。

## 代码结构

| 位置 | 内容 |
|---|---|
| `crates/core` | 全部逻辑，不含界面：软件目录、下载安装、配置生成、进程管理 |
| `crates/core/shim` | `node`、`npm`、`python`、`pip`、`java` 等命令的启动器，按当前目录选择版本；编译时嵌入主程序 |
| `taskboard` | TaskBoard 的源码（TypeScript、React），打包后在编译时嵌入主程序 |
| `src` | 界面与逻辑之间的连接，每个页面一个文件 |
| `src/agent` | AI 助手的接口：MCP（本机 HTTP 和标准输入输出）、`mserver call`、技能说明 |
| `ui` | Slint 界面 |
| `lang` | 界面翻译；逻辑里的提示用 `msg!("中文", "English", "Français")` |

## 许可证

[PolyForm Noncommercial 1.0.0](LICENSE.md)，**禁止商业用途**。

- 可以：个人学习、研究和业余项目使用，学校、公益组织和政府机构使用；在这些用途内可以修改和分发，但要附上许可证和版权声明。
- 不可以：出售、用于商业产品或服务、在公司的经营活动中使用。商业使用需要先取得作者授权。

以上是简要说明，以许可证英文原文为准。第三方组件和下载的软件遵循各自的许可证。
