use super::*;
macro_rules! icon {
    ($file:literal,$size:expr) => {
        svg()
            .data(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/",
                $file,
                ".svg"
            )))
            .text_color(rgb(GREEN))
            .size(px($size))
            .flex_none()
    };
}
fn tools() -> Div {
    div().flex().items_center().gap_2()
}
fn icon_button(id: &'static str, symbol: Svg) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .p_2()
        .hover(|e| e.bg(rgb(SOFT)))
        .child(symbol)
}
mod fields;
mod hub;
mod organize;
mod quick;
mod review;
mod tasks;
mod templates;
mod workspace;
use chrono::Months;
use chronofolio_core::{calendar, draft_title};
use ely_core::forms::Slider;

const GREEN: u32 = 0x326448;
const MUTED: u32 = 0x687e70;
const SOFT: u32 = 0xe2eee4;
const LINE: u32 = 0xe2e9e2;
const MOODS: [&str; 6] = ["未评分", "很差", "较差", "一般", "不错", "很好"];

fn row() -> Div {
    div().flex().items_center().justify_between()
}
fn column() -> Div {
    div()
        .flex()
        .flex_col()
        .h_full()
        .gap_3()
        .p_4()
        .border_r_1()
        .border_color(rgb(LINE))
}
fn small() -> Div {
    div().text_xs().text_color(rgb(MUTED))
}
fn button(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .rounded_md()
        .cursor_pointer()
        .px_2()
        .py_1()
        .hover(|e| e.bg(rgb(SOFT)))
        .child(text.into())
}
fn primary(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .rounded_md()
        .cursor_pointer()
        .px_4()
        .py_2()
        .bg(rgb(GREEN))
        .text_color(rgb(0xffffff))
        .hover(|e| e.bg(rgb(0x254e38)))
        .child(text)
}

impl Journal {
    fn writing_pane(
        &self,
        read: bool,
        text: &str,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let pane = if read {
            div().id("read").overflow_y_scroll()
        } else {
            self.editor_scroll.pane("editor", &self.editor)
        };
        pane.flex_1()
            .min_w_0()
            .when(self.preview || !read, |el| {
                el.track_focus(&self.reading_focus)
            })
            .when(read && self.split, |el| {
                el.pl_4().border_l_1().border_color(rgb(LINE))
            })
            .when(!read && self.split, |el| el.pr_4())
            .child(
                div()
                    .w_full()
                    .max_w(px(850.))
                    .mx_auto()
                    .py_3()
                    .px_2()
                    .when(
                        self.slot == Some(0) && !self.focus_mode && !self.split,
                        |e| {
                            e.child(
                                img(self.cover.clone())
                                    .w_full()
                                    .aspect_ratio(4.0)
                                    .h(px(if compact { 92. } else { 148. }))
                                    .object_fit(ObjectFit::Cover)
                                    .rounded_lg()
                                    .mb_5(),
                            )
                        },
                    )
                    .when(self.split, |el| {
                        el.child(small().mb_3().child(if read {
                            "实时预览"
                        } else {
                            "Markdown"
                        }))
                    })
                    .map(|el| match (read, text.trim().is_empty()) {
                        (false, _) => el.child(self.editor.clone()),
                        (true, true) => el.child(small().child(if self.split {
                            "输入后在此实时预览。"
                        } else {
                            "暂无内容，切换到编辑模式开始记录。"
                        })),
                        (true, false) => el.child(reader::render_entry(text, self, cx)),
                    }),
            )
    }

