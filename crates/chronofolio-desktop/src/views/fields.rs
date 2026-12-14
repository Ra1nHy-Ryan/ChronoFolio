use super::hub::{choice, input_box, section};
use super::*;
use crate::fields::{Definitions, Fields, ValueControl, ValueRow, Values};
use chronofolio_storage::{PropertyKind, PropertyScope};

const SCOPES: [PropertyScope; 2] = [PropertyScope::Day, PropertyScope::Entry];
const KINDS: [PropertyKind; 5] = [
    PropertyKind::Text,
    PropertyKind::Number,
    PropertyKind::Date,
    PropertyKind::Bool,
    PropertyKind::Choice,
];

fn scope_label(scope: PropertyScope) -> &'static str {
    match scope {
        PropertyScope::Day => "每日",
        PropertyScope::Entry => "单篇",
    }
}

fn kind_label(kind: PropertyKind) -> &'static str {
    match kind {
        PropertyKind::Text => "文本",
        PropertyKind::Number => "数字",
        PropertyKind::Date => "日期",
        PropertyKind::Bool => "布尔值",
        PropertyKind::Choice => "单选",
    }
}

impl Journal {
    pub(super) fn fields_view(&self, h: &Hub, cx: &Context<Self>) -> Div {
        let title = if h.page == Page::Fields {
            "自定义属性"
        } else {
            "填写属性"
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .child(div().text_xl().font_weight(FontWeight::BOLD).child(title))
                    .when(h.fields.is_some(), |e| {
                        e.child(
                            primary("save-fields", "保存   F5")
                                .on_click(cx.listener(|this, _, _, cx| this.save_fields(cx))),
                        )
                    }),
            )
            .when_some(h.fields.as_ref(), |e, fields| match fields {
                Fields::Definitions(fields) => e.child(self.property_definitions_view(fields, cx)),
                Fields::Values(values) => e.child(self.property_values_view(values, cx)),
            })
    }

