# ChronoFolio 开发规约

适用于本仓库。先读[设计思想与产品规约](docs/design.md)，按需查[文件格式](docs/file-format.md)、[工程架构](docs/architecture.md)和[使用指南](docs/guide.md)。[文档索引](docs/README.md)列出各主题的维护位置与回归入口。使用 doc-dev 时按[任务记录说明](docs/tasks/README.md)保存进度。

## 开始前

1. 用 `git status -sb`、`git diff`、`git diff --cached` 确认分支和已有修改。只处理任务涉及的文件，不回退他人的工作。遇到目标不明确、数据有风险或合理尝试后仍受阻，说明已核对的事实、尝试和需要的决定。
2. 先确定用户操作、会读写的文件及失败时应保留的内容。涉及格式变化时，先准备能由旧版打开的样例和迁移验证，再改写入逻辑。 能独立验证的工作可拆给协作者，明确写入范围和验收依据。相互依赖的改动集中处理，合并前复核实际差异。
3. 在 Windows x64 上使用 PowerShell 7.2+、Rust MSVC、Visual Studio C++ 生成工具和 Windows SDK。用完整命令名，路径优先用 `-LiteralPath`。编辑优先使用补丁，不用 `New-Item -Force` 重建已有文件。如需 Python 工具，用 `uv` 或 `uvx`。Rust 程序无需 Node.js。
4. **不要拿个人日志做测试。** 程序按实际 EXE 所在路径找 `data/`。先检查输出目录是否有用户数据，再启动开发构建或清理 `target/`。尤其注意 `target/debug/data`、`target/release/data` 和 `target/x86_64-pc-windows-msvc/release/data`。不要对真实数据做异常退出、损坏索引或冲突注入。

## 改动放在哪里

| 位置 | 维护边界 |
| --- | --- |
| [core](crates/chronofolio-core/src/) | 日期、模板展开、Markdown 任务解析、Unicode 匹配。保持与 UI、磁盘布局解耦。 |
| [storage](crates/chronofolio-storage/src/) | 依赖 core。统一处理目录和锁、文件基线、元数据、索引、附件、备份与恢复。新写入路径复用现有保护。 |
| [desktop](crates/chronofolio-desktop/src/) | GPUI 窗口、Ely 编辑器、快捷键和作业状态。主窗与快窗共享 `Arc<DataDir>`，同一目录只有一个写入会话。 |
| [prototype](prototype/) | 原始交互设计参考。验证实际应用请运行 Rust 桌面程序。 |

依赖由 `Cargo.lock` 锁定。当前使用 `ely-core 0.2.0`、`gpui-pre` 和 `gpui-pre-platform 0.3.10`。曾遇到上游示例使用另一套版本和 Git 补丁。升级时运行 `cargo tree -d --locked --offline --target x86_64-pc-windows-msvc`，检查 GPUI 类型是否来自同一套包，再验证窗口、输入和关闭行为。

## 不可破坏的约定

- 普通文件是长期数据源。仅浏览不生成空日志。旧版 `data/draft.md` 保留独立入口，不猜测归档日期。数据库只存可重建数据，索引失败不能导致重复保存原文。
- 写入先检查工作区内的路径、链接及重解析点。既有文件对照完整基线，同目录临时写入并同步，发布前再次核对。新建拒绝覆盖。保留 BOM、LF/CRLF、未知键、注释和旧分类。读不懂的文件原样保留并报告。
- 主窗切换和关闭沿用 `Journal::flush`。未上屏组字、未完成附件和保存失败时保留缓冲区。快窗重复唤起保持原日期，重试保持原标识。只在明确保存或确认放弃后清理草稿。
- 改检索与任务时，区分 UTF-8 字节位置、UTF-16 选区和折叠后的匹配范围。写回必须验证正文版本与标记。索引重建可取消，恢复只写新目录，禁止自动清理用户备份或回收站。
- 维持原生单进程、无常驻助手的退出行为。错误要能从界面发现和重试。全局热键、快窗恢复、每日启动备份保持用户主动开启。

## 修改与验证流程

