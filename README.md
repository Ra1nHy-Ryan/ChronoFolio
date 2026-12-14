# ChronoFolio · 日有页

[![release v0.1.0](https://img.shields.io/badge/release-v0.1.0-243447?style=flat-square)](https://github.com/Ra1nHy-Ryan/ChronoFolio/releases/tag/v0.1.0)
[![license MIT](https://img.shields.io/badge/license-MIT-329447?style=flat-square)](LICENSE)
[![Windows x64](https://img.shields.io/badge/Windows-x64-0078D4?style=flat-square)](#开始使用)
[![Rust Edition 2024](https://img.shields.io/badge/Rust-2024-E5A276?style=flat-square)](#从源码构建)
[![GPUI 0.3.10](https://img.shields.io/badge/GPUI-0.3.10-635BEB?style=flat-square)](https://crates.io/crates/gpui-pre/0.3.10)
[![Ely 0.2.0](https://img.shields.io/badge/Ely-0.2.0-7928CA?style=flat-square)](https://crates.io/crates/ely-core/0.2.0)

**ChronoFolio 是一款按日期整理的本地 Markdown 日记应用。** 每天可以写一篇主日记、几篇随手记，也可以只记录心情。日记保存在本机，离线也能搜索全文、整理任务、回顾过去。

[使用说明](docs/guide.md) · [主要功能](#主要功能) · [从源码构建](#从源码构建) · [开源致谢](THIRD_PARTY.md)

## 为什么叫 ChronoFolio

**Chrono** 指时间，**Folio** 取书中一叶纸的意思。中文名「日有页」表达的是同一个想法，**把日子一页页收成册**。早晨写下计划，午后随手记一条灵感，晚上再回到同一天写总结。它们可以分开保存，也能按日期一起翻阅。

![ChronoFolio 主窗口，左侧「收藏」紧邻「今日」，右侧为湖景封面和主日记](docs/desktop.png)

<details>
<summary>查看紧凑窗口下的布局</summary>

![ChronoFolio 紧凑窗口，月历折叠后仍可直接访问收藏和日志本](docs/desktop-compact.png)

</details>

## 开始使用

解压 Windows x64 便携包到可写目录，运行 `ChronoFolio.exe`。本地开发工作区的便携副本在 `portable/ChronoFolio.exe`。日志和设置都保存在 EXE 旁的 `data/`。升级前请先退出并备份整个目录，再替换 EXE。一个目录同时只允许一个写入会话。

## 主要功能

| 想做的事 | 操作 |
| --- | --- |
| 写日记、补记 | 点日历选日期，在右侧直接输入。F2 新建当天的独立日志，Ctrl+Shift+N 跳过默认模板。 |
| 随手记下现在 | F12 唤起[快速窗口](docs/desktop-p43.png)，Ctrl+Enter 提交。默认独立保存，也能追加到主日记。 |
| 设置记录习惯 | Ctrl+, 打开[记录设置](docs/desktop-p44.png)，可调整自动保存、快速记录、全局热键和每日备份。 |
| 整理与填写属性 | F5 管理日志本，F8 选本和标签，F7 收藏，Ctrl+Shift+P 填写[每日与单篇属性](docs/desktop-p45.png)。 |
| 阅读、写作与附件 | F4 切换阅读，F6 专注，Ctrl+Shift+E 打开[实时分栏](docs/desktop-p5.png)，Ctrl+Shift+A 导入本地附件。 |
| 查找与跟进 | Ctrl+K 或 F3 [搜索全文](docs/desktop-search.png)，回车定位。Ctrl+Shift+T [汇总任务](docs/desktop-p6.png)，勾选会写回原文。 |
| 回看一段时间 | Ctrl+Shift+R 查看[往年同日](docs/desktop-anniversary.png)、周、月和[年度回顾](docs/desktop-p8.png)。 |
| 导出与找回 | Ctrl+Shift+B 打开[数据管理](docs/desktop-p7.png)，可备份、校验、恢复、查看回收站、导出或重建索引。 |

## 使用模板

F1 打开[模板管理](docs/desktop-p42.png)，F2 新建，输入名称后按 Enter。例如写入 `# {{date}} 复盘` 和 `{{time}} · {{notebook}}`。F4 预览，F5 保存，选择日志本后 F7 指定或取消默认模板。新建空白记录时，也可按 F10 选用模板。模板更新不会改写已有日志。

## 管好自己的数据

- 默认停顿约 800 毫秒保存。主窗口会暂存最近的未提交正文，发生意外退出后可在[草稿恢复](docs/desktop-p9.png)中另存。快速窗口的草稿恢复可单独开启。
- 原文件发生外部更改时，保留编辑内容，可以另存为独立日志或确认后重读原文件。任务位置失效时，请刷新原文。
- SQLite 索引可重建。记得把 ZIP 备份复制到其他设备。日志、索引、恢复快照和备份均未加密。完整迁移、恢复目录及格式说明见[使用指南](docs/guide.md)。

## 文件结构

[开发交接](docs/handoff/README.md) · [版本验证](docs/handoff/verification.md) · [产品决策](docs/handoff/decisions.md) · [架构](docs/architecture.md)

| 路径 | 职责 |
| --- | --- |
| [crates/chronofolio-core](crates/chronofolio-core/) | 日期、日志模型、Markdown 解析和任务识别 |
| [crates/chronofolio-storage](crates/chronofolio-storage/) | 文件读写、SQLite 索引、备份与恢复 |
| [crates/chronofolio-desktop](crates/chronofolio-desktop/) | GPUI 与 Ely 桌面界面、Windows 快捷键、图标与构建资源 |
| [scripts](scripts/) | Windows 窗口回归、Release 构建、许可收集和打包校验 |
| [docs](docs/) | 使用指南、架构、界面截图与验收记录 |
| [prototype](prototype/) | 独立的 HTML 交互原型 |
| [licenses](licenses/) | 上游许可补充文件及其来源、版本和校验值 |

根目录的 `Cargo.toml` 定义工作区，`Cargo.lock` 固定依赖版本。运行时的 `data/`、开发产物 `target/` 和本地便携副本 `portable/` 均由 Git 忽略。

## 从源码构建

使用 Windows x64、PowerShell 7、Rust MSVC、Visual Studio C++ 工具和 Windows SDK。首次构建需要下载锁定依赖。启动前确保当前构建输出目录旁没有需要保留的个人数据。

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo test --workspace --locked --offline
# 开发时可运行 cargo run --locked --offline -p chronofolio-desktop
./scripts/build-release.ps1
./scripts/package.ps1
./scripts/verify-package.ps1 -Archive target/dist/ChronoFolio-0.1.0-windows-x64.zip
```

正式包生成于 `target/dist/`，包含 EXE、使用说明和许可清单，另附 ZIP 的 SHA-256 文件。本次交付的程序包和独立源码包也保存在 `portable/packages/`。打包不会读取便携工作区的个人数据，也不会覆盖已有同名包。原型在 [prototype](prototype/ChronoFolio.html)，Rust 构建无需 Node.js。

Release 脚本默认离线构建，静态链接 MSVC 运行库。打包还需 Rust 标准库版权文档，可用 `rustup component add rust-docs` 补齐。详细步骤见[工程手册](docs/handoff/engineering.md)。

## 许可与致谢

ChronoFolio 原创代码、文档与新生成的[湖景封面](crates/chronofolio-desktop/assets/lake.jpg)采用 [MIT 许可](LICENSE)。历史截图中的旧封面及第三方内容另见[素材说明](THIRD_PARTY.md)。

感谢 GPUI、Ely、Lucide、SQLite、pulldown-cmark 等项目的维护者。详见[开源项目与许可](THIRD_PARTY.md)。
