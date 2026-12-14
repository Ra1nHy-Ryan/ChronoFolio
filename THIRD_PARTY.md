# 第三方组件与素材

Windows x64 便携包解压后，可在 `ChronoFolio/THIRD-PARTY-NOTICES.md` 查阅随包声明，在同级 `licenses/` 目录查阅许可原文。清单依据锁定的 Windows 构建依赖生成，涵盖间接依赖、构建和过程宏依赖、Rust 标准库及素材。[打包脚本](scripts/package.ps1) · [声明生成脚本](scripts/notices.ps1) · [补充许可来源](licenses/third-party/provenance.json)

## Rust 直接依赖

下表采用锁定版本及各依赖声明的许可表达式，`OR` 表示上游提供可选许可。[Cargo.lock](Cargo.lock)

| 项目及版本 | 用途 | 许可 |
| --- | --- | --- |
| [GPUI / `gpui-pre`](https://crates.io/crates/gpui-pre) 0.3.10 | Zed 的桌面 UI 框架，负责窗口界面和渲染 | Apache-2.0 |
| [GPUI Platform / `gpui-pre-platform`](https://crates.io/crates/gpui-pre-platform) 0.3.10 | GPUI 的平台后端 | Apache-2.0 |
| [Ely GPUI Components / `ely-core`](https://github.com/ELY-Open-Source/Ely-GPUI-Components) 0.2.0 | 桌面控件、主题和字体资源 | MIT，内附素材许可见下文 |
| [`windows-sys`](https://github.com/microsoft/windows-rs) 0.61.2 | 调用 Windows API，注册全局热键及处理窗口消息 | MIT OR Apache-2.0 |
| [`async-channel`](https://github.com/smol-rs/async-channel) 2.5.0 | 在线程和异步任务间传递消息 | Apache-2.0 OR MIT |
| [`chrono`](https://github.com/chronotope/chrono) 0.4.46 | 日历、日期及时间处理 | MIT OR Apache-2.0 |
| [`pulldown-cmark`](https://github.com/raphlinus/pulldown-cmark) 0.13.6 | Markdown 解析、任务提取和 HTML 导出 | MIT |
| [`sha2`](https://github.com/RustCrypto/hashes) 0.10.9 | 用 SHA-256 生成任务指纹及核验数据 | MIT OR Apache-2.0 |
| [`unicase`](https://github.com/seanmonstar/unicase) 2.10.0 | 全文搜索的 Unicode 大小写折叠 | MIT OR Apache-2.0 |
| [`rusqlite`](https://github.com/rusqlite/rusqlite) 0.37.0 | 访问本地 SQLite 索引 | MIT |
| [`serde_json`](https://github.com/serde-rs/json) 1.0.157 | 读写备份清单及恢复快照的 JSON | MIT OR Apache-2.0 |
| [`tempfile`](https://github.com/Stebalien/tempfile) 3.27.0 | 暂存待写入或导入的文件 | MIT OR Apache-2.0 |
| [`toml_edit`](https://github.com/toml-rs/toml) 0.25.21+spec-1.1.0 | 读写 TOML 设置、日志本及属性配置 | MIT OR Apache-2.0 |
| [`uuid`](https://github.com/uuid-rs/uuid) 1.29.3 | 为日志本、属性、附件等生成标识 | Apache-2.0 OR MIT |
| [`yaml-edit`](https://github.com/jelmer/yaml-edit) 0.3.6 | 读写 Markdown 文件开头的 YAML 元数据 | Apache-2.0 |
| [`zip`](https://github.com/zip-rs/zip2) 4.6.1 | 创建和读取 ZIP 备份 | MIT |
| [`embed-resource`](https://github.com/nabijaczleweli/rust-embed-resource) 3.0.12 | 构建时将图标和版本信息嵌入 Windows 可执行文件 | MIT |
| [`resvg`](https://github.com/linebender/resvg) 0.46.0 | 构建时将 SVG 渲染为多尺寸应用图标 | Apache-2.0 OR MIT |
| [`raw-window-handle`](https://github.com/rust-windowing/raw-window-handle) 0.6.2 | `visual-test` 特性，用于取得原生窗口句柄 | MIT OR Apache-2.0 OR Zlib |

`rusqlite` 的 `bundled` 特性通过 `libsqlite3-sys` 0.35.0 编入 SQLite 3.50.2。SQLite 源码属于公有领域。便携包中的 `licenses/crates/libsqlite3-sys-0.35.0/SQLITE-SOURCE-NOTICE.txt` 收录对应源文件中的声明。[SQLite 版权声明](https://sqlite.org/copyright.html)

## 图标、字体与其他素材

- 桌面界面的 SVG 来自 Lucide 1.91.0，Windows 应用图标由其中的叶片图标生成。Lucide 使用 ISC 许可，其中源自 Feather 的图标使用 MIT 许可。仓库附带两份原文及 Feather 衍生图标名单。[Lucide](https://lucide.dev/) · [Feather](https://github.com/feathericons/feather) · [图标许可及版权声明](crates/chronofolio-desktop/assets/LICENSE-Lucide)
- Ely 自带一套 Lucide 图标，同样附 ISC 及适用的 Feather MIT 许可。Ely 内附的语言表取自 isolang 2.4，使用 Apache-2.0。两份声明随便携包的 `licenses/crates/ely-core-0.2.0/` 收录，分别位于 `icons/LICENSE` 和 `src/forms/languages-LICENSE.md`。[Ely](https://github.com/ELY-Open-Source/Ely-GPUI-Components) · [isolang](https://github.com/humenda/isolang-rs)
- Ely 的主题使用 Inter 和 JetBrains Mono，另带供 SVG 渲染使用的 IBM Plex Sans。三套字体均使用 SIL Open Font License 1.1（`OFL-1.1`）。原文位于便携包 `licenses/crates/ely-core-0.2.0/` 下的 `assets/fonts/` 和 `assets/plex/`。[Inter](https://github.com/rsms/inter) · [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) · [IBM Plex](https://github.com/IBM/plex)
- 湖景封面 `lake.jpg` 及含该封面的截图，按项目所有者授权随本项目上传。该授权适用于随项目上传，项目 MIT 许可的适用范围见下文。仓库未记录封面作者和原始来源。[封面文件](crates/chronofolio-desktop/assets/lake.jpg)

## HTML 原型

独立 HTML 原型内嵌 Marked、DOMPurify 与所用 Lucide 图标，并在源码末尾的 HTML 注释中附有这些组件的许可文本。[原型文件](prototype/ChronoFolio.html) · [生成脚本](prototype/build.cjs) · [npm 锁文件](prototype/package-lock.json)

| 项目及版本 | 用途 | 许可 |
| --- | --- | --- |
| [Marked](https://github.com/markedjs/marked) 18.4.1 | 将 Markdown 转为 HTML | MIT |
| [DOMPurify](https://github.com/cure53/DOMPurify) 3.5.1 | 净化预览 HTML | MPL-2.0 OR Apache-2.0，原型随附 Apache-2.0 文本 |
| [Lucide Static](https://www.npmjs.com/package/lucide-static) 1.91.0 | 原型界面图标 | ISC，Feather 衍生图标适用 MIT |
| [Playwright Core](https://github.com/microsoft/playwright) 1.66.0 | 在 Chrome 中验证原型交互并截图 | Apache-2.0 |

DOMPurify 的浏览器构建内含 MIT 许可的 Regenerator Runtime。版权头和许可链接保留在内联脚本中。[Regenerator Runtime 许可](https://github.com/babel/babel/blob/main/packages/babel-helpers/LICENSE)

## ChronoFolio 自身许可

ChronoFolio 自有代码采用 MIT 许可。第三方组件沿用各自的许可，湖景封面及含该封面的截图适用上文的单独授权。[项目许可证](LICENSE)
