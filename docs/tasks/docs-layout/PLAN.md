# 文档重组计划

- [x] T01 划分长期文档，沿首页和开发规约两条路径检查导航与文件示例（AC1）。
- [x] T02 建立任务目录，核对任务文件、绑定状态和忽略规则（AC2）。
- [x] T03 检查链接、图片、示例、打包脚本和 Git 差异（AC3）。

## 验收证据

| 条件 | 实现与检查结果 |
| --- | --- |
| AC1 | T01 通过。README 和 AGENTS 均链接 docs/README.md。设计保留原章节入口，格式页回链产品约定和写入流程。对比原设计文档，迁出的目录树、字段说明与日志示例仅调整了标题层级。 |
| AC2 | T02 通过。docs/tasks/README.md 说明接手与归档，本目录包含 SPEC、PLAN 和 STATE。绑定后 status 返回本任务 active，git check-ignore 确认根目录规则生效。 |
| AC3 | T03 通过。静态扫描 13 份项目文档，171 处本地引用含 31 处锚点可解析，19 张不同图片均可读取。对照 storage 的 lib.rs、metadata.rs、notebooks.rs 和 index.rs 核对样例。package.ps1 与 verify-package.ps1 仍引用未改的 docs/guide.md。工作区及暂存区 git diff --check 通过，新增文档另查行尾空白。 |
