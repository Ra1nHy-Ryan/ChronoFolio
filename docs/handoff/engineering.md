# 工程接手与验证

[交接首页](README.md) · [技术决策](decisions.md) · [架构和数据流](../architecture.md) · [逐项验收](next.md) · [本次执行结果](verification.md)

## 先确认源码和数据位置

默认开发分支为 `main`。接手时先核对工作区状态和远程地址，归档前确认需要保留的文件均已提交。

```powershell
git status -sb
git ls-files
git remote -v
git check-ignore portable/ChronoFolio.exe portable/data/session.lock target/debug/ChronoFolio.exe
git -c core.quotepath=false ls-files --cached --others --exclude-standard
```

源码应包含根目录清单、Cargo.lock、.gitignore、README、crates、docs、prototype、scripts 和 licenses。排除 target、portable、个人 data、PDB 与 prototype/node_modules。原型只用于对照设计，Rust 程序不依赖 Node.js。

**日志需单独保护。** 用户数据存放在所运行的 EXE 同级 `data/`，包含 `.chronofolio/` 和所有附件。升级前退出并备份整个目录，可提前从数据页生成和校验工作区 ZIP，另存到其他设备。如果直接运行过开发构建，先检查 `target/debug/data`、`target/release/data` 和 `target/x86_64-pc-windows-msvc/release/data`，再决定是否清理构建目录。测试脚本只在全新隔离副本中操作。

## 构建环境

使用 Windows x64、PowerShell 7.2 或更高版本、Rust MSVC、Visual Studio C++ 生成工具和 Windows SDK。构建 Windows 资源需要资源编译器。打包还会读取本地 Rust 标准库版权文档与许可证。首次联网获取锁定依赖后，后续步骤均可离线执行。

```powershell
rustc -Vv
cargo -V
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo build --locked --offline -p chronofolio-desktop
```

[桌面包](../../crates/chronofolio-desktop/Cargo.toml) 同时依赖 core、storage，storage 也依赖 core。升级图形依赖时核对 `cargo tree -d --locked --offline` 和 Cargo.lock，确保 Ely、GPUI 及平台实现没有混用不同来源的类型。