在仓库根目录执行。首次准备或锁文件变化时先获取依赖。只有文档调整时，检查链接、锚点、图片与示例是否仍和代码一致，执行 `git diff --check`。代码调整先跑相关用例，再做工作区检查。

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo clippy --workspace --all-targets --all-features --locked --offline -- -D warnings
cargo test --workspace --all-features --locked --offline
```

涉及窗口或真实文件交互时，用可交互 Windows 会话运行[隔离窗口测试](scripts/verify-windows.ps1)。它在 `target/smoke-*` 中复制程序，故意让工作目录不同于 EXE 目录。只向测试窗口发送消息。测试版 F9 可截图，禁止将 `visual-test` 构建交付给用户。

```powershell
cargo build --locked --offline -p chronofolio-desktop --features visual-test
./scripts/verify-windows.ps1 -Visual
```

需要专项验证时单独运行下列命令。第一条包含热键、NTFS 联接和索引计时用例。不要与窗口套件并行抢占热键。第二条只测优化构建的索引性能。

```powershell
cargo test --workspace --all-features --locked --offline -- --ignored --nocapture --test-threads=1
cargo test --release -p chronofolio-storage --locked --offline index::tests::index_benchmark -- --exact --ignored --nocapture
```

## 已遇到的问题与回归入口

| 风险 | 修改后重点验证 |
| --- | --- |
| 长文滚动后候选框曾落到窗口外 | [输入法测试](scripts/ime-smoke.ps1)覆盖 1,500 行、翻页、分栏、中文与表情选区、撤销重做。对照 Ely 光标和 IMM 坐标，并确认光标在视口内。组字取消后仍须保存此前已提交的输入。 |
| 按回车早于搜索完成，或原文已被外部修改 | [检索测试](scripts/journal-smoke.ps1)核对定位后继续输入只替换正确选区，任务过期拒绝写入，跳转失败保留原页。 |
| 追加快记时主窗还有未保存正文 | [设置测试](scripts/settings-smoke.ps1)关闭定时保存，再向同篇追加。检查只写一次，保留文件头、段落、CRLF 和选区。 |
| 文件被占用，恢复完成却未能清掉快照 | [数据测试](scripts/data-smoke.ps1)覆盖失败后重试及意外退出。按摘要识别已处理快照，重启不得复制两次或误删外部改动。 |
| 第二实例、热键冲突与外部编辑 | [稳定性测试](scripts/resilience.ps1)与[基础测试](scripts/smoke.ps1)核对关闭次序、锁和热键释放、冲突另存。锁文件仍存在不代表系统锁未释放。 |
| 窗口标题变化导致脚本找不到主窗 | [窗口工具](scripts/window-tools.ps1)按进程和标题匹配。当前主窗为 `ChronoFolio`。[升级脚本](scripts/upgrade-smoke.ps1)为首版之前的旧程序指定了 `ChronoFolio · 日有页`，换迁移基线时先核对旧标题。 |
| 封面比例变化挤压正文 | 检查标准和紧凑窗口，保持横幅比例与圆角，不拉伸图像。左栏「收藏」应紧跟「今日」。 |

**验收边界**　窗口消息可模拟 100%、150%、200% 缩放。真实输入法仍需测试候选翻页、取消和上屏，实体多屏需测试不同 DPI 间拖动和断开。注明实测环境与未测项目。对索引做性能比较时，固定机器和构建参数，分别测完整重建、无变更核对、单日更新与查询。早期 500 篇合成样例中，优化构建单独运行五次的中位数约为重建 588 毫秒、单日更新 10 毫秒，不含 UI 延时，仅供同机回归参考。

## 交付与仓库维护

1. 发布构建使用[专用脚本](scripts/build-release.ps1)。它重映射本机路径、显式选择 x64 MSVC 目标并静态链接运行库。普通 `cargo build --release` 曾留下额外的运行库依赖。打包需 Rust 标准库许可文档，缺少时用 `rustup component add rust-docs` 准备。
2. [打包](scripts/package.ps1)不覆盖同名文件。复测时通过 `-OutputDirectory` 指定新目录。[核验](scripts/verify-package.ps1)会比对 SHA-256、解压后的 EXE、指南和许可，`-Smoke` 会对包内程序执行五组窗口测试。

```powershell
./scripts/build-release.ps1 -Jobs 4
$package = ./scripts/package.ps1
./scripts/verify-package.ps1 -Archive $package.Archive -Smoke
```

### 发布前后检查

1. 变更存储格式时，用可信旧版和新版运行 `scripts/upgrade-smoke.ps1`，显式传入 `-PreviousExecutable` 与 `-Executable`。复核首次打开、第二实例保护、续写、重启及原文件哈希。另测从 ZIP 恢复到新目录并在无索引时重建。旧程序退出后先备份，再替换 EXE，保留整个 `data/`。
2. 变更依赖和素材时核对 [THIRD_PARTY.md](THIRD_PARTY.md)、[许可收集脚本](scripts/notices.ps1)及[补充许可来源](licenses/third-party/provenance.json)。新湖景图随项目采用 MIT，旧图授权不追溯变更。更新用户可见行为时同步 README、指南与截图，截图只能用样例数据。
3. 提交前核对 `git diff --check` 和暂存差异。不要提交日志、私有路径、凭据、`target/`、`portable/`、PDB 或依赖目录。按维护者约定，Codex 实际参与的提交在正文后留一空行，写入 `Co-authored-by: Codex <noreply@openai.com>`，保留主要作者身份。
4. 推送、发布、改历史和移动已发标签按用户明确授权执行。发布前核对提交、标签与包版本，发布后从公开地址重新下载并比对校验值。报告变更、执行过的检查和仍有的限制，不把阶段进度、个人机器路径或旧包散列写入长期规约。