    fn sidebar(&self, short: bool, cx: &Context<Self>) -> impl IntoElement {
        let today = Local::now().date_naive();
        let mut grid = div().flex().flex_col().gap_1().text_xs();
        for week in calendar(self.month).chunks(7) {
            grid = grid.child(row().children(week.iter().flatten().map(|&date| {
                let chosen = date == self.day.date;
                div()
                    .id(("date", date.num_days_from_ce() as u32))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(26.))
                    .rounded_full()
                    .cursor_pointer()
                    .when(!chosen, |e| e.hover(|s| s.bg(rgb(SOFT))))
                    .when(date.month() != self.month.month(), |e| {
                        e.text_color(rgb(0xa6b3a8))
                    })
                    .when(date == today, |e| e.border_1().border_color(rgb(GREEN)))
                    .when(chosen, |e| e.bg(rgb(GREEN)).text_color(rgb(0xffffff)))
                    .child(date.day().to_string())
                    .when(self.marked.contains(&date), |el| {
                        el.relative().child(
                            div()
                                .absolute()
                                .bottom(px(2.))
                                .size(px(3.))
                                .rounded_full()
                                .bg(rgb(if chosen { 0xffffff } else { GREEN })),
                        )
                    })
                    .on_click(cx.listener(move |this, _, w, cx| this.go(date, w, cx)))
            })));
        }
        column()
            .w(px(222.))
            .gap_1()
            .id("sidebar")
            .overflow_y_scroll()
            .flex_none()
            .bg(rgb(0xf3f6f0))
            .child(
                tools()
                    .mt_1()
                    .mb_2()
                    .text_color(rgb(GREEN))
                    .child(icon!("leaf", 28.))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(GREEN))
                            .child("ChronoFolio"),
                    ),
            )
            .child(
                primary("create", "")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(icon!("plus", 17.).text_color(rgb(0xffffff)))
                    .child("快速记录   F12")
                    .on_click(cx.listener(|this, _, _, cx| this.open_quick(cx))),
            )
            .child(
                button("in-place", "")
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(icon!("square-pen", 17.))
                    .child("选中日新建   F2")
                    .on_click(cx.listener(|this, _, w, cx| this.capture("default", true, w, cx))),
            )
            .child(
                button("today", "")
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(icon!("sun", 17.))
                    .child("今日")
                    .when(
                        !self.browsing && self.day.date == today && self.slot.is_some(),
                        |e| e.bg(rgb(SOFT)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.go(today, w, cx))),
            )
            .child(
                button("favorites", "")
                    .flex()
                    .gap_2()
                    .items_center()
                    .py_1()
                    .child(icon!("star", 17.))
                    .child("收藏")
                    .when(self.filters.favorite, |el| el.bg(rgb(SOFT)))
                    .on_click(
                        cx.listener(|this, _, w, cx| this.filter_by(Criterion::Favorite, w, cx)),
                    ),
            )
            .child(
                button("all", "")
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(icon!("book-open", 17.))
                    .child("全部日志")
                    .when(self.browsing && self.filters == Filters::default(), |el| {
                        el.bg(rgb(SOFT)).text_color(rgb(GREEN))
                    })
                    .on_click(cx.listener(|this, _, w, cx| this.browse(false, w, cx))),
            )
            .when(self.legacy.is_some(), |e| {
                e.child(
                    button("legacy", "")
                        .flex()
                        .items_center()
                        .gap_2()
                        .py_2()
                        .child(icon!("file-text", 17.))
                        .child("旧版草稿")
                        .when(self.slot.is_none(), |b| b.bg(rgb(SOFT)))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.leave_list();
                            this.select(None, w, cx);
                        })),
                )
            })
            .when(!short || !self.show_calendar, |el| {
                el.child(self.navigation(cx))
            })
            .child(
                row()
                    .child(
                        button("tasks", "任务")
                            .text_xs()
                            .text_color(rgb(GREEN))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.show_page(Page::Tasks, w, cx)),
                            ),
                    )
                    .child(
                        button("review", "回顾")
                            .text_xs()
                            .text_color(rgb(GREEN))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.show_page(Page::Review, w, cx)),
                            ),
                    )
                    .child(
                        button("data-tools", "数据")
                            .text_xs()
                            .text_color(rgb(GREEN))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.show_page(Page::Data, w, cx)),
                            ),
                    )
                    .child(
                        button("settings", "设置")
                            .text_xs()
                            .text_color(rgb(GREEN))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.show_page(Page::Settings, w, cx)),
                            ),
                    ),
            )
            .when(short, |el| {
                el.child(
                    button("calendar-mode", "")
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(GREEN))
                        .child(icon!("calendar-days", 16.))
                        .child(if self.show_calendar {
                            "收起月历".to_owned()
                        } else {
                            format!("展开月历    {}", self.day.date)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_calendar = !this.show_calendar;
                            cx.notify();
                        })),
                )
            })
            .when(!short || self.show_calendar, |el| {
                el.child(
                    row()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.month.format("%Y 年 %-m 月").to_string()),
                        )
                        .children([false, true].map(|next| {
                            button(("month", next as usize), "")
                                .child(if next {
                                    icon!("chevron-right", 15.)
                                } else {
                                    icon!("chevron-left", 15.)
                                })
                                .text_lg()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let m = if next {
                                        this.month.checked_add_months(Months::new(1))
                                    } else {
                                        this.month.checked_sub_months(Months::new(1))
                                    };
                                    if let Some(m) = m
                                        && (1..=9999).contains(&m.year())
                                    {
                                        this.month = m;
                                        this.refresh_marks();
                                        cx.notify();
                                    }
                                }))
                        })),
                )
                .child(
                    row().children(
                        ["一", "二", "三", "四", "五", "六", "日"]
                            .map(|d| small().w(px(26.)).text_center().child(d)),
                    ),
                )
                .child(grid)
                .when(!short, |el| {
                    el.child(
                        small()
                            .mt_1()
                            .child(format!("记录日期  ·  {}", self.day.date)),
                    )
                })
            })
    }

    fn card(&self, i: usize, cx: &Context<Self>) -> impl IntoElement {
        let entry = &self.day.entries[i];
        let selected = self.slot == Some(i);
        let text = if selected {
            self.editor.read(cx).committed()
        } else {
            &entry.body
        };
        let title = if text.is_empty() {
            if entry.daily {
                "写下这一天"
            } else {
                "新记录"
            }
        } else {
            draft_title(text)
        };
        let excerpt = text
            .lines()
            .skip_while(|l| l.trim().is_empty())
            .skip(1)
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        div()
            .id(("card", i))
            .rounded_lg()
            .mb_2()
            .p_3()
            .cursor_pointer()
            .border_1()
            .border_color(rgb(if selected { 0xd3e5d6 } else { LINE }))
            .bg(rgb(if selected { 0xe9f2e9 } else { 0xffffff }))
            .hover(|s| s.bg(rgb(SOFT)))
            .child(
                row()
                    .child(self.classification_label(&entry.classification, entry.daily))
                    .child(small().child(if entry.is_saved() {
                        entry.time.clone()
                    } else {
                        "待记录".to_owned()
                    })),
            )
            .child(
                div()
                    .mt_2()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.chars().take(48).collect::<String>()),
            )
            .when(!excerpt.is_empty(), |e| {
                e.child(
                    small()
                        .mt_1()
                        .truncate()
                        .child(excerpt.chars().take(60).collect::<String>()),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| this.select(Some(i), w, cx)))
    }

    fn all_entries(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let query = fold(self.search.read(cx).committed().trim());
        let matches = self.matching_entries(&query);
        let mut cards = div().id("archive").flex_1().overflow_y_scroll();
        let mut last = None;
        for (i, item) in matches.iter().take(self.limit).enumerate() {
            let date = item.date;
            if last != Some(date) {
                cards = cards.child(
                    small()
                        .mt_3()
                        .mb_2()
                        .child(date.format("%Y 年 %-m 月 %-d 日").to_string()),
                );
                last = Some(date);
            }
            let name = item.name.clone();
            let current =
                self.slot.is_some() && self.day.date == date && self.active().name() == name;
            cards = cards.child(
                div()
                    .id(("result", i))
                    .rounded_lg()
                    .p_3()
                    .mb_1()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(SOFT)))
                    .when(current, |el| el.bg(rgb(0xe9f2e9)))
                    .child(
                        row()
                            .child(self.classification_label(&item.classification, item.daily))
                            .child(small().child(item.time.clone())),
                    )
                    .child(
                        div()
                            .mt_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(if item.title.is_empty() {
                                "未命名日志".into()
                            } else {
                                item.title.clone()
                            }),
                    )
                    .child(
                        small().mt_1().truncate().child(search_excerpt(
                            self.snippets
                                .get(&(item.date, name.clone()))
                                .unwrap_or(&item.excerpt),
                            &query,
                        )),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_result(date, &name, w, cx);
                    })),
            );
        }
        column()
            .w(px(if compact { 242. } else { 284. }))
            .flex_none()
            .bg(rgb(0xfcfcfa))
            .child(
                row()
                    .child(div().text_lg().font_weight(FontWeight::BOLD).child(
                        if self.filters.favorite {
                            "收藏"
                        } else {
                            "全部日志"
                        },
                    ))
                    .child(
                        icon_button("back", icon!("x", 16.))
                            .on_click(cx.listener(|this, _, w, cx| this.escape_view(w, cx))),
                    ),
            )
            .when(self.filters != Filters::default(), |e| {
                e.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .when_some(self.filters.book.clone(), |el, id| {
                            el.child(
                                button("unbook", format!("{} ×", self.book_name(&id)))
                                    .max_w_full()
                                    .truncate()
                                    .text_xs()
                                    .bg(rgb(SOFT))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.filter_by(Criterion::Book(id.clone()), w, cx)
                                    })),
                            )
                        })
                        .when_some(self.filters.tag.clone(), |el, tag| {
                            el.child(
                                button("untag", format!("#{tag} ×"))
                                    .max_w_full()
                                    .truncate()
                                    .text_xs()
                                    .bg(rgb(SOFT))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.filter_by(Criterion::Tag(tag.clone()), w, cx)
                                    })),
                            )
                        })
                        .when(self.filters.favorite, |el| {
                            el.child(
                                button("unstar", "★ 收藏 ×")
                                    .text_xs()
                                    .bg(rgb(SOFT))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.filter_by(Criterion::Favorite, w, cx)
                                    })),
                            )
                        }),
                )
            })
            .child(self.search.clone())
            .when(!self.index.warnings.is_empty(), |e| {
                e.child(
                    button(
                        "browse-warnings",
                        format!("{} 条读取提示 · 查看详情", self.index.warnings.len()),
                    )
                    .text_xs()
                    .text_color(rgb(0x963821))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.workspace.area = crate::workspace::Area::Archives;
                        this.show_page(Page::Data, w, cx);
                    })),
                )
            })
            .child(small().child(if self.loading || self.querying.is_some() {
                "正在读取日志…".to_owned()
            } else if matches.is_empty() {
                "没有匹配的日志".into()
            } else {
                format!("{} 篇记录   ·   回车打开首篇", matches.len())
            }))
            .child(cards.when(matches.len() > self.limit, |c| {
                c.child(
                    button("more", "加载更多").on_click(cx.listener(|this, _, _, cx| {
                        this.limit += 60;
                        cx.notify();
                    })),
                )
            }))
    }

    fn list(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let date = self.day.date;
        let mood = self.day.mood.unwrap_or(0);
        let weak = cx.weak_entity();
        column()
            .w(px(if compact { 242. } else { 284. }))
            .flex_none()
            .bg(rgb(0xfcfcfa))
            .child(
                row()
                    .id("find")
                    .cursor_pointer()
                    .rounded_lg()
                    .px_3()
                    .py_2()
                    .bg(rgb(0xeff1ed))
                    .text_color(rgb(MUTED))
                    .child(tools().child(icon!("search", 16.)).child("搜索日志"))
                    .child(small().child("Ctrl K"))
                    .on_click(cx.listener(|this, _, w, cx| this.browse(true, w, cx))),
            )
            .child(
                row()
                    .mt_1()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child(date.format("%-m月%-d日").to_string()),
                    )
                    .child(small().child(format!(
                        "{} 年 · 星期{}",
                        date.year(),
                        ["一", "二", "三", "四", "五", "六", "日"]
                            [date.weekday().num_days_from_monday() as usize]
                    ))),
            )
            .child(
                row()
                    .mt_2()
                    .child(small().child(format!("当天心情 · {}", MOODS[mood as usize])))
                    .child(
                        button("clear", "清除")
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .on_click(cx.listener(|this, _, _, cx| this.rate(None, cx))),
                    ),
            )
            .child(row().children((1u8..=5).map(|n| {
                div()
                    .id(("mood", n as usize))
                    .cursor_pointer()
                    .rounded_full()
                    .p_1()
                    .hover(|s| s.bg(rgb(SOFT)))
                    .child(
                        match n {
                            1 => icon!("face-angry", 22.),
                            2 => icon!("face-slightly-frowning", 22.),
                            3 => icon!("face-neutral", 22.),
                            4 => icon!("face-slightly-smiling", 22.),
                            _ => icon!("face-grinning", 22.),
                        }
                        .text_color(rgb(if mood == n {
                            0x895c1f
                        } else {
                            MUTED
                        })),
                    )
                    .when(mood == n, |b| b.bg(rgb(0xf9e2ad)).text_color(rgb(0x764e1a)))
                    .on_click(cx.listener(move |this, _, _, cx| this.rate(Some(n), cx)))
            })))
            .child(
                div().px_4().when(mood == 0, |s| s.opacity(0.45)).child(
                    Slider::new("rating", f64::from(if mood == 0 { 3 } else { mood }))
                        .range(1., 5.)
                        .step(1.)
                        .label("当天心情")
                        .on_change(move |v, _, cx| {
                            let _ = weak.update(cx, |this, cx| this.rate(Some(v as u8), cx));
                        }),
                ),
            )
            .child(
                div()
                    .id("entries")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(small().mb_2().mt_2().child("每日主日记"))
                    .child(self.card(0, cx))
                    .child(
                        row()
                            .mt_3()
                            .mb_2()
                            .child(
                                small().child(format!("独立日志 · {}", self.day.entries.len() - 1)),
                            )
                            .child(
                                button("new", "")
                                    .flex()
                                    .gap_1()
                                    .items_center()
                                    .child(icon!("square-pen", 14.))
                                    .child("新建空白")
                                    .text_xs()
                                    .text_color(rgb(GREEN))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.capture("default", false, w, cx)
                                    })),
                            ),
                    )
                    .children((1..self.day.entries.len()).map(|i| self.card(i, cx))),
            )
    }
}

