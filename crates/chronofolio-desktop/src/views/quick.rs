use super::*;
use crate::quick::Quick;

impl Render for Quick {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.editor.read(cx);
        let append = self.target == QuickTarget::AppendDaily;
        let count = input
            .committed()
            .chars()
            .filter(|c| !c.is_whitespace())
            .count();
        column()
            .size_full()
            .key_context("QuickCapture")
            .bg(rgb(0xf3f6f0))
            .text_color(rgb(0x263c32))
            .font_family("Microsoft YaHei UI")
            .text_sm()
            .on_action(cx.listener(|this, _: &Save, w, cx| this.submit(w, cx)))
            .on_action(cx.listener(|this, _: &SubmitQuick, w, cx| this.submit(w, cx)))
            .on_action(cx.listener(|this, _: &EscapeView, w, cx| this.cancel(w, cx)))
            .map(|el| {
                #[cfg(feature = "visual-test")]
                let input = self.editor.clone();
                #[cfg(feature = "visual-test")]
                let view = self.editor_scroll.clone();
                #[cfg(feature = "visual-test")]
                let el = el.on_key_down(move |event, w, cx| {
                    if event.keystroke.key == "f13" {
                        check_input::next_test_scale(w);
                    }
                    if event.keystroke.key == "f23" {
                        check_input::ime_position(input.read(cx), &view, w);
                    }
                    if event.keystroke.key == "f14" {
                        // Exercise the focused editor's actual key bindings without
                        // sending a system-wide modifier to another application.
                        w.defer(cx, |w, cx| {
                            w.dispatch_keystroke(Keystroke::parse("ctrl-enter").unwrap(), cx);
                        });
                    }
                    if event.keystroke.key == "f9" {
                        let path = std::env::current_exe()
                            .unwrap()
                            .parent()
                            .unwrap()
                            .join("data/quick-test.png");
                        w.render_to_image().unwrap().save(path).unwrap();
                    }
                });
                el
            })
            .child(
                row()
                    .gap_2()
                    .child(
                        tools()
                            .flex_none()
                            .child(icon!("calendar-days", 17.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                                "{}   {}",
                                self.entry.date(),
                                self.entry.time
                            ))),
                    )
                    .child(
                        tools()
                            .min_w_0()
                            .text_color(rgb(GREEN))
                            .child(icon!("book", 16.))
                            .child(div().truncate().child(if append {
                                "追加到主日记".into()
                            } else {
                                self.book.clone()
                            })),
                    ),
            )
            .child(
                self.editor_scroll
                    .pane("quick-body", &self.editor)
                    .flex_1()
                    .min_h_0()
                    .bg(rgb(0xffffff))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(LINE))
                    .p_3()
                    .child(self.editor.clone()),
            )
            .when(self.confirm, |e| {
                e.child(
                    small()
                        .text_color(rgb(0x963821))
                        .child("内容尚未保存。再按 Esc 放弃，或继续编辑。"),
                )
            })
            .when_some(self.draft.warning.clone(), |e, msg| {
                e.child(small().text_color(rgb(0x963821)).child(msg))
            })
            .when(!self.confirm, |e| {
                e.when_some(self.message.clone(), |e, msg| {
                    e.child(small().text_color(rgb(0x963821)).child(msg))
                })
            })
            .child(
                row()
                    .map(|row| {
                        if append {
                            row.child(
                                button("as-note", "改存独立日志")
                                    .text_xs()
                                    .text_color(rgb(GREEN))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.target = QuickTarget::Independent;
                                        this.message = None;
                                        cx.notify();
                                    })),
                            )
                        } else {
                            row.child(small().child(format!("{count} 字 · 独立日志")))
                        }
                    })
                    .child(
                        tools()
                            .child(
                                button(
                                    "cancel-quick",
                                    if self.confirm {
                                        "放弃草稿"
                                    } else {
                                        "取消"
                                    },
                                )
                                .text_color(rgb(if self.confirm { 0x963821 } else { MUTED }))
                                .on_click(cx.listener(|this, _, w, cx| this.cancel(w, cx))),
                            )
                            .child(
                                primary("submit-quick", "保存   Ctrl+Enter")
                                    .on_click(cx.listener(|this, _, w, cx| this.submit(w, cx))),
                            ),
                    ),
            )
    }
}
