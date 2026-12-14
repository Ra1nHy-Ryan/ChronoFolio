use super::*;
use crate::templates::Manager;

impl Journal {
    pub(super) fn template_workspace(&self, m: &Manager, cx: &Context<Self>) -> Div {
        let book = &self.books.items[m.book];
        let dirty = m.dirty(cx);
        let current = book.default_template.as_deref();
        let assigned = m
            .original()
            .is_some_and(|t| Some(t.name.as_str()) == current);
        let mut list = div().id("library").flex_1().overflow_y_scroll();
        for (i, item) in m.items.iter().enumerate() {
            list = list.child(
                button(("library-item", i), "")
                    .py_2()
                    .mb_1()
                    .when(m.selected == Some(i), |e| e.bg(rgb(SOFT)))
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(GREEN))
                            .child(item.name.clone()),
                    )
                    .child(
                        small()
                            .truncate()
                            .child(draft_title(&item.body).chars().take(60).collect::<String>()),
                    )
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.select_template(Some(i), w, cx)),
                    ),
            );
        }
        let library = column()
            .w(px(220.))
            .flex_none()
            .bg(rgb(0xf3f6f0))
            .child(
                button("back", "")
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(GREEN))
                    .child(icon!("chevron-left", 16.))
                    .child("返回日志    Esc")
                    .on_click(cx.listener(|this, _, w, cx| this.exit_templates(false, w, cx))),
            )
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .child("模板管理"),
            )
            .child(
                primary("new-template", "＋ 新建模板    F2")
                    .on_click(cx.listener(|this, _, w, cx| this.select_template(None, w, cx))),
            )
            .child(
                small()
                    .mt_2()
                    .child(format!("我的模板 · {}", m.items.len())),
            )
            .child(list)
            .child(small().child("data/templates/"));

        let mut books = div().id("template-books").flex_1().overflow_y_scroll();
        for (i, b) in self
            .books
            .items
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.archived)
        {
            let label = match &b.default_template {
                None => "空白".to_owned(),
                Some(name) if m.items.iter().any(|t| t.name == *name) => name.clone(),
                Some(name) => format!("缺失 · {name}"),
            };
            books = books.child(
                button(("template-book", i), "")
                    .mb_1()
                    .py_2()
                    .when(m.book == i, |e| e.bg(rgb(SOFT)))
                    .child(
                        tools()
                            .child(icon!("book", 15.))
                            .child(div().truncate().child(b.name.clone())),
                    )
                    .child(small().mt_1().truncate().child(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(m) = &mut this.manager {
                            m.book = i;
                        }
                        cx.notify();
                    })),
            );
        }
        let defaults = column()
            .w(px(220.))
            .flex_none()
            .bg(rgb(0xfcfcfa))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .child("日志本默认模板"),
            )
            .child(small().child("选择日志本以预览替换效果。"))
            .child(books)
            .child(small().truncate().child(format!("已选 · {}", book.name)))
            .child(
                primary(
                    "assign",
                    if assigned {
                        "取消默认    F7"
                    } else {
                        "设为默认    F7"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| this.set_book_template(false, cx))),
            )
            .when(current.is_some() && !assigned, |e| {
                e.child(
                    button("clear", "恢复空白")
                        .on_click(cx.listener(|this, _, _, cx| this.set_book_template(true, cx))),
                )
            })
            .child(small().child("点击日志本旁的 ＋ 新建时自动应用。已有日志保持原样。"));

        let source = m.body.read(cx).committed();
        let pane = if m.preview {
            div().id("template-read").overflow_y_scroll()
        } else {
            m.editor_scroll.pane("template-edit", &m.body)
        };
        let editor =
            column()
                .flex_1()
                .min_w_0()
                .px_5()
                .child(
                    row()
                        .child(small().child(if m.preview {
                            "模板预览"
                        } else {
                            "Markdown"
                        }))
                        .child(
                            tools()
                                .child(
                                    button(
                                        "preview-template",
                                        if m.preview { "编辑 F4" } else { "预览 F4" },
                                    )
                                    .text_color(rgb(GREEN))
                                    .bg(rgb(SOFT))
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.preview_template(w, cx)),
                                    ),
                                )
                                .child(primary("save-template", "保存 F5").on_click(
                                    cx.listener(|this, _, w, cx| this.save_template(w, cx)),
                                )),
                        ),
                )
                .child(match m.original() {
                    Some(t) => div()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .truncate()
                        .child(t.name.clone()),
                    None => div()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(LINE))
                        .child(m.name.clone()),
                })
                .child(small().child(if m.preview {
                    format!(
                        "{}   /   {}   /   {}",
                        self.day.date,
                        self.active().time,
                        book.name
                    )
                } else {
                    "{{date}} 日期   {{time}} 时间   {{notebook}} 日志本".into()
                }))
                .child(
                    pane.track_focus(&self.reading_focus)
                        .flex_1()
                        .min_h_0()
                        .py_3()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .map(|el| {
                            if m.preview {
                                let text = chronofolio_core::expand_template(
                                    source,
                                    self.day.date,
                                    &self.active().time,
                                    &book.name,
                                );
                                if text.trim().is_empty() {
                                    el.child(small().child("模板正文为空"))
                                } else {
                                    el.child(reader::render(&text))
                                }
                            } else {
                                el.child(m.body.clone())
                            }
                        }),
                )
                .when_some(m.warning.clone(), |e, msg| {
                    e.child(small().text_color(rgb(0x963821)).child(msg))
                })
                .child(
                    row()
                        .child(small().child(if dirty {
                            "修改未保存"
                        } else if m.original().is_some() {
                            "已保存到本地"
                        } else {
                            "新模板"
                        }))
                        .when(dirty, |e| {
                            e.child(
                                button("discard-template", "放弃修改并返回")
                                    .text_xs()
                                    .text_color(rgb(0x963821))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.exit_templates(true, w, cx)
                                    })),
                            )
                        }),
                );

        div()
            .flex()
            .size_full()
            .on_action(cx.listener(|this, _: &EscapeView, w, cx| this.exit_templates(false, w, cx)))
            .on_action(cx.listener(|this, _: &Capture, w, cx| this.select_template(None, w, cx)))
            .on_action(cx.listener(|this, _: &Preview, w, cx| this.preview_template(w, cx)))
            .on_action(cx.listener(|this, _: &ManageBooks, w, cx| this.save_template(w, cx)))
            .on_action(cx.listener(|this, _: &Save, w, cx| this.save_template(w, cx)))
            .on_action(cx.listener(|this, _: &Star, _, cx| this.set_book_template(false, cx)))
            .child(library)
            .child(editor)
            .child(defaults)
    }
}