fn search_excerpt(excerpt: &str, query: &str) -> StyledText {
    let highlights = chronofolio_core::search::first_match(excerpt, query).map(|range| {
        (
            range,
            HighlightStyle {
                background_color: Some(rgb(0xf4e3ac).into()),
                color: Some(rgb(0x423410).into()),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )
    });
    StyledText::new(excerpt.to_owned()).with_highlights(highlights)
}

impl Render for Journal {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let short = w.viewport_size().height < px(680.);
        let compact = w.viewport_size().width < px(990.) && !self.focus_mode && !self.split;
        let text = self.editor.read(cx).committed();
        let entry = self.active();
        let status = if self.waiting_to_save {
            "正在等待写入，稍后自动重试"
        } else if self.error.is_some() {
            "未保存"
        } else if self.settings.autosave_ms == 0 && text != entry.body {
            "已修改 · Ctrl+S 保存"
        } else if text != entry.body {
            "等待保存…"
        } else if entry.is_saved() {
            "已保存到本地"
        } else {
            if self.settings.autosave_ms == 0 {
                "Ctrl+S 保存"
            } else {
                "输入后自动保存"
            }
        };
        let heading = match self.slot {
            Some(i) if compact => format!(
                "{} · {}",
                self.day.date.format("%-m/%-d"),
                if i == 0 { "主日记" } else { "随手记" }
            ),
            None => "旧版草稿  /  draft.md".to_owned(),
            Some(i) => format!(
                "{}   /   {}",
                self.day.date,
                if i == 0 { "主日记" } else { "随手记" }
            ),
        };
        let shell = div()
            .map(|el| {
                #[cfg(feature = "visual-test")]
                let el = el.on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                    check_settings::key(this, &event.keystroke.key, w, cx);
                    check_journal::key(this, &event.keystroke.key, w, cx);
                    check_data::key(this, &event.keystroke.key, w, cx);
                    check_input::key(this, &event.keystroke.key, w, cx);
                    // Exercise a past date and reopen the newest record without screen coordinates.
                    if this.manager.is_none() && event.keystroke.key == "f11" {
                        this.go(Local::now().date_naive().pred_opt().unwrap(), w, cx);
                    }
                    if this.manager.is_none()
                        && event.keystroke.key == "f13"
                        && this.day.entries.len() > 1
                    {
                        this.select(Some(1), w, cx);
                    }
                    if event.keystroke.key == "f9" {
                        let dir = std::env::current_exe()
                            .unwrap()
                            .parent()
                            .unwrap()
                            .join("data");
                        w.render_to_image()
                            .unwrap()
                            .save(dir.join("native-test.png"))
                            .unwrap();
                    }
                }));
                el
            })
            .size_full()
            .flex()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x263c32))
            .font_family("Microsoft YaHei UI")
            .text_sm()
            .on_action(cx.listener(|this, _: &QuickCapture, _, cx| this.open_quick(cx)));
        if let Some(manager) = &self.manager {
            return shell.child(self.template_workspace(manager, cx));
        }
        if let Some(hub) = &self.hub {
            return shell.child(self.hub_view(hub, cx));
        }
        shell
            .on_action(
                cx.listener(|this, _: &Preferences, w, cx| this.show_page(Page::Settings, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Properties, w, cx| this.show_page(Page::Values, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ReviewJournal, w, cx| this.show_page(Page::Review, w, cx)),
            )
            .on_action(cx.listener(|this, _: &TaskBoard, w, cx| this.show_page(Page::Tasks, w, cx)))
            .on_action(cx.listener(|this, _: &DataTools, w, cx| this.show_page(Page::Data, w, cx)))
            .on_action(cx.listener(|this, _: &Split, w, cx| this.toggle_split(w, cx)))
            .on_action(cx.listener(|this, _: &AttachFile, w, cx| this.choose_attachment(w, cx)))
            .on_action(cx.listener(|this, _: &ManageTemplates, w, cx| this.manage_templates(w, cx)))
            .on_action(
                cx.listener(|this, _: &BlankCapture, w, cx| this.capture("default", false, w, cx)),
            )
            .on_action(cx.listener(|this, _: &Star, _, cx| this.toggle_star(cx)))
            .on_action(
                cx.listener(|this, _: &Organize, w, cx| this.show_panel(Panel::Classify, w, cx)),
            )
            .on_action(cx.listener(|this, _: &ManageBooks, w, cx| {
                this.show_panel(Panel::Books(None), w, cx)
            }))
            .on_action(cx.listener(|this, _: &Capture, w, cx| this.capture("default", true, w, cx)))
            .on_action(cx.listener(|this, _: &ChooseTemplate, w, cx| this.choose_template(w, cx)))
            .on_action(cx.listener(|this, _: &Save, _, cx| {
                this.flush(cx);
            }))
            .on_action(
                cx.listener(|this, _: &Today, w, cx| this.go(Local::now().date_naive(), w, cx)),
            )
            .on_action(cx.listener(|this, _: &Preview, w, cx| this.toggle_preview(w, cx)))
            .on_action(cx.listener(|this, _: &FocusMode, w, cx| this.toggle_focus(w, cx)))
            .on_action(cx.listener(|this, _: &EscapeView, w, cx| this.escape_view(w, cx)))
            .on_action(cx.listener(|this, _: &Find, w, cx| this.browse(true, w, cx)))
            .on_action(cx.listener(|this, _: &Browse, w, cx| this.browse(false, w, cx)))
            .when(!self.focus_mode && !self.split, |el| {
                el.child(self.sidebar(short, cx)).map(|el| {
                    if let Some((Panel::Templates(items), input)) = &self.panel {
                        el.child(self.template_panel(items, input, cx))
                    } else if let Some((panel, input)) = &self.panel {
                        el.child(self.organization_panel(panel, input, cx))
                    } else if self.browsing {
                        el.child(self.all_entries(compact, cx))
                    } else {
                        el.child(self.list(compact, cx))
                    }
                })
            })
            .child(
                column()
                    .min_w_0()
                    .flex_1()
                    .px_6()
                    .when(compact, |el| el.px_3().gap_2())
                    .child(
                        row()
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .pb_3()
                            .child(
                                tools()
                                    .text_color(rgb(MUTED))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(icon!("calendar-days", 16.))
                                    .child(small().truncate().child(heading)),
                            )
                            .child(
                                tools()
                                    .flex_none()
                                    .gap_1()
                                    .when(!self.preview, |el| {
                                        el.child(button("save", "保存").text_xs().on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.flush(cx);
                                            }),
                                        ))
                                    })
                                    .child(
                                        button("split", if self.split { "单栏" } else { "分栏" })
                                            .text_xs()
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.toggle_split(w, cx)
                                            })),
                                    )
                                    .when(!self.preview && self.slot.is_some(), |e| {
                                        e.child(button("attach", "附件").text_xs().on_click(
                                            cx.listener(|this, _, w, cx| {
                                                this.choose_attachment(w, cx)
                                            }),
                                        ))
                                    })
                                    .child(
                                        button("preview", "")
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .bg(rgb(SOFT))
                                            .text_color(rgb(GREEN))
                                            .child(if self.preview {
                                                icon!("pen-line", 15.)
                                            } else {
                                                icon!("eye", 15.)
                                            })
                                            .child(if self.preview { "编辑" } else { "预览" })
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.toggle_preview(w, cx)
                                            })),
                                    )
                                    .child(
                                        icon_button(
                                            "focus",
                                            if self.focus_mode {
                                                icon!("minimize-2", 16.)
                                            } else {
                                                icon!("maximize-2", 16.)
                                            },
                                        )
                                        .on_click(
                                            cx.listener(|this, _, w, cx| this.toggle_focus(w, cx)),
                                        ),
                                    ),
                            ),
                    )
                    .when(
                        self.slot.is_some() && !self.focus_mode && !self.split,
                        |el| el.child(self.classification_bar(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .child(self.writing_pane(self.preview, text, compact || short, cx))
                            .when(self.split, |e| {
                                e.child(self.writing_pane(true, text, false, cx))
                            }),
                    )
                    .when(!self.day.unreadable.is_empty(), |el| {
                        el.child(small().text_color(rgb(0x963821)).child(format!(
                            "{} 有 {} 个文件无法读取，已保留原件。请检查 {} 等文件的格式与权限。",
                            self.day.date,
                            self.day.unreadable.len(),
                            self.day.unreadable[0]
                        )))
                    })
                    .when(self.importing, |e| {
                        e.child(small().child("正在复制并校验附件，请稍候…"))
                    })
                    .when(
                        self.workspace.running.is_some()
                            || self.workspace.issue.is_some()
                            || !self.workspace.recoveries.is_empty()
                            || !self.workspace.diagnostics.is_empty(),
                        |el| el.child(self.workspace_alert(cx)),
                    )
                    .when(self.pending_links.is_some(), |e| {
                        e.child(
                            button("insert-links", "完成输入后，点击插入刚导入的附件")
                                .text_color(rgb(GREEN))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.insert_attachment_links(w, cx)
                                })),
                        )
                    })
                    .when(self.editor.read(cx).edits().1, |e| {
                        e.child(small().child("正在组字，请完成输入后再切换或关闭。"))
                    })
                    .when_some(
                        self.template_notice
                            .clone()
                            .filter(|_| self.can_apply_template(cx)),
                        |e, msg| e.child(small().text_color(rgb(0x963821)).child(msg)),
                    )
                    .when_some(self.shortcut_warning.clone(), |e, msg| {
                        e.child(
                            button("shortcut-problem", msg)
                                .text_xs()
                                .text_color(rgb(0x963821))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.show_page(Page::Settings, w, cx)
                                })),
                        )
                    })
                    .when_some(self.notice.clone(), |e, msg| {
                        e.child(div().text_color(rgb(0x963821)).child(msg))
                    })
                    .when_some(self.draft.warning.clone(), |e, msg| {
                        e.child(small().text_color(rgb(0x963821)).child(msg))
                    })
                    .when_some(
                        self.error.clone().or_else(|| self.external.clone()),
                        |e, msg| {
                            let dirty = text != entry.body;
                            e.child(small().text_color(rgb(0x963821)).child(msg)).child(
                                tools()
                                    .flex_wrap()
                                    .child(
                                        button("conflict-copy", "另存为独立日志")
                                            .bg(rgb(SOFT))
                                            .text_color(rgb(GREEN))
                                            .on_click(
                                                cx.listener(|this, _, w, cx| this.save_copy(w, cx)),
                                            ),
                                    )
                                    .child(
                                        button(
                                            "reload",
                                            if dirty && self.discard_confirm {
                                                "确认放弃修改并重载"
                                            } else {
                                                "重新读取原文件"
                                            },
                                        )
                                        .text_color(rgb(0x963821))
                                        .on_click(
                                            cx.listener(|this, _, w, cx| this.reload_entry(w, cx)),
                                        ),
                                    )
                                    .when(self.discard_confirm, |e| {
                                        e.child(button("cancel-discard", "取消").on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.discard_confirm = false;
                                                cx.notify();
                                            }),
                                        ))
                                    })
                                    .when(self.discard_confirm && self.error.is_some(), |e| {
                                        e.child(
                                            button("discard", "放弃未保存的修改并退出")
                                                .text_color(rgb(0xa53d30))
                                                .on_click(cx.listener(|this, _, w, cx| {
                                                    if this.close_quick(cx) {
                                                        this.draft.clear(&this.data);
                                                        this.shortcut = None;
                                                        w.remove_window();
                                                    }
                                                })),
                                        )
                                    }),
                            )
                        },
                    )
                    .child(
                        row()
                            .child(
                                tools()
                                    .text_color(rgb(MUTED))
                                    .when(status == "已保存到本地", |t| {
                                        t.child(icon!("check", 14.))
                                    })
                                    .child(small().child(status)),
                            )
                            .child(small().child(format!(
                                "{} 字    ·    Markdown",
                                text.chars().filter(|c| !c.is_whitespace()).count()
                            ))),
                    ),
            )
    }
}