    fn property_definitions_view(&self, fields: &Definitions, cx: &Context<Self>) -> Div {
        let mut list = div()
            .id("field-definitions")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();
        for (index, field) in fields.catalog.items.iter().enumerate() {
            let id = field.id.clone();
            let selected = fields.selected.as_ref() == Some(&id);
            let status = if field.disabled { " · 已停用" } else { "" };
            list = list.child(
                div()
                    .id(("field-definition", index))
                    .rounded_md()
                    .p_2()
                    .cursor_pointer()
                    .when(selected, |e| e.bg(rgb(SOFT)).text_color(rgb(GREEN)))
                    .hover(|e| e.bg(rgb(SOFT)))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(field.name.clone()),
                    )
                    .child(small().child(format!(
                        "{} · {}{status}",
                        scope_label(field.scope),
                        kind_label(field.kind)
                    )))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.select_property_definition(Some(id.clone()), w, cx)
                    })),
            );
        }

        let mut details = div()
            .id("field-definition-form")
            .max_w(px(630.))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .child(section(if fields.selected.is_some() {
                "编辑属性"
            } else {
                "新建属性"
            }))
            .child(small().child("名称"))
            .child(input_box(&fields.name).max_w(px(380.)));

        if let Some(field) = fields.active() {
            details = details.child(small().child(format!(
                "{} · {}",
                scope_label(field.scope),
                kind_label(field.kind)
            )));
            if field.kind == PropertyKind::Choice {
                details = details
                    .child(small().child("选项"))
                    .child(
                        tools()
                            .flex_wrap()
                            .children(field.options.iter().map(|option| {
                                div()
                                    .rounded_md()
                                    .bg(rgb(SOFT))
                                    .px_2()
                                    .py_1()
                                    .child(option.clone())
                            })),
                    );
            }
            details = details
                .child(section("状态"))
                .child(
                    tools()
                        .child(choice("field-enable", "启用", !fields.disabled).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.edit_property_definition(|field| field.disabled = false, cx)
                            }),
                        ))
                        .child(choice("field-disable", "停用", fields.disabled).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.edit_property_definition(|field| field.disabled = true, cx)
                            }),
                        )),
                )
                .child(small().child("停用后隐藏填写入口，已保存的值会保留。"));
        } else {
            let scopes = tools()
                .flex_wrap()
                .children(SCOPES.into_iter().enumerate().map(|(index, scope)| {
                    choice(
                        ("field-scope", index),
                        scope_label(scope),
                        fields.scope == scope,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_property_definition(|field| field.scope = scope, cx)
                    }))
                }));
            let kinds = tools()
                .flex_wrap()
                .children(KINDS.into_iter().enumerate().map(|(index, kind)| {
                    choice(("field-kind", index), kind_label(kind), fields.kind == kind).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.edit_property_definition(|field| field.kind = kind, cx)
                        }),
                    )
                }));
            details = details
                .child(section("适用范围"))
                .child(scopes)
                .child(section("类型"))
                .child(kinds)
                .when(fields.kind == PropertyKind::Choice, |e| {
                    e.child(section("选项"))
                        .child(input_box(&fields.options).max_w(px(380.)))
                });
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap_5()
            .child(
                div()
                    .w(px(220.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        choice("new-property", "＋ 新建属性", fields.selected.is_none()).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.select_property_definition(None, w, cx)
                            }),
                        ),
                    )
                    .child(list),
            )
            .child(details)
    }

    fn property_values_view(&self, values: &Values, cx: &Context<Self>) -> Div {
        let mut day_rows = div().flex().flex_col().gap_3();
        let mut entry_rows = div().flex().flex_col().gap_3();
        let mut has_day = false;
        let mut has_entry = false;
        for (index, row) in values.rows.iter().enumerate() {
            match row.field.scope {
                PropertyScope::Day => {
                    has_day = true;
                    day_rows = day_rows.child(self.property_value_row(index, row, cx));
                }
                PropertyScope::Entry => {
                    has_entry = true;
                    entry_rows = entry_rows.child(self.property_value_row(index, row, cx));
                }
            }
        }
        div().flex_1().min_h_0().flex().flex_col().gap_2().child(
            div()
                .id("property-value-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .max_w(px(740.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(section(format!("{} · 每日属性", values.date)))
                        .child(day_rows)
                        .when(!has_day, |e| e.child(small().child("没有启用的每日属性。")))
                        .child(section(values.entry_title.as_ref().map_or_else(
                            || "单篇属性".to_owned(),
                            |title| format!("{title} · 单篇属性"),
                        )))
                        .child(entry_rows)
                        .when(values.entry_file.is_none(), |e| {
                            e.child(small().child("先保存日志，再填写单篇属性。"))
                        })
                        .when(values.entry_file.is_some() && !has_entry, |e| {
                            e.child(small().child("没有启用的单篇属性。"))
                        })
                        .child(
                            button("open-property-definitions", "管理自定义属性")
                                .mt_2()
                                .self_start()
                                .text_color(rgb(GREEN))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.show_page(Page::Fields, w, cx)
                                })),
                        ),
                ),
        )
    }

    fn property_value_row(
        &self,
        index: usize,
        row: &ValueRow,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let control = match &row.control {
            ValueControl::Input { input, present } => {
                if *present {
                    tools().child(input_box(input).flex_1()).child(
                        button("clear", "清除").flex_none().on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.edit_property_value(
                                    index,
                                    |control| {
                                        if let ValueControl::Input { present, .. } = control {
                                            *present = false;
                                        }
                                    },
                                    cx,
                                );
                            },
                        )),
                    )
                } else {
                    let input = input.clone();
                    tools().child(small().child("未填写")).child(
                        choice("enter", "填写", false).on_click(cx.listener(
                            move |this, _, w, cx| {
                                this.edit_property_value(
                                    index,
                                    |control| {
                                        if let ValueControl::Input { present, .. } = control {
                                            *present = true;
                                        }
                                    },
                                    cx,
                                );
                                input.read(cx).focus().clone().focus(w, cx);
                            },
                        )),
                    )
                }
            }
            ValueControl::Choice(value) => {
                let choices = if row.field.kind == PropertyKind::Bool {
                    vec![("是", "true"), ("否", "false")]
                } else {
                    row.field
                        .options
                        .iter()
                        .map(|option| (option.as_str(), option.as_str()))
                        .collect()
                };
                let mut controls =
                    tools()
                        .flex_wrap()
                        .child(
                            choice("none", "未填写", value.is_none()).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.edit_property_value(
                                        index,
                                        |control| *control = ValueControl::Choice(None),
                                        cx,
                                    );
                                },
                            )),
                        );
                for (choice_index, (label, option)) in choices.into_iter().enumerate() {
                    let selected = value.as_deref() == Some(option);
                    let option = option.to_owned();
                    controls = controls.child(
                        choice(("value-option", choice_index), label.to_owned(), selected)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.edit_property_value(
                                    index,
                                    |control| *control = ValueControl::Choice(Some(option.clone())),
                                    cx,
                                );
                            })),
                    );
                }
                controls
            }
        };
        div()
            .id(("property-value", index))
            .flex()
            .flex_col()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE))
            .p_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(row.field.name.clone()),
            )
            .when_some(row.problem.clone(), |e, problem| {
                e.child(small().text_color(rgb(0x963821)).child(problem))
            })
            .child(control)
    }
}
