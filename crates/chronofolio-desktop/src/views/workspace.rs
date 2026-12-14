use super::hub::{choice, section};
use super::*;
use crate::workspace::{Action, Area, Scope};
use chronofolio_storage::ExportFormat;
use std::sync::atomic::Ordering;

const RUST: u32 = 0x963821;

fn display_time(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|time| {
            time.with_timezone(&Local)
                .format("%Y-%m-%d  %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| iso.to_owned())
}

impl Journal {
    pub(super) fn workspace_alert(&self, cx: &Context<Self>) -> impl IntoElement {
        let s = &self.workspace;
        let count = s.recoveries.len();
        let recovery = count > 0 || !s.diagnostics.is_empty();
        let label = if let Some(job) = &s.running {
            format!("{}…", job.label)
        } else if count > 0 {
            format!("有 {count} 份未提交的草稿，点击查看恢复快照")
        } else if let Some(msg) = &s.issue {
            msg.clone()
        } else {
            "恢复快照需要检查".into()
        };
        button("workspace-alert", label)
            .text_xs()
            .text_color(rgb(if s.running.is_some() { GREEN } else { RUST }))
            .on_click(cx.listener(move |this, _, w, cx| {
                if recovery {
                    this.workspace.area = Area::Recover;
                }
                this.show_page(Page::Data, w, cx);
            }))
    }

    pub(super) fn workspace_view(&self, cx: &Context<Self>) -> Div {
        let s = &self.workspace;
        let tabs = [
            (Area::Archives, "备份与导出".to_owned()),
            (Area::Recover, format!("草稿恢复  {}", s.recoveries.len())),
            (Area::Trash, "回收站".to_owned()),
        ];
        let panel = match s.area {
            Area::Archives => self.archive_tools(cx),
            Area::Trash => self.trash_tools(cx),
            Area::Recover => self.recovery_tools(cx),
        };
        let total = match s.area {
            Area::Archives => s.backups.len(),
            Area::Recover => s.recoveries.len(),
            Area::Trash => s.trash.len(),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child("数据管理"),
                    )
                    .child(small().child(format!(
                        "{} 篇日志  ·  {} 项任务",
                        self.index.summaries.len(),
                        self.index.tasks.len()
                    ))),
            )
            .child(
                tools()
                    .flex_wrap()
                    .children(tabs.into_iter().enumerate().map(|(i, (area, title))| {
                        choice(("workspace-tab", i), title, s.area == area).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.workspace.clear_result();
                                this.workspace_area(area, cx);
                            },
                        ))
                    })),
            )
            .when_some(s.running.as_ref(), |el, job| {
                el.child(
                    tools()
                        .bg(rgb(SOFT))
                        .rounded_md()
                        .p_3()
                        .child(job.label)
                        .when_some(job.progress, |e, p| {
                            e.child(small().child(format!("{} / {}", p.completed, p.total)))
                        })
                        .when_some(job.cancel.clone(), |e, cancel| {
                            e.child(
                                button("cancel-rebuild", "取消")
                                    .on_click(move |_, _, _| cancel.store(true, Ordering::Relaxed)),
                            )
                        }),
                )
            })
            .when_some(s.issue.clone(), |el, msg| {
                el.child(small().text_color(rgb(RUST)).child(msg))
            })
            .when_some(s.result.clone(), |el, msg| {
                el.child(
                    tools()
                        .flex_wrap()
                        .rounded_md()
                        .bg(rgb(SOFT))
                        .p_2()
                        .child(small().text_color(rgb(GREEN)).child(msg))
                        .when_some(s.output.clone(), |e, path| {
                            e.child(
                                button("workspace-reveal", "在文件夹中查看   ↗")
                                    .text_xs()
                                    .text_color(rgb(GREEN))
                                    .on_click(move |_, _, cx| cx.reveal_path(&path)),
                            )
                        }),
                )
            })
            .child(
                div()
                    .id(("workspace-list", s.area as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(panel)
                    .when(total > s.limit, |e| {
                        e.child(
                            button("workspace-more", "加载更多")
                                .mt_3()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workspace.limit += 30;
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }

    fn archive_tools(&self, cx: &Context<Self>) -> Div {
        let s = &self.workspace;
        let date = self.day.date;
        let scopes = [
            (Scope::Day, format!("{date}")),
            (Scope::Month, date.format("%Y 年 %-m 月").to_string()),
            (Scope::Year, date.format("%Y 年").to_string()),
            (Scope::All, "全部日期".into()),
        ];
        let mut list = div()
            .max_w(px(850.))
            .child(section("导出日志"))
            .child(
                tools()
                    .flex_wrap()
                    .children(scopes.into_iter().enumerate().map(|(i, (scope, label))| {
                        choice(("export-scope", i), label, s.scope == scope).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.workspace.scope = scope;
                                cx.notify();
                            },
                        ))
                    })),
            )
            .child(small().mt_2().child(
                "Markdown 保留原文、每日信息和附件。HTML 生成离线阅读页，停用外部链接与脚本。",
            ))
            .when(self.legacy.is_some(), |el| {
                el.child(small().child("旧版草稿没有归档日期，仅随工作区备份保存。"))
            })
            .child(
                tools()
                    .my_2()
                    .flex_wrap()
                    .child(
                        choice("export-md", "导出 Markdown", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.run_job(Action::Export(ExportFormat::Markdown), cx)
                            },
                        )),
                    )
                    .child(
                        choice("export-html", "导出 HTML", false).on_click(cx.listener(
                            |this, _, _, cx| this.run_job(Action::Export(ExportFormat::Html), cx),
                        )),
                    ),
            )
            .child(section("工作区备份"))
            .child(small().child(
                "备份含原文、配置、模板、附件、回收站和恢复快照。ZIP 未加密，请另存到其他设备。",
            ))
            .child(
                small()
                    .mt_1()
                    .child("恢复时先校验，再写入 data/restores 下的新目录。当前工作区保持不变。"),
            )
            .child(
                tools()
                    .my_3()
                    .flex_wrap()
                    .child(
                        primary("backup", "创建 ZIP 备份").on_click(
                            cx.listener(|this, _, _, cx| this.run_job(Action::Backup, cx)),
                        ),
                    )
                    .child(
                        button(
                            "backup-settings",
                            if self.settings.daily_backup {
                                "每日启动备份已开启"
                            } else {
                                "设置每日启动备份  ↗"
                            },
                        )
                        .text_xs()
                        .text_color(rgb(GREEN))
                        .on_click(
                            cx.listener(|this, _, w, cx| this.show_page(Page::Settings, w, cx)),
                        ),
                    ),
            )
            .when(s.backups.is_empty(), |el| {
                el.child(small().child("还没有备份。"))
            });
        for (i, backup) in s.backups.iter().take(s.limit).enumerate() {
            let verify = backup.clone();
            let restore = backup.clone();
            let path = backup.path.clone();
            list = list.child(
                row()
                    .gap_2()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        button(("archive", i), "")
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().child(backup.name.clone()))
                            .child(small().child(format!(
                                "{:.1} KB  ·  在文件夹中查看   ↗",
                                backup.bytes as f64 / 1024.
                            )))
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    )
                    .child(
                        button(("verify", i), "校验")
                            .flex_none()
                            .text_color(rgb(GREEN))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.run_job(Action::Verify(verify.clone()), cx)
                            })),
                    )
                    .child(
                        button(("restore", i), "恢复到新目录")
                            .flex_none()
                            .text_color(rgb(GREEN))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.run_job(Action::Restore(restore.clone()), cx)
                            })),
                    ),
            );
        }
        list.child(section("检索索引"))
            .child(small().child("索引可以从原始日志重建。丢失或损坏时，原文仍在原目录。"))
            .children(
                self.index
                    .warnings
                    .iter()
                    .take(6)
                    .map(|msg| small().mt_1().text_color(rgb(RUST)).child(msg.clone())),
            )
            .child(
                choice("rebuild", "重建 SQLite 索引", false)
                    .my_3()
                    .on_click(cx.listener(|this, _, _, cx| this.run_job(Action::Rebuild, cx))),
            )
    }

    fn trash_tools(&self, cx: &Context<Self>) -> Div {
        let s = &self.workspace;
        let mut list = div()
            .child(section("当前日志"))
            .child(small().child(
                "移入回收站后可以按原名恢复，保留当天属性和附件。遇到同名文件时会停止恢复。",
            ))
            .when(self.slot.is_some() && self.active().is_saved(), |e| {
                e.child(
                    tools()
                        .my_3()
                        .flex_wrap()
                        .child(div().max_w(px(320.)).truncate().child(format!(
                            "{}   ·   {}",
                            self.day.date,
                            draft_title(&self.active().body)
                        )))
                        .child(
                            button(
                                "trash-entry",
                                if s.confirm_trash {
                                    "确认移入回收站"
                                } else {
                                    "移入回收站"
                                },
                            )
                            .text_color(rgb(RUST))
                            .on_click(cx.listener(|this, _, w, cx| this.trash_current(w, cx))),
                        )
                        .when(s.confirm_trash, |e| {
                            e.child(button("cancel-trash", "取消").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.workspace.confirm_trash = false;
                                    cx.notify();
                                },
                            )))
                        }),
                )
            })
            .when(self.slot.is_none() || !self.active().is_saved(), |el| {
                el.child(small().my_3().child("请先打开一篇已保存的日志。"))
            })
            .child(section(format!("已移除的日志   {}", s.trash.len())));
        for (i, item) in s.trash.iter().take(s.limit).enumerate() {
            let restore = item.clone();
            list = list.child(
                row()
                    .gap_3()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .child(format!("{}    {}", item.date, item.title)),
                            )
                            .child(
                                small()
                                    .mt_1()
                                    .child(format!("{} 移入", display_time(&item.removed_at))),
                            ),
                    )
                    .child(
                        button(("undo-trash", i), "恢复原文件")
                            .flex_none()
                            .text_color(rgb(GREEN))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.restore_trashed(&restore, w, cx)
                            })),
                    ),
            );
        }
        list
    }

    fn recovery_tools(&self, cx: &Context<Self>) -> Div {
        let s = &self.workspace;
        let mut list = div()
            .child(section("上次退出时未提交的内容"))
            .child(small().mb_2().child(
                "恢复后会在原日期创建一篇独立日志，保留原文件。只在保存副本成功后清理快照。",
            ))
            .children(
                s.diagnostics
                    .iter()
                    .map(|msg| small().mt_2().text_color(rgb(RUST)).child(msg.clone())),
            )
            .when(s.recoveries.is_empty(), |el| {
                el.child(
                    div()
                        .my_3()
                        .p_5()
                        .bg(rgb(0xf4f7f1))
                        .rounded_md()
                        .child("没有待恢复的草稿。"),
                )
            });
        for (i, item) in s.recoveries.iter().take(s.limit).enumerate() {
            let id = item.id;
            let delete = s.confirm_delete == Some(id);
            let excerpt = item.body.chars().take(220).collect::<String>();
            list = list.child(
                div()
                    .my_3()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(
                        row()
                            .child(format!(
                                "{}   ·   {}",
                                item.date,
                                match item.name.as_str() {
                                    "daily.md" => "主日记",
                                    "draft.md" => "旧版草稿",
                                    _ => "独立日志",
                                }
                            ))
                            .child(small().child(display_time(&item.modified))),
                    )
                    .child(div().my_3().child(if excerpt.is_empty() {
                        "（空正文）".to_string()
                    } else {
                        excerpt
                    }))
                    .child(
                        tools()
                            .flex_wrap()
                            .child(
                                button(("recover", i), "另存并打开")
                                    .bg(rgb(SOFT))
                                    .text_color(rgb(GREEN))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.recover_draft(id, w, cx)
                                    })),
                            )
                            .child(
                                button(
                                    ("delete-draft", i),
                                    if delete {
                                        "确认删除快照"
                                    } else {
                                        "放弃草稿"
                                    },
                                )
                                .text_color(rgb(RUST))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.discard_draft(id, cx)),
                                ),
                            )
                            .when(delete, |e| {
                                e.child(button(("cancel-delete", i), "取消").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.workspace.confirm_delete = None;
                                        cx.notify();
                                    },
                                )))
                            }),
                    ),
            );
        }
        list
    }
}
