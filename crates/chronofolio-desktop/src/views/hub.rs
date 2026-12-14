use super::*;

pub(super) fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    button(id, label)
        .py_2()
        .px_3()
        .border_1()
        .border_color(rgb(if selected { GREEN } else { LINE }))
        .bg(rgb(if selected { SOFT } else { 0xffffff }))
        .text_color(rgb(if selected { GREEN } else { MUTED }))
}

pub(super) fn section(title: impl Into<SharedString>) -> Div {
    div()
        .mt_4()
        .mb_2()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}

pub(super) fn input_box(input: &Entity<TextInput>) -> Div {
    div()
        .min_w_0()
        .bg(rgb(0xffffff))
        .rounded_md()
        .p_2()
        .border_1()
        .border_color(rgb(LINE))
        .child(input.clone())
}

impl Journal {
    pub(super) fn hub_view(&self, h: &Hub, cx: &Context<Self>) -> Div {
        let pages = [
            (Page::Tasks, "任务"),
            (Page::Review, "回顾"),
            (Page::Values, "填写属性"),
            (Page::Fields, "属性管理"),
            (Page::Settings, "记录设置"),
            (Page::Data, "数据管理"),
        ];
        let mut nav = column()
            .w(px(196.))
            .flex_none()
            .bg(rgb(0xf3f6f0))
            .child(
                button("back-hub", "")
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(GREEN))
                    .child(icon!("chevron-left", 16.))
                    .child("返回日志    Esc")
                    .on_click(cx.listener(|this, _, w, cx| this.exit_hub(false, w, cx))),
            )
            .child(
                tools().mt_2().mb_4().child(icon!("leaf", 24.)).child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(GREEN))
                        .child("日有页"),
                ),
            );
        for (i, (page, title)) in pages.into_iter().enumerate() {
            nav = nav.child(
                button(("page", i), title)
                    .py_2()
                    .when(page == h.page, |e| {
                        e.bg(rgb(SOFT))
                            .text_color(rgb(GREEN))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .on_click(cx.listener(move |this, _, w, cx| this.show_page(page, w, cx))),
            );
        }
        let content = match h.page {
            Page::Settings => self.settings_view(h, cx),
            Page::Fields | Page::Values => self.fields_view(h, cx),
            Page::Review => self.review_view(h, cx),
            Page::Tasks => self.tasks_view(h, cx),
            Page::Data => self.workspace_view(cx),
        };
        div()
            .size_full()
            .flex()
            .track_focus(&self.reading_focus)
            .on_action(cx.listener(|this, _: &EscapeView, w, cx| this.exit_hub(false, w, cx)))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save_hub(cx)))
            .on_action(cx.listener(|this, _: &ManageBooks, _, cx| this.save_hub(cx)))
            .child(nav)
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .px_6()
                    .child(content)
                    .when(
                        h.page != Page::Data && self.workspace.running.is_some(),
                        |el| el.child(self.workspace_alert(cx)),
                    )
                    .when_some(h.warning.clone(), |el, msg| {
                        el.child(small().text_color(rgb(0xa03e21)).child(msg))
                    })
                    .when_some(
                        h.feedback.clone().filter(|_| !self.hub_dirty(cx)),
                        |el, msg| el.child(small().text_color(rgb(GREEN)).child(msg)),
                    )
                    .when(self.hub_dirty(cx), |el| {
                        el.child(
                            row().child(small().child("有未保存的修改")).child(
                                button("discard-hub", "放弃修改并返回")
                                    .text_color(rgb(0x963821))
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.exit_hub(true, w, cx)),
                                    ),
                            ),
                        )
                    }),
            )
    }

    fn settings_view(&self, h: &Hub, cx: &Context<Self>) -> Div {
        let prefs = &h.draft;
        let mut choices = tools().flex_wrap();
        for (i, (delay, label)) in [
            (800, "0.8 秒"),
            (2000, "2 秒"),
            (5000, "5 秒"),
            (0, "关闭定时保存"),
        ]
        .into_iter()
        .enumerate()
        {
            choices = choices.child(
                choice(("delay", i), label, prefs.autosave_ms == delay).on_click(cx.listener(
                    move |this, _, _, cx| this.edit_prefs(cx, |p| p.autosave_ms = delay),
                )),
            );
        }
        let mut targets = tools();
        for (i, (target, label)) in [
            (QuickTarget::Independent, "新建独立日志"),
            (QuickTarget::AppendDaily, "追加到主日记"),
        ]
        .into_iter()
        .enumerate()
        {
            targets = targets.child(
                choice(("target", i), label, prefs.quick_target == target).on_click(cx.listener(
                    move |this, _, _, cx| this.edit_prefs(cx, |p| p.quick_target = target),
                )),
            );
        }
        div().flex_1().min_h_0().flex().flex_col().gap_3()
            .child(row().child(div().text_xl().font_weight(FontWeight::BOLD).child("记录设置"))
                .child(primary("save-settings", "保存设置   F5").on_click(cx.listener(|this,_,_,cx| this.save_hub(cx)))))
            .child(div().id("settings-fields").flex_1().overflow_y_scroll().child(
                div().max_w(px(760.)).flex().flex_col().gap_2()
                .child(section("全局快速记录"))
                .child(tools()
                    .child(choice("enable", if prefs.hotkey_enabled { "已开启" } else { "未开启" }, prefs.hotkey_enabled)
                        .on_click(cx.listener(|this, _, _, cx| this.edit_prefs(cx, |p| p.hotkey_enabled = !p.hotkey_enabled))))
                    .child(input_box(&h.key).w(px(240.))))
                .child(small().child("使用 Ctrl、Alt、Shift 中至少两个键，加一个字母或数字。仅在应用运行时注册。"))
                .child(small().child(if self.shortcut.is_some() { format!("当前生效  ·  {}    /    应用内 F12", self.settings.hotkey) } else { "应用内始终可以按 F12。".into() }))
                .when_some(self.shortcut_warning.clone(), |e,msg| e.child(small().text_color(rgb(0x963821)).child(msg)))
                .child(section("快速窗口保存方式"))
                .child(targets)
                .child(small().child("归档日期取首次唤起日。追加模式保留原有分类，在正文末尾另起一段。"))
                .child(section("主窗口停顿后保存"))
                .child(choices)
                .child(small().child("关闭定时保存后，仍可按 Ctrl+S 保存，切换记录和退出时也会提交。"))
                .child(section("恢复与备份"))
                .child(tools().flex_wrap()
                    .child(choice("recover-quick", if prefs.quick_recovery {"快速草稿恢复  ·  开"} else {"快速草稿恢复  ·  关"},prefs.quick_recovery)
                        .on_click(cx.listener(|this,_,_,cx| this.edit_prefs(cx,|p|p.quick_recovery = !p.quick_recovery))))
                    .child(choice("daily-backup", if prefs.daily_backup {"每日启动备份  ·  开"} else {"每日启动备份  ·  关"},prefs.daily_backup)
                        .on_click(cx.listener(|this,_,_,cx| this.edit_prefs(cx,|p|p.daily_backup = !p.daily_backup)))))
                .child(small().child("主窗口会在本机临时保留未保存的正文，保存后清除。可选为快速窗口保留同样的恢复快照。"))
                .child(small().child("启用每日备份后，当天首次启动时会生成 ZIP。备份保留在 data/backups，请另存到其他设备。"))
                .child(small().mt_5().child("设置跟随程序保存在 data/.chronofolio/settings.toml。"))
            ))
    }
}