## Rust 检查

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo clippy --workspace --all-targets --all-features --locked --offline -- -D warnings
cargo test --workspace --all-features --locked --offline
```

以下三项标记为 ignored，需要在可交互的 Windows 会话中单独运行。一个测试短暂注册并释放热键，一个在临时目录创建 NTFS 联接检查路径保护，一个生成 500 篇合成日志测量索引与查询。不要与热键窗口脚本同时抢占组合键。第二条命令可单独取得优化构建的计时。

```powershell
cargo test --workspace --all-features --locked --offline -- --ignored --nocapture --test-threads=1
cargo test --release -p chronofolio-storage --locked --offline index::tests::index_benchmark -- --exact --ignored --nocapture
```

## 原生窗口验证

```powershell
cargo build --locked --offline -p chronofolio-desktop --features visual-test
./scripts/verify-windows.ps1 -Visual
```

[总入口](../../scripts/verify-windows.ps1) 在每组结束后复核输入 EXE 的 SHA-256。脚本把它复制到 `target/smoke-*` 下新建的目录，工作目录故意与 EXE 目录不同。测试仅向本次启动的窗口投递消息。采样所在进程的子进程并检查正常退出。异常退出场景仅终止脚本刚刚启动的测试进程。系统热键测试在组合已被其他程序占用时会停止，避免干扰已有注册。

| 脚本 | 主要核对项 |
| --- | --- |
| [journal-smoke.ps1](../../scripts/journal-smoke.ps1) | 中文全文、回车定位、立即继续编辑、CRLF 原样保留。可视构建增加分栏、图片导入、任务勾选与失效跳转、回顾及截图。 |
| [settings-smoke.ps1](../../scripts/settings-smoke.ps1) | 关闭定时保存、快窗追加主窗口未提交正文、原文件头与重启。可视构建覆盖设置、属性编辑与未保存保护。 |
| [data-smoke.ps1](../../scripts/data-smoke.ps1) | 每日备份去重、关闭清理、快速恢复开关、模板提交受阻和文件占用重试。可视构建增加异常退出、恢复、两种导出、回收站与索引重建。 |
| [resilience.ps1](../../scripts/resilience.ps1) | 注册与释放、关闭次序、显示器枚举、窗口尺寸、外部编辑和快照。可视构建增加占用重试与换键、组字取消与上屏、冲突副本。 |
| [smoke.ps1](../../scripts/smoke.ps1) | 主日记、独立日志、旧稿、分类、双窗口、新建模板及默认模板，校验 1,500 行长文保存和重启。 |
| [ime-smoke.ps1](../../scripts/ime-smoke.ps1) | 仅限可视构建。对照 Windows IMM 与 Ely 光标坐标，覆盖翻页、尺寸、专注、长模板、快窗、长文分栏和中文表情选区。在快窗和分栏模拟 96、144、192 DPI 的窗口消息。使用内存粘贴，不操作系统剪贴板。 |

测试版 F9 会在隔离副本下输出 PNG。其他按键驱动组合键、选择、数据页和坐标检查，部分测试需特定工作目录名称及样例文件。不要将 `visual-test` 构建作为日常程序。默认构建和完整测试构建的覆盖深度不同，实际操作与未测硬件见[验证记录](verification.md)。

### 跨版本迁移

[迁移脚本](../../scripts/upgrade-smoke.ps1) 单独使用两个可信版本的 EXE。在隔离副本里用旧版写入主日记、收藏、独立日志和快速记录。把这份样例工作区复制到含中文、空格和表情的新目录，检查新版首次打开、同目录第二个实例的写入保护、续写、重启、索引及旧目录不变。脚本不读取输入 EXE 旁的个人日志。源码 ZIP 不包含二进制文件，本次交接留存的旧版位于本机 target 下。

```powershell
./scripts/upgrade-smoke.ps1 -PreviousExecutable target/ChronoFolio-P4.3.exe -Executable portable/ChronoFolio.exe
```

## 构建及核验便携包

```powershell
./scripts/build-release.ps1 -Jobs 4
$package = ./scripts/package.ps1
$package | Format-List
./scripts/verify-package.ps1 -Archive $package.Archive -Smoke
```

[构建脚本](../../scripts/build-release.ps1) 使用 Release 优化、锁定依赖及本机路径重映射。显式指定 Windows x64 目标，把 MSVC 运行库静态链接到目标程序。输出为 `target/x86_64-pc-windows-msvc/release/ChronoFolio.exe`。普通的 `cargo build --release` 会使用不同的输出目录及链接设置。

[资源脚本](../../crates/chronofolio-desktop/build.rs) 生成七种尺寸的叶片图标和 VERSIONINFO。[打包脚本](../../scripts/package.ps1) 检查 PE 架构、GUI 子系统、运行库导入、版本、测试特性残留和本地路径。只打包 EXE、[用户指南](../guide.md)、依赖声明及许可文件，顺序与时间戳固定。

[许可收集](../../scripts/notices.ps1) 使用 Windows 目标的默认特性 Cargo 依赖图、Rust 文档、SQLite 声明及 Lucide 许可。原始 crate 缺少声明文件时，按[来源记录](../../licenses/third-party/provenance.json)核对版本和补充文件的 SHA-256。项目 MIT 正文也随包收录。新生成的湖景封面随项目采用 MIT 许可。

[解包验证](../../scripts/verify-package.ps1) 先比较 ZIP 与同名 `.sha256`，核对目录、条目、时间戳、声明链接、EXE 和指南，再按需对解压后的 EXE 执行五组默认窗口测试。它针对当前工作树的构建产物设计。检查收到的文件时，同时比对可信来源中的哈希。散列不能证明发布者身份。

打包不会覆盖已有同名 ZIP。复核相同输入是否产生相同压缩包，可另选新目录。

```powershell
$again = ./scripts/package.ps1 -OutputDirectory (Join-Path target ([guid]::NewGuid().ToString('N')))
if ($again.SHA256 -cne $package.SHA256) { throw '压缩包不一致' }
```

日常升级时，确认旧程序已退出，备份旧 EXE 和数据。保留原来的 `data/`，只替换 `portable/ChronoFolio.exe`，再用 `Get-FileHash` 与本次验证过的 Release 对比。交付 ZIP 的副本位于 `portable/packages/`，以免清理 target 时一起丢失。

## 代码与文件格式速查

| 入口 | 职责 |
| --- | --- |
| [main.rs](../../crates/chronofolio-desktop/src/main.rs) · [编辑滚动](../../crates/chronofolio-desktop/src/editor_scroll.rs) · [草稿](../../crates/chronofolio-desktop/src/drafts.rs) | 启动及关闭、选日、flush、同日刷新、滚动跟随、重读与冲突另存。 |
| [快窗](../../crates/chronofolio-desktop/src/quick.rs) · [热键](../../crates/chronofolio-desktop/src/hotkey.rs) · [设置](../../crates/chronofolio-desktop/src/hub.rs) | 复用、提交、追加、关闭保护、热键线程和页面切换。 |
| [模板管理](../../crates/chronofolio-desktop/src/templates.rs) · [分类](../../crates/chronofolio-desktop/src/organization.rs) · [属性](../../crates/chronofolio-desktop/src/fields.rs) | 独立表单、默认模板、标签筛选和字段编辑。 |
| [源码样式](../../crates/chronofolio-desktop/src/syntax.rs) · [阅读](../../crates/chronofolio-desktop/src/reader.rs) · [附件导入](../../crates/chronofolio-desktop/src/attachments.rs) | 文本位置、排版缓存与附件发布。 |
| [浏览](../../crates/chronofolio-desktop/src/browsing.rs) · [任务](../../crates/chronofolio-desktop/src/tasks.rs) · [回顾](../../crates/chronofolio-desktop/src/review.rs) · [数据管理](../../crates/chronofolio-desktop/src/workspace.rs) | 后台索引与查询、任务回写、统计和作业状态。 |
| [存储入口](../../crates/chronofolio-storage/src/lib.rs) · [元数据](../../crates/chronofolio-storage/src/metadata.rs) · [字段](../../crates/chronofolio-storage/src/properties.rs) | 会话锁、逐级路径检查、按日读取、文件基线、配置和 YAML 往返。 |
| [索引](../../crates/chronofolio-storage/src/index.rs) · [快照](../../crates/chronofolio-storage/src/recovery.rs) · [备份](../../crates/chronofolio-storage/src/backups.rs) · [导出](../../crates/chronofolio-storage/src/export.rs) · [回收站](../../crates/chronofolio-storage/src/trash.rs) | 重建、内容校验、恢复重试、防覆盖和导出边界。 |

磁盘树见[用户指南](../guide.md#目录速查)。新文件以单独一行的三个短横线包围 YAML。新建时写入 id、kind、date、time 和 notebook。按目录及文件名识别所属日期和类型，文件头需能读出 `HH:MM` 或 `HH:MM:SS` 格式的 time。默认日志本 ID 为 `default`。自定义字段使用 UUID，改名不会重写历史记录。

跨日浏览若看不到某条记录，先核对日期目录、文件名、编码和 YAML。索引异常可从数据页重建。重建不会修复或删除原始日志，丢失原文需要从备份或回收站找回。
