# ChronoFolio · Windows 工程架构

[文档索引](README.md) · [设计思想与产品规约](design.md) · [开发与验证流程](../AGENTS.md) · [使用指南](guide.md) · [文件格式](file-format.md)

## 1. 运行边界

桌面端是单进程 Windows x64 程序。以实际可执行文件为起点，所有应用数据位于同级 `data/`。目录不可写或已被另一实例锁定时提示错误，不切换到其他存储位置。`DataDir` 持有 `session.lock` 的系统文件锁。主窗口和快速窗口共享一份 `Arc<DataDir>`。退出时释放文件锁和热键，没有托盘或外部服务。系统可能保留空锁文件。

| 包 | 依赖与职责 |
| --- | --- |
| [chronofolio-core](../crates/chronofolio-core/src/lib.rs) | 日历、日期和标题、模板展开、Unicode 文本查找、Markdown 任务及其字节位置。独立于 GPUI 和磁盘布局。 |
| [chronofolio-storage](../crates/chronofolio-storage/src/lib.rs) | 依赖 core。负责便携目录、会话锁、受保护写入、YAML 与 TOML、附件、SQLite、回收站、快照、备份、恢复和导出。 |
| [chronofolio-desktop](../crates/chronofolio-desktop/src/main.rs) | 依赖 core 与 storage。主窗口 Journal 和快窗 Quick 管理各自的 Ely 编辑器、焦点、状态及 GPUI 生命周期。构建脚本嵌入图标和版本资源。 |

