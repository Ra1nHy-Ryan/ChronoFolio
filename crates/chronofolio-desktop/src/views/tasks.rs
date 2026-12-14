use super::hub::{choice, input_box};
use super::*;

impl Journal {
    pub(super) fn tasks_view(&self, h: &Hub, cx: &Context<Self>) -> Div {
        let board = &h.board;
        let tasks = board.matches(&self.index, cx);
        let open = self.index.tasks.iter().filter(|t| !t.task.done).count();
        let mut filters = tools().flex_wrap();
        for (i, (done, label)) in [
            (Some(false), format!("待完成  {open}")),
            (
                Some(true),
                format!("已完成  {}", self.index.tasks.len() - open),
            ),
            (None, "全部".to_owned()),
        ]
        .into_iter()
        .enumerate()
        {
            filters = filters.child(
                choice(("task-filter", i), label, board.done == done).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(h) = &mut this.hub {
                            h.board.done = done;
                            h.board.limit = 60;
                            h.feedback = None;
                            cx.notify();
                        }
                    },
                )),
            );
        }
        let mut list = div()
            .id("tasks-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if tasks.is_empty() {
            list =
                list.child(
                    div()
                        .p_6()
                        .my_3()
                        .rounded_lg()
                        .bg(rgb(0xf4f7f1))
                        .child(if self.loading {
                            "正在读取任务…"
                        } else {
                            "没有符合条件的任务"
                        })
                        .child(small().mt_2().child(
                            "在日志中另起一行输入「- [ ] 要做的事」，保存后就能在这里找到。",
                        )),
                );
        }
        let mut previous = None;
        for (i, &item) in tasks.iter().take(board.limit).enumerate() {
            if previous != Some(item.date) {
                list = list.child(
                    small()
                        .mt_4()
                        .mb_2()
                        .child(item.date.format("%Y 年 %-m 月 %-d 日").to_string()),
                );
                previous = Some(item.date);
            }
            let mark = item.clone();
            let source = item.clone();
            let title = self
                .index
                .summaries
                .iter()
                .find(|s| s.date == item.date && s.name == item.name)
                .map(|s| s.title.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or("未命名日志");
            list =
                list.child(
                    tools()
                        .gap_2()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(
                            button(("mark", i), if item.task.done { "✓" } else { "" })
                                .flex_none()
                                .size(px(21.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .p_0()
                                .border_1()
                                .border_color(rgb(GREEN))
                                .text_color(rgb(0xffffff))
                                .when(item.task.done, |e| e.bg(rgb(GREEN)))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.toggle_task(&mark, cx)),
                                ),
                        )
                        .child(
                            button(("jump", i), "")
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .when(item.task.done, |e| {
                                            e.line_through().text_color(rgb(MUTED))
                                        })
                                        .child(if item.task.label.is_empty() {
                                            "未命名任务".to_owned()
                                        } else {
                                            item.task.label.clone()
                                        }),
                                )
                                .child(
                                    small().mt_1().truncate().child(format!(
                                        "{title}   ·   第 {} 行   ↗",
                                        item.task.line
                                    )),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.jump_to_task(&source, w, cx)
                                })),
                        ),
                );
        }
        if tasks.len() > board.limit {
            list = list.child(
                button(
                    "tasks-more",
                    format!("加载更多   ·   还有 {} 项", tasks.len() - board.limit),
                )
                .mt_3()
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(h) = &mut this.hub {
                        h.board.limit += 60;
                        cx.notify();
                    }
                })),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .child(div().text_xl().font_weight(FontWeight::BOLD).child("任务"))
                    .child(
                        button(
                            "reload-tasks",
                            if self.loading {
                                "刷新中…"
                            } else {
                                "刷新   F5"
                            },
                        )
                        .text_color(rgb(GREEN))
                        .on_click(cx.listener(|this, _, _, cx| this.rescan(cx))),
                    ),
            )
            .child(
                row()
                    .gap_3()
                    .flex_wrap()
                    .child(filters)
                    .child(input_box(&board.query).w(px(230.))),
            )
            .child(small().child("勾选会同步更新日志中的方框。点击任务文字可定位到原文。"))
            .when_some(self.index.warnings.first().cloned(), |e, msg| {
                e.child(small().text_color(rgb(0x963821)).child(msg))
            })
            .child(list)
    }
}
