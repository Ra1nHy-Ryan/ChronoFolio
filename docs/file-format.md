# 工作区文件格式

[文档索引](README.md) · [数据归属与文件契约](design.md#数据归属与文件契约) · [写入流程](architecture.md#2-从输入到落盘)

## 两天的文件示例

```text
data/
├── .chronofolio/
│   ├── settings.toml
│   ├── notebooks.toml
│   ├── properties.toml
│   └── index.sqlite
├── templates/
│   └── 复盘.md
└── entries/2026/12/
    ├── 14/
    │   ├── daily.md
    │   ├── 143000-a81c92ef-845e-47a4-8635-f61b2655f420.md
    │   └── assets/
    └── 15/
        └── day.toml
```

这是按需产生的文件示例，完整路径见[目录速查](guide.md#目录速查)。14 日有两篇日志，15 日仅有状态。两种情况下都不必为缺少的文件补占位。

## 一篇日志

日志为 UTF-8 Markdown，开头用独立的 `---` 行包围单个 YAML 映射。以下是示例中 14 日独立日志的内容。

```markdown
---
id: "a81c92ef-845e-47a4-8635-f61b2655f420"
kind: standard
date: "2026-12-14"
time: "14:30:00"
notebook: "default"
tags: ["实验"]
favorite: true
---

下午的观察记录

- [ ] 明天核对测量结果
```

- 主日记固定为 `daily.md`，新文件的 `kind` 为 `daily`。独立日志用 `HHMMSS-<完整 UUID>.md`，标题从正文提取，标题变化不改名。读取以日期目录和文件名定位，需能读出 `HH:MM` 或 `HH:MM:SS` 的 `time`。当前不依据文件头的 `id` 定位或去重。
- `notebook`、`tags`、`favorite` 缺省时分别视作 `default`、空列表和 `false`。标签从记录汇总。内置本 `default` 可改名、不可归档。其他本按 UUID 关联，归档后日志仍可检索。
- 默认模板由日志本的 `default_template` 关联，值是去掉 `.md` 的模板文件名，不能传路径。缺失时仍可输入。编辑模板不追改历史正文。

## 一天的状态

`day.toml` 可以只有一行 `mood = 4`。心情为 1–5 分，清除时移除评分，未评分不参与平均。每日属性放在该文件的 `[properties]`，单篇属性放在相应 YAML 的 `properties` 中。

[字段定义](desktop-fields.png)使用稳定 UUID，支持文本、数字、日期、布尔和单选。显示名可改，字段可停用，历史值保留。作用范围、类型和选项创建后固定。未填、空文本、数字 0 和布尔否应能区分。每日状态和单篇属性分文件保存，部分失败时保留未成功的输入供重试。

## 兼容性检查

- 用日期目录和文件名找到原件。旧版 `data/draft.md` 没有归档日期，保留独立入口。对[身份或日期有歧义的文件](design.md#尚未定义的行为)不自动合并。
- 修改既有记录时，保留 BOM、换行风格、注释和未知字段。读不懂时保留原文件。核对[文件名与文件头生成](../crates/chronofolio-storage/src/lib.rs)、[分类](../crates/chronofolio-storage/src/metadata.rs)和[属性](../crates/chronofolio-storage/src/properties.rs)。
- [索引](architecture.md#4-索引与回顾)可以重建。验证格式变更时，先准备旧版可读样例，再按[升级检查](../AGENTS.md#发布前后检查)验证迁移。