Cargo 工作区使用 edition 2024 与 resolver 3。以 [Cargo.lock](../Cargo.lock) 为准。已验证的组合是 ely-core 0.2.0，gpui-pre 和 gpui-pre-platform 0.3.10。选型时另行查阅过的 [Ely 上游清单](https://github.com/ELY-Open-Source/Ely-GPUI-Components/blob/main/Cargo.toml) 使用过 0.3.16 与 Git 补丁。升级前需核对同源类型与窗口行为。测试特性 `visual-test` 增加隔离窗口驱动入口和截图支持，正式打包排除它。

## 2. 从输入到落盘

1. 主窗口加载选中日。第 0 行是可选的主日记，文件不存在时先提供一个内存占位。往后是独立日志。旧版 `draft.md` 有单独入口。内存行号会因快窗插入或恢复变动，持久引用以日期和文件名为准。
2. 一次文档切换创建一个 Ely 编辑器，隔离撤销历史和输入法组合区。编辑器的已上屏正文用于预览、快照和保存。仅当输入已上屏时，文档才可以切换或提交。自动保存计时恰好遇到组字时延后检查，取消组字也能继续保存前一次修改。
3. 输入停顿后默认 800 毫秒自动保存。可设置 2 秒、5 秒或停用定时保存。主动保存、切换和正常关闭也调用 `Journal::flush`。待导入附件、未完成组字和写入失败都会拦住直接切换。未写入正文的空白独立日志按本复用，同日刷新保留临时分类。
4. 前台写入使用 `try_lock`，备份或导出占用时返回 `WouldBlock`，主编辑器会延后重试。保存既有正文时保留原文件头，修改分类和属性时只更新对应的结构化字段。写入同一目录中的临时文件，刷新后再次比对完整磁盘基线。创建使用不覆盖语义，更新才替换。Windows 路径逐级检查链接及重解析点。
5. 保存成功后更新内存基线、日历及变化日期队列。索引落后不会触发第二次原文写入。窗口重新激活时也会检查外部更改。有冲突时可保留外部文件、将本地正文及分类另存为独立日志，或确认后重读原件。原件上的单篇属性保留原位。

普通文件没有跨应用事务。外部程序可能在最后一次核对与替换之间并发修改。同一天的 `day.toml` 和单篇 YAML 也是分开提交，部分失败会保留尚未写入的输入。当前没有文件系统常驻监听器，也没有逐次版本历史。

### 快速记录与模板

F12 或启用的全局热键复用同一个快窗，首次打开时一次取得本地日期时间、归档方式和恢复选项。Win32 消息线程只维护本进程注册，重复按键被抑制。换键时先取得新绑定，配置失败时保留旧绑定。热键不可用时 F12 仍可用。

默认独立记录可使用默认日志本的模板。追加只针对快窗固定日期的主日记，先读取主编辑器已上屏的同篇草稿或对应日期的原文，保留段落和换行风格，一次写入成功后才更新主窗口并恢复选区。失败时两个缓冲区均保留。未修改的预填模板可直接取消，明确提交失败后按未提交草稿处理。

F1 管理的模板与正文使用不同编辑器。模板文件保存在 `templates/*.md`，按不含扩展名的文件名与日志本关联。模板渲染只替换日期、时间和日志本显示名，一次展开，不递归。手动选用仅限空白未落盘的记录。

## 3. Markdown、长文与检索

- **编辑与阅读**　[syntax.rs](../crates/chronofolio-desktop/src/syntax.rs) 利用 Markdown 位置做源码样式，保留标记，长文优先处理光标附近。阅读和分栏通过 [reader.rs](../crates/chronofolio-desktop/src/reader.rs) 缓存排版输入。附件先复制到该日 `assets/`，通过校验后才插入相对链接。远程资源不会自动下载。
- **光标**　Ely 负责选区、组合输入及 UTF-16 转换。主窗口、快窗和模板共用 [EditorScroll](../crates/chronofolio-desktop/src/editor_scroll.rs)。外层 GPUI 滚动区域负责整个文档，按视口与光标变化调整偏移，允许用户独立滚动。[长文翻页](desktop-long.png)通过布局位置计算目标偏移。Windows 输入法候选及组合坐标在界面线程读取核对。
- **任务**　[core/tasks.rs](../crates/chronofolio-core/src/tasks.rs) 从 Markdown 解析事件得到行号、标记范围和正文哈希。代码块内示例不会成为待办。勾选前核对版本并只改标记。跳转成功后才切页并选中原文，文件不可读时保留原页面。
- **查询**　[core/search.rs](../crates/chronofolio-core/src/search.rs) 统一处理 Unicode 大小写折叠，并将命中映射回原始 UTF-8 字节区间。SQLite 对折叠后的正文做字面子串匹配，支持中文单字和短语。桌面端再合并日期、标题、摘要、日志本和标签匹配，并应用组合筛选。一次显示 60 条，可以继续加载。查询约 140 毫秒后执行，新输入取消过时结果。提前按回车会等待当前查询，再定位到首项并切换原生文本焦点。

## 4. 索引与回顾

[SQLite 索引](../crates/chronofolio-storage/src/index.rs) 使用 bundled SQLite。当前 `application_id` 为 `0x43464f4c`，`user_version` 为 3。`entries` 以日期和文件名为主键，含正文、折叠文本、分类、摘要与源文件哈希。`days` 保存每日评分与属性投影，`tasks` 保存可回写的任务位置和版本，`warnings` 保存异常文件提示。用户日志、定义、配置与附件均可独立于索引读取。

启动及主动刷新在后台核对普通文件，应用内写入按日期增量刷新。扫描请求先合并约 100 毫秒，同一批处理过程中新增的请求留到下一批。索引写入串行，读取使用单独的只读连接和事务。重建先生成临时库，通过进度与取消检查后再持发布锁替换。失败保留原文件。无可用索引时，可从普通文件生成浏览和检索结果。

回顾从索引快照汇总，不在日志中写入统计结果。锚点是当前选中日，往年同日只取过去的同月同日。周期为周一至周日、自然月和自然年。只填心情或每日属性也计活跃日。未评分不参与平均，注释或空属性表不计为活跃。

## 5. 故障恢复与数据迁移

| 路径 | 持久性与防误操作 |
| --- | --- |
| [正文快照](../crates/chronofolio-storage/src/recovery.rs) | 主编辑器约 220 毫秒按需写一份滚动 JSON，快窗可选。每次更新以旧快照的 SHA-256 验证归属，外部变化时另起文件。已保存或放弃的快照若暂时被占用，记录只含摘要的 `.closed` 文件，后续启动仅清理完全匹配的旧快照。恢复为独立日志时复用快照标识与时刻，防止清理失败重试产生重复副本。 |
| [回收站](../crates/chronofolio-storage/src/trash.rs) | 只移动核对过的日志文件，保留当日属性和附件。恢复前检查内容及目标路径，目标已存在则保留两边。 |
| [工作区备份](../crates/chronofolio-storage/src/backups.rs) | 手动或按设置在启动时生成 ZIP。当天已有合格备份时复用。逐个文件校验长度及 SHA-256，拒绝不支持的路径、链接和并发写入。恢复时在新目录校验并解包，结束后才发布 `data/`。 |
| [导出](../crates/chronofolio-storage/src/export.rs) | 按选定日、月、年或全部导出。Markdown 保留文件字节和附件。HTML 为离线阅读生成，限制主动内容。导出不代替工作区备份。 |

以上文件均未加密。快照不能保证保留断电前最后几次按键，备份也无法对其他程序并发修改的整个目录提供同一时刻的文件系统快照。备份和回收站都没有自动删除策略。

## 6. 按问题查找代码

| 现象 | 从哪里开始 |
| --- | --- |
| 切换日期后草稿、选区或分类丢失 | [主窗口](../crates/chronofolio-desktop/src/main.rs) · [草稿](../crates/chronofolio-desktop/src/drafts.rs) · [分类](../crates/chronofolio-desktop/src/organization.rs) |
| 快窗重复打开、热键失效或配置未应用 | [快窗](../crates/chronofolio-desktop/src/quick.rs) · [热键](../crates/chronofolio-desktop/src/hotkey.rs) · [设置](../crates/chronofolio-desktop/src/hub.rs) |
| 模板与字段值不一致 | [模板编辑](../crates/chronofolio-desktop/src/templates.rs) · [属性表单](../crates/chronofolio-desktop/src/fields.rs) · [属性存储](../crates/chronofolio-storage/src/properties.rs) · [元数据](../crates/chronofolio-storage/src/metadata.rs) |
| 附件导入失败或链接失效 | [导入流程](../crates/chronofolio-desktop/src/attachments.rs) · [文件校验](../crates/chronofolio-storage/src/attachments.rs) |
| 检索、任务或统计与原文不同步 | [浏览](../crates/chronofolio-desktop/src/browsing.rs) · [任务](../crates/chronofolio-desktop/src/tasks.rs) · [回顾](../crates/chronofolio-desktop/src/review.rs) · [数据管理](../crates/chronofolio-desktop/src/workspace.rs) |

记录未出现在列表时，先检查日期目录、文件名、编码和文件头。旧版 `data/draft.md` 没有归档日期，单独编辑并随工作区备份，不参与搜索和回顾。确认源文件可读后，再排查扫描队列和索引。
