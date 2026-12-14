use super::{hub::choice, *};
use crate::review::{Bucket, ENTRY_BATCH, Period, Recap, Review};

const PAPER: u32 = 0xf4f7f1;
const MOOD_BAR: u32 = 0xc18947;

impl Journal {
    pub(super) fn review_view(&self, h: &Hub, cx: &Context<Self>) -> Div {
        let review = &h.review;
        let data = review.data(&self.index);
        let periods = [
            Period::Anniversary,
            Period::Week,
            Period::Month,
            Period::Year,
        ];
        let selector = tools()
            .flex_wrap()
            .children(periods.into_iter().enumerate().map(|(i, period)| {
                choice(
                    ("review-period", i),
                    period.label(),
                    review.period == period,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_review(cx, |review| review.select(period))
                }))
            }));
        let interval = row()
            .gap_2()
            .flex_wrap()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(review.title()),
            )
            .child(
                tools()
                    .child(review_step(review.period, false, cx))
                    .child(review_step(review.period, true, cx))
                    .when(!review.at_origin(), |tools| {
                        tools.child(
                            button("review-reset", "回到所选日期")
                                .text_sm()
                                .text_color(rgb(GREEN))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.update_review(cx, Review::reset)
                                })),
                        )
                    }),
            );

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_xl().font_weight(FontWeight::BOLD).child("回顾"))
            .child(selector)
            .child(interval)
            .child(
                div()
                    .id("review-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&review.scroll)
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1000.))
                            .pb_5()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(review_stats(&data))
                            .child(review_trend(&data, review, cx))
                            .child(self.review_entries(&data, review, cx)),
                    ),
            )
    }

    fn update_review(&mut self, cx: &mut Context<Self>, update: impl FnOnce(&mut Review)) {
        if let Some(hub) = &mut self.hub {
            update(&mut hub.review);
            cx.notify();
        }
    }

    fn review_entries(&self, data: &Recap<'_>, review: &Review, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().mt_1().font_weight(FontWeight::SEMIBOLD).child("日志"))
            .when(data.entries.is_empty(), |el| {
                el.child(
                    small()
                        .rounded_md()
                        .bg(rgb(PAPER))
                        .p_3()
                        .child("这段时间没有正文记录。"),
                )
            })
            .children(
                data.entries
                    .iter()
                    .take(review.limit)
                    .enumerate()
                    .map(|(i, entry)| {
                        let date = entry.date;
                        let name = entry.name.clone();
                        let notebook = self.book_name(&entry.classification.notebook);
                        div()
                            .id(("review-entry", i))
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_3()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(LINE))
                            .px_3()
                            .py_2()
                            .cursor_pointer()
                            .hover(|el| el.bg(rgb(PAPER)))
                            .child(
                                small()
                                    .w(px(84.))
                                    .flex_none()
                                    .child(date.format("%Y-%m-%d").to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(entry.title.clone()),
                                    )
                                    .when(!entry.excerpt.is_empty(), |el| {
                                        el.child(small().truncate().child(entry.excerpt.clone()))
                                    }),
                            )
                            .child(small().max_w(px(110.)).truncate().child(notebook))
                            .child(icon!("chevron-right", 14.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_hub_entry(date, &name, window, cx);
                            }))
                    }),
            )
            .when(review.limit < data.entries.len(), |el| {
                el.child(
                    button("review-more", "加载更多日志")
                        .text_sm()
                        .text_color(rgb(GREEN))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_review(cx, |review| review.limit += ENTRY_BATCH)
                        })),
                )
            })
    }
}

fn review_step(period: Period, forward: bool, cx: &Context<Journal>) -> Stateful<Div> {
    let direction = if forward { "下一" } else { "上一" };
    button(
        ("review-step", usize::from(forward)),
        format!("{direction}{}", period.unit()),
    )
    .text_sm()
    .text_color(rgb(GREEN))
    .border_1()
    .border_color(rgb(LINE))
    .on_click(
        cx.listener(move |this, _, _, cx| this.update_review(cx, |review| review.step(forward))),
    )
}

