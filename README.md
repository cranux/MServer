# MServer

Windows 和 macOS 上的本地 Web 环境管理工具：Nginx、PHP、MySQL、Redis，一个窗口管理。
用 Rust + [Slint](https://slint.dev) 编写，原生绘制界面，不带浏览器内核，空闲时几乎不占 CPU。

## 功能

- **服务**：启动、停止、重启，一键启停，直接打开目录、配置文件和日志
- **网站**：多域名、端口、PHP 版本、备注、URL 重写模板、HTTPS、强制 HTTPS、自动写 hosts
- **软件**：安装和卸载 Nginx、PHP 5.6–8.5、MySQL、Redis、Composer、phpMyAdmin；下载进度、取消、离线安装；PHP 扩展
- **自定义程序**：把已有的服务、PHP、工具加进来，带 PHP / MySQL / PostgreSQL / Node 模板
- **工具**：编辑 hosts、重设 MySQL 密码、查看并结束占用端口的程序
- **设置**：中文 / English / Français，浅色 / 深色，六种主题色，定时重启，命令行 PHP 和 Composer，Windows 服务
- 关闭窗口后留在托盘；命令行 `mserver --service=start` / `--service=stop`

## 使用

Windows：把 `mserver.exe` 放进一个纯英文、不含空格的目录（如 `D:\MServer`）后运行，数据在旁边的 `data` 目录。
macOS：数据在 `~/MServer`；Nginx、PHP、Redis 通过 [Homebrew](https://brew.sh) 安装，需要先装好 Homebrew。

用 `--data <目录>` 或环境变量 `MSERVER_DATA` 可以指定别的数据目录。

| 服务 | 默认端口 |
|---|---|
| Nginx | 80（phpMyAdmin：888） |
| PHP x.y | 90xy，例如 8.4 是 9084 |
| MySQL | 3306，用户 `root`，密码 `root` |
| Redis | 6379 |

端口在各自的配置文件里修改。端口被占用时会显示是哪个程序，由你决定是否结束它。

PHP 5.6 需要 [Visual C++ 2012 运行库](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist)，MySQL 5.7 需要 2013，其余需要 2015–2022。

## 编译

需要 [Rust](https://rustup.rs)。Windows 上还需要 Visual Studio 的 C++ 生成工具；或者用 MinGW，把 [w64devkit](https://github.com/skeeto/w64devkit) 解压到 `.toolchain/`，然后先执行 `. scripts/env.sh`。

```sh
cargo build --release            # target/release/mserver
sh scripts/bundle-macos.sh       # macOS：dist/MServer.app
cargo test --workspace
```

`crates/core/examples/e2e.rs` 用真实安装包测试全部服务，用法见文件开头。

## 代码结构

| 位置 | 内容 |
|---|---|
| `crates/core` | 全部逻辑，不含界面：软件目录、下载安装、配置生成、进程管理 |
| `src` | 界面与逻辑之间的连接，每个页面一个文件 |
| `ui` | Slint 界面 |
| `lang` | 界面翻译；逻辑里的提示用 `msg!("中文", "English", "Français")` |

## 许可证

[PolyForm Noncommercial 1.0.0](LICENSE.md)，**禁止商业用途**。

- 可以：个人学习、研究和业余项目使用，学校、公益组织和政府机构使用；在这些用途内可以修改和分发，但要附上许可证和版权声明。
- 不可以：出售、用于商业产品或服务、在公司的经营活动中使用。商业使用需要先取得作者授权。

以上是简要说明，以许可证英文原文为准。第三方组件和下载的软件遵循各自的许可证。
