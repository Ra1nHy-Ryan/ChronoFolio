use super::*;

impl Journal {
    pub(super) fn template_panel(
        &self,
        items: &[chronofolio_storage::Template],
        input: &Entity<TextInput>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let query = fold(input.read(cx).committed().trim());
        let mut list = div().id("templates").flex_1().overflow_y_scroll();
        let mut first = true;
        for (i, item) in items.iter().enumerate() {
            if !fold(&item.name).contains(&query) {
                continue;
            }
            list = list.child(
                button(("template", i), "")
                    .py_2()
                    .mb_1()
                    .when(first, |el| el.bg(rgb(SOFT)))
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(GREEN))
                            .child(item.name.clone()),
                    )
                    .child(
                        small()
                            .truncate()
                            .child(draft_title(&item.body).chars().take(80).collect::<String>()),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.apply_template(i, w, cx))),
            );
            first = false;
        }
        if first {
            list = list.child(small().child(if items.is_empty() {
                "暂无模板。点击下方「管理模板」新建，或将 UTF-8 的 .md 文件放入 data/templates。"
            } else {
                "没有匹配的模板"
            }));
        }
        column()
            .w(px(284.))
            .flex_none()
            .bg(rgb(0xfcfcfa))
            .child(
                row()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("选择模板"),
                    )
                    .child(
                        icon_button("close-templates", icon!("x", 16.))
                            .on_click(cx.listener(|this, _, w, cx| this.escape_view(w, cx))),
                    ),
            )
            .child(
                div()
                    .bg(rgb(0xffffff))
                    .rounded_md()
                    .p_2()
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(input.clone()),
            )
            .child(small().child("点击应用，或按 Enter 使用首项"))
            .child(list)
            .child(
                button("manage-templates", "管理模板   F1")
                    .text_color(rgb(GREEN))
                    .on_click(cx.listener(|this, _, w, cx| this.manage_templates(w, cx))),
            )
            .child(
                button("blank", "保持空白   Esc")
                    .text_color(rgb(GREEN))
                    .on_click(cx.listener(|this, _, w, cx| this.escape_view(w, cx))),
            )
    }

    pub(super) fn navigation(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut nav = div()
            .id("organization")
            .flex_1()
            .min_h(px(132.))
            .overflow_y_scroll()
            .child(
                button("template-library", "")
                    .flex()
                    .gap_2()
                    .items_center()
                    .py_2()
                    .child(icon!("file-text", 17.))
                    .child("模板管理")
                    .on_click(cx.listener(|this, _, w, cx| this.manage_templates(w, cx))),
            )
            .child(
                button("favorites", "")
                    .flex()
                    .gap_2()
                    .items_center()
                    .py_2()
                    .child(icon!("star", 17.))
                    .child("收藏")
                    .when(self.filters.favorite, |el| el.bg(rgb(SOFT)))
                    .on_click(
                        cx.listener(|this, _, w, cx| this.filter_by(Criterion::Favorite, w, cx)),
                    ),
            )
            .child(
                row().mt_2().mb_1().child(small().child("日志本")).child(
                    button("manage", "管理  ＋")
                        .text_xs()
                        .text_color(rgb(GREEN))
                        .on_click(
                            cx.listener(|this, _, w, cx| {
                                this.show_panel(Panel::Books(None), w, cx)
                            }),
                        ),
                ),
            );
        for (i, b) in self
            .books
            .items
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.archived)
        {
            let id = b.id.clone();
            let target = id.clone();
            nav = nav.child(
                row()
                    .child(
                        button(("book", i), "")
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .py_1()
                            .child(
                                icon!("book", 15.)
                                    .text_color(rgb([0xb17f58, 0x6685a4, 0x7f749f, GREEN][i % 4])),
                            )
                            .child(div().truncate().child(b.name.clone()))
                            .when(self.filters.book.as_ref() == Some(&id), |e| e.bg(rgb(SOFT)))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.filter_by(Criterion::Book(id.clone()), w, cx)
                            })),
                    )
                    .child(
                        button(("book-new", i), "＋")
                            .text_color(rgb(GREEN))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.capture(&target, true, w, cx)
                            })),
                    ),
            );
        }
        nav.child(
            row().mt_2().mb_1().child(small().child("标签")).child(
                icon_button("classify", icon!("tag", 14.)).on_click(
                    cx.listener(|this, _, w, cx| this.show_panel(Panel::Classify, w, cx)),
                ),
            ),
        )
        .child(div().flex().flex_wrap().gap_1().children(
            self.tags.iter().enumerate().map(|(i, tag)| {
                let tag = tag.clone();
                button(("tag", i), format!("#{tag}"))
                    .max_w_full()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(GREEN))
                    .when(self.filters.tag.as_ref() == Some(&tag), |e| e.bg(rgb(SOFT)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.filter_by(Criterion::Tag(tag.clone()), w, cx)
                    }))
            }),
        ))
    }

    pub(super) fn organization_panel(
        &self,
        panel: &Panel,
        input: &Entity<TextInput>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let editing = *panel == Panel::Classify;
        let current = &self.active().classification;
        let mut content = div().id("org-list").flex_1().overflow_y_scroll();
        if editing {
            content = content.child(small().mb_2().child("所属日志本"));
        }
        for (i, b) in self.books.items.iter().enumerate() {
            let id = b.id.clone();
            if editing {
                if b.archived && current.notebook != id {
                    continue;
                }
                content = content.child(
                    button(("move", i), "")
                        .py_2()
                        .mb_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon!("book", 15.))
                        .child(div().flex_1().truncate().child(self.book_name(&id)))
                        .when(current.notebook == id, |e| {
                            e.bg(rgb(SOFT)).child(icon!("check", 16.))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let mut value = this.active().classification.clone();
                            value.notebook = id.clone();
                            this.reclassify(value, cx);
                        })),
                );
            } else {
                let rename = id.clone();
                let archived = b.archived;
                content = content.child(
                    row()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(div().flex_1().truncate().child(b.name.clone()))
                        .child(
                            button(("rename", i), "改名")
                                .text_xs()
                                .text_color(rgb(GREEN))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.show_panel(Panel::Books(Some(rename.clone())), w, cx)
                                })),
                        )
                        .when(id != "default", |e| {
                            e.child(
                                button(("archive", i), if archived { "恢复" } else { "归档" })
                                    .text_xs()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.archive(&id, !archived, cx)
                                    })),
                            )
                        }),
                );
            }
        }
        if editing {
            let selected = current.tags.iter();
            let query = fold(input.read(cx).committed().trim().trim_start_matches('#'));
            let suggestions = self
                .tags
                .iter()
                .filter(|t| !current.tags.contains(t) && fold(t).contains(&query));
            content = content
                .child(small().mt_4().mb_2().child("标签 · 点击添加或移除"))
                .child(div().flex().flex_wrap().gap_1().children(
                    selected.chain(suggestions).enumerate().map(|(i, tag)| {
                        let selected = current.tags.contains(tag);
                        let tag = tag.clone();
                        button(
                            ("choice", i),
                            format!("#{tag}{}", if selected { " ×" } else { "" }),
                        )
                        .text_xs()
                        .max_w_full()
                        .truncate()
                        .when(selected, |el| el.bg(rgb(SOFT)).text_color(rgb(GREEN)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let mut class = this.active().classification.clone();
                            if selected {
                                class.tags.retain(|t| t != &tag)
                            } else {
                                class.tags.push(tag.clone())
                            }
                            this.reclassify(class, cx);
                        }))
                    }),
                ));
        }
        let rename = matches!(panel, Panel::Books(Some(_)));
        column()
            .w(px(284.))
            .flex_none()
            .bg(rgb(0xfcfcfa))
            .child(
                row()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(if editing {
                                "整理日志"
                            } else {
                                "管理日志本"
                            }),
                    )
                    .child(
                        icon_button("close-org", icon!("x", 16.))
                            .on_click(cx.listener(|this, _, w, cx| this.escape_view(w, cx))),
                    ),
            )
            .child(small().child(if editing {
                "添加标签，按 Enter 确认"
            } else if rename {
                "修改名称"
            } else {
                "新建日志本"
            }))
            .child(
                div()
                    .bg(rgb(0xffffff))
                    .rounded_md()
                    .p_2()
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(input.clone()),
            )
            .child(
                row()
                    .child(
                        primary(
                            "submit-org",
                            if editing {
                                "添加标签"
                            } else if rename {
                                "保存名称"
                            } else {
                                "新建日志本"
                            },
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.submit_panel(w, cx))),
                    )
                    .when(rename, |e| {
                        e.child(button("cancel-name", "取消").on_click(
                            cx.listener(|this, _, w, cx| {
                                this.show_panel(Panel::Books(None), w, cx)
                            }),
                        ))
                    }),
            )
            .child(content)
            .child(small().child(if !editing {
                "归档只隐藏侧栏入口，原文保留。"
            } else if self.active().is_saved() {
                "已选分类自动保存。"
            } else {
                "写入正文后，分类随日志保存。"
            }))
    }

    pub(super) fn classification_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let c = &self.active().classification;
        row()
            .gap_1()
            .child(
                button("organize", "")
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(rgb(GREEN))
                    .child(icon!("book", 14.))
                    .child(div().truncate().child(self.book_name(&c.notebook)))
                    .child(icon!("chevron-right", 13.))
                    .on_click(
                        cx.listener(|this, _, w, cx| this.show_panel(Panel::Classify, w, cx)),
                    ),
            )
            .child(
                button("edit-tags", "")
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(icon!("tag", 14.))
                    .child(div().truncate().child(if c.tags.is_empty() {
                        "添加标签".to_owned()
                    } else {
                        format!("#{}", c.tags.join("  #"))
                    }))
                    .on_click(
                        cx.listener(|this, _, w, cx| this.show_panel(Panel::Classify, w, cx)),
                    ),
            )
            .child(
                button("properties", "属性")
                    .flex_none()
                    .text_xs()
                    .text_color(rgb(GREEN))
                    .on_click(cx.listener(|this, _, w, cx| this.show_page(Page::Values, w, cx))),
            )
            .when(self.can_apply_template(cx), |el| {
                el.child(
                    button("templates", "模板 F10")
                        .flex_none()
                        .text_xs()
                        .bg(rgb(SOFT))
                        .text_color(rgb(GREEN))
                        .on_click(cx.listener(|this, _, w, cx| this.choose_template(w, cx))),
                )
            })
            .child(
                button(
                    "favorite",
                    if c.favorite {
                        "★ 已收藏"
                    } else {
                        "☆ 收藏"
                    },
                )
                .flex_none()
                .text_xs()
                .text_color(rgb(if c.favorite { 0xac7017 } else { MUTED }))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_star(cx))),
            )
    }

    pub(super) fn classification_label(&self, c: &Classification, daily: bool) -> Div {
        small()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(rgb(GREEN))
            .child(format!(
                "{}{} · {}{}",
                if c.favorite { "★ " } else { "" },
                if daily { "主日记" } else { "随手记" },
                self.book_name(&c.notebook),
                c.tags
                    .first()
                    .map(|s| format!("  #{s}"))
                    .unwrap_or_default()
            ))
    }
}
