# 任务记录

[文档索引](../README.md) · [开发规约](../../AGENTS.md)

使用 `$doc-dev start` 时，从仓库根目录为本次改动建立独立的 `docs/tasks/<id>/`。用简短且未使用过的英文标识命名。一次任务只由一个人或会话更新记录。

## 从哪里接手

先在对应目录读 STATE，确认状态、修订号和下一步。再对照 SPEC 与 PLAN，检查工作区实际差异和已执行的验证。使用技能时可用 `$doc-dev status` 查看当前绑定，或用 `$doc-dev resume <id>` 接手未完成的任务。

| 文件 | 记录内容 | 更新时机 |
| --- | --- | --- |
| [SPEC.md](docs-layout/SPEC.md) | 目标、排除项、硬约束和可验证的验收条件（AC） | 动手前写明，需求变更时同步 |
| [PLAN.md](docs-layout/PLAN.md) | 每项工作（T）对应的 AC、检查方法和结果 | 验证通过后勾选，保留证据 |
| [STATE.md](docs-layout/STATE.md) | 当前任务、已改文件、验证结果、阻塞和下一步 | 阶段切换、验证结果变化或交接时替换快照，递增 Revision |
| `DECISIONS.md`（可选） | 重要取舍、备选方案及改变决定的依据 | 有影响后续工作的决策时添加 |

STATE 前 12 行内保留一行纯文本状态，例如 `Status: active`。状态可取 `active`、`paused`、`blocked` 或 `completed`。本地会话绑定放在仓库根目录的 `.doc-dev/`，任务文档不保存会话标识、聊天记录、凭据或个人日志。

## 完成与归档

按 SPEC 逐项检查 PLAN 中的证据。将长期有效的行为、格式和实现变更写回[对应文档](../README.md#改动应写在哪里)。执行 `$doc-dev finish` 后，已完成的任务保留在原目录，旧链接继续有效。后续独立改动使用新目录。

[文档架构重组](docs-layout/SPEC.md)是一份完整示例，可沿上表查看它的计划和状态。