fn review_stats(data: &Recap<'_>) -> Div {
    let mood = data
        .mood
        .map_or_else(|| "—".into(), |score| format!("{score:.1}"));
    let mut stats = vec![
        (data.entries.len().to_string(), "篇日志".to_owned()),
        (data.active_days.to_string(), "天有记录".to_owned()),
        (mood, format!("平均心情 · {} 天评分", data.rated_days)),
    ];
    if data.tasks > 0 {
        stats.push((
            format!("{}/{}", data.completed_tasks, data.tasks),
            "任务已完成".to_owned(),
        ));
    }
    div()
        .rounded_lg()
        .bg(rgb(PAPER))
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .children(stats.into_iter().map(|(value, label)| {
                    div()
                        .flex_1()
                        .min_w(px(110.))
                        .px_2()
                        .child(
                            div()
                                .text_xl()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(GREEN))
                                .child(value),
                        )
                        .child(small().child(label))
                })),
        )
        .when(!data.tags.is_empty(), |el| {
            el.child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(small().child("常用标签"))
                    .children(data.tags.iter().take(4).map(|(tag, count)| {
                        small()
                            .max_w(px(145.))
                            .truncate()
                            .bg(rgb(SOFT))
                            .rounded_full()
                            .px_2()
                            .py_1()
                            .text_color(rgb(GREEN))
                            .child(format!("#{tag} · {count}"))
                    })),
            )
        })
}

fn review_trend(data: &Recap<'_>, review: &Review, cx: &Context<Journal>) -> Div {
    if data.buckets.is_empty() {
        return small()
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE))
            .p_3()
            .child("往年同一天还没有日志、属性或心情记录。");
    }
    let max_entries = data
        .buckets
        .iter()
        .map(Bucket::entries)
        .max()
        .unwrap_or(1)
        .max(1);
    let title = if review.period == Period::Anniversary {
        "历年同期"
    } else {
        "记录趋势"
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .min_w_0()
        .rounded_lg()
        .border_1()
        .border_color(rgb(LINE))
        .p_3()
        .child(
            row()
                .flex_wrap()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(
                    tools()
                        .child(legend(GREEN, "日志篇数"))
                        .child(legend(MOOD_BAR, "平均心情 / 5")),
                ),
        )
        .child(
            div().flex().min_w_0().gap_1().children(
                data.buckets
                    .iter()
                    .enumerate()
                    .map(|(index, bucket)| chart_bucket(index, bucket, max_entries, cx)),
            ),
        )
        .child(small().child(
            if let Some(bucket) = review.hovered.and_then(|i| data.buckets.get(i)) {
                let mood = bucket
                    .mood()
                    .map(|m| format!("平均心情 {m:.1} / 5"))
                    .unwrap_or_else(|| "未评分".to_owned());
                let open = bucket
                    .date
                    .map(|date| format!("    ·    点击打开 {date}"))
                    .unwrap_or_default();
                format!(
                    "{}    ·    {} 篇日志    ·    {mood}{open}",
                    bucket.label,
                    bucket.entries()
                )
            } else {
                "移到柱形上查看数值，点击可打开该时段最后一个有记录的日期。".to_owned()
            },
        ))
}

fn legend(color: u32, text: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
        .child(small().child(text))
}

fn chart_bucket(
    index: usize,
    bucket: &Bucket,
    max_entries: usize,
    cx: &Context<Journal>,
) -> Stateful<Div> {
    let mood = bucket.mood();
    let entries = bucket.entries();
    let column = div()
        .id(("review-chart", index))
        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
            this.update_review(cx, |r| {
                if *inside {
                    r.hovered = Some(index);
                } else if r.hovered == Some(index) {
                    r.hovered = None;
                }
            });
        }))
        .flex_1()
        .min_w_0()
        .py_1()
        .rounded_md()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .child(
            div()
                .h(px(42.))
                .w_full()
                .max_w(px(48.))
                .flex()
                .items_end()
                .justify_center()
                .gap_1()
                .border_b_1()
                .border_color(rgb(LINE))
                .child(chart_bar(Some(entries as f32 / max_entries as f32), GREEN))
                .child(chart_bar(mood.map(|mood| mood / 5.), MOOD_BAR)),
        )
        .child(small().max_w_full().truncate().child(bucket.label.clone()));
    if let Some(date) = bucket.date {
        column
            .cursor_pointer()
            .hover(|el| el.bg(rgb(PAPER)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_hub_date(date, window, cx)))
    } else {
        column
    }
}

fn chart_bar(value: Option<f32>, color: u32) -> Div {
    let value = value.unwrap_or_default().clamp(0., 1.);
    div()
        .w(px(7.))
        .max_w_full()
        .rounded_t_sm()
        .h(px(39. * value))
        .bg(rgb(color))
}
