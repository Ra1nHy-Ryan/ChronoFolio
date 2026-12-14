use super::*;

pub(super) struct Quick {
    owner: WeakEntity<Journal>,
    data: Arc<DataDir>,
    pub entry: Entry,
    pub book: String,
    pub target: QuickTarget,
    pub editor: Entity<TextInput>,
    pub editor_scroll: EditorScroll,
    pub draft: drafts::Draft,
    recover: bool,
    initial: String,
    pub confirm: bool,
    pub message: Option<String>,
}

fn quick_window(cx: &App) -> Option<WindowHandle<Quick>> {
    cx.windows().iter().find_map(|h| h.downcast::<Quick>())
}

// Keep the active editor bound to the same row, including unsaved drafts.
fn insert_entry(entries: &mut Vec<Entry>, slot: &mut Option<usize>, saved: Entry) {
    let at = entries
        .iter()
        .position(|e| e.is_saved() && saved.display_order(e).is_lt())
        .unwrap_or(entries.len());
    entries.insert(at, saved);
    if let Some(i) = slot
        && *i >= at
    {
        *i += 1;
    }
}

impl Journal {
    pub(super) fn open_quick(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = quick_window(cx) {
            let _ = handle.update(cx, |quick, w, cx| quick.activate(w, cx));
            return;
        }
        let entry = Entry::quick(Local::now().naive_local());
        let book = self.book_name("default");
        let target = self.settings.quick_target;
        let recover = self.settings.quick_recovery;
        let template = if target == QuickTarget::Independent {
            self.book_template("default")
        } else {
            Ok(None)
        };
        let (initial, message) = match template {
            Ok(Some(template)) => (
                chronofolio_core::expand_template(&template.body, entry.date(), &entry.time, &book),
                None,
            ),
            Ok(None) => (String::new(), None),
            Err(e) => (String::new(), Some(e)),
        };
        let owner = cx.weak_entity();
        let data = Arc::clone(&self.data);
        let display_id = self
            .main_display
            .filter(|id| cx.find_display(*id).is_some());
        let bounds = Bounds::centered(display_id, size(px(520.), px(380.)), cx);
        let options = WindowOptions {
            display_id,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(400.), px(290.))),
            titlebar: Some(TitlebarOptions {
                title: Some("快速记录 · ChronoFolio".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let result = cx.open_window(options, move |w, cx| {
            cx.new(|cx: &mut Context<Quick>| {
                let editor = cx.new(|cx| {
                    let mut input = TextInput::new(w, cx)
                        .highlighter(syntax::markdown_highlighter(cx.weak_entity()))
                        .multi_line(5, usize::MAX)
                        .placeholder("写下此刻的想法…");
                    input.set_text(&initial, cx);
                    input
                });
                // Ely handles Ctrl+Enter itself; plain Enter remains a newline.
                cx.subscribe_in(&editor, w, |this, _, event, w, cx| match event {
                    InputEvent::Submit => this.submit(w, cx),
                    InputEvent::Changed => {
                        this.confirm = false;
                        this.message = None;
                        if this.recover && this.draft.pending.is_none() {
                            this.draft.pending = Some(cx.spawn(async move |owner, cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(220))
                                    .await;
                                let _ = owner.update(cx, |quick, cx| {
                                    let text = quick.editor.read(cx).committed();
                                    if text.is_empty() || text == quick.initial {
                                        quick.draft.clear(&quick.data);
                                    } else {
                                        quick.draft.store(&quick.data, &quick.entry, text);
                                    }
                                    cx.notify();
                                });
                            }));
                        }
                        cx.notify();
                    }
                    _ => {}
                })
                .detach();
                let view = cx.weak_entity();
                w.on_window_should_close(cx, move |_, cx| {
                    view.update(cx, |quick, cx| quick.can_close(cx))
                        .unwrap_or(false)
                });
                let quick = Quick {
                    owner,
                    data,
                    entry,
                    book,
                    target,
                    initial,
                    draft: Default::default(),
                    recover,
                    editor,
                    editor_scroll: Default::default(),
                    message,
                    confirm: false,
                };
                quick.activate(w, cx);
                quick
            })
        });
        if let Err(e) = result {
            self.notice = Some(format!("无法打开快速记录 · {e}"));
            cx.notify();
        }
    }

    pub(super) fn close_quick(&self, cx: &mut Context<Self>) -> bool {
        let Some(handle) = quick_window(cx) else {
            return true;
        };
        handle
            .update(cx, |quick, w, cx| {
                if quick.can_close(cx) {
                    w.remove_window();
                    true
                } else {
                    quick.activate(w, cx);
                    false
                }
            })
            .unwrap_or(false)
    }

    // Merge with the committed main buffer first. A failed write changes neither buffer.
    fn append_daily(
        &mut self,
        date: NaiveDate,
        text: &str,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let current = self.day.date == date;
        let editing = current && self.slot == Some(0);
        let mut daily = if current {
            self.day.entries[0].clone()
        } else {
            open_day(&self.data, date)?.entries.remove(0)
        };
        let old = if editing {
            let input = self.editor.read(cx);
            if input.edits().1 {
                return Err(io::Error::other("请先在主窗口完成输入法组字"));
            }
            input.committed()
        } else {
            &daily.body
        };
        let merged = appended(old, text);
        let end = old.len();
        let suffix = &merged[old.len()..];
        self.data.save_entry(&mut daily, &merged)?;
        if current {
            self.day.entries[0] = daily;
            if editing {
                self.editor.update(cx, |editor, cx| {
                    let selection = editor.selection();
                    editor.select(end..end, cx);
                    editor.insert(suffix, cx);
                    // Ely normalizes pasted CRLF. Keep the in-memory baseline byte-identical.
                    if editor.committed() != merged {
                        editor.set_text(merged.clone(), cx);
                    }
                    editor.select(selection, cx);
                });
                self.error = None;
                self.draft.clear(&self.data);
                self.external = None;
            }
        }
        self.mark_saved(date, cx);
        Ok(())
    }

    fn quick_saved(&mut self, saved: Entry, cx: &mut Context<Self>) {
        let date = saved.date();
        if date == self.day.date {
            insert_entry(&mut self.day.entries, &mut self.slot, saved);
        }
        self.mark_saved(date, cx);
    }

    fn mark_saved(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        if !self.marked.contains(&date) {
            self.marked.push(date);
        }
        self.changed_date(date, cx);
        cx.notify();
    }
}

fn appended(body: &str, text: &str) -> String {
    let newline = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let mut result = body.to_owned();
    if !body.is_empty() && !body.ends_with(&newline.repeat(2)) {
        if !body.ends_with('\n') {
            result.push_str(newline);
        }
        result.push_str(newline);
    }
    result.push_str(text);
    result
}

impl Quick {
    fn activate(&self, w: &mut Window, cx: &mut Context<Self>) {
        w.activate_window();
        self.editor.read(cx).focus().clone().focus(w, cx);
    }

    fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        let input = self.editor.read(cx);
        if !input.edits().1 && (input.is_empty() || input.text() == self.initial) {
            self.draft.clear(&self.data);
            return true;
        }
        self.confirm = true;
        cx.notify();
        false
    }

    pub(super) fn cancel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.confirm || self.can_close(cx) {
            self.draft.clear(&self.data);
            w.remove_window();
        }
    }

    pub(super) fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.entry.is_saved() {
            return;
        }
        self.confirm = false;
        let input = self.editor.read(cx);
        let text = input.committed().to_owned();
        if input.edits().1 {
            self.message = Some("请先完成输入法组字。".into());
        } else if text.trim().is_empty() {
            self.message = Some("请输入正文后再保存。".into());
        } else {
            let result = match self.target {
                QuickTarget::Independent => self.data.save_entry(&mut self.entry, &text),
                QuickTarget::AppendDaily => self
                    .owner
                    .update(cx, |journal, cx| {
                        journal.append_daily(self.entry.date(), &text, cx)
                    })
                    .unwrap_or_else(|_| Err(io::Error::other("主窗口不可用"))),
            };
            match result {
                Ok(()) => {
                    self.draft.clear(&self.data);
                    if self.target == QuickTarget::Independent {
                        let _ = self.owner.update(cx, |journal, cx| {
                            journal.quick_saved(self.entry.clone(), cx)
                        });
                    }
                    w.remove_window();
                    return;
                }
                Err(e) => {
                    // Once submitted, even unchanged template text is an unsaved draft.
                    self.initial.clear();
                    if self.recover {
                        self.draft.store(&self.data, &self.entry, &text);
                    }
                    self.message = Some(format!("未保存，请检查文件后重试 · {e}"));
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, insert_entry};

    #[test]
    fn append_preserves_existing_markdown_and_paragraphs() {
        for (before, expected) in [
            ("", "新段"),
            ("旧段", "旧段\n\n新段"),
            ("旧段\r\n", "旧段\r\n\r\n新段"),
            ("旧段\n\n\n", "旧段\n\n\n新段"),
        ] {
            assert_eq!(super::appended(before, "新段"), expected);
        }
    }

    fn entry(time: &str) -> Entry {
        Entry::quick(format!("2026-12-14T{time}").parse().unwrap())
    }

    #[test]
    fn insertion_preserves_blank_daily_staged_draft_and_legacy_slot() {
        let draft = entry("11:00:00");
        let date = draft.date();
        let mut rows = vec![Entry::new(date, true), draft.clone()];
        let mut slot = Some(1);
        insert_entry(&mut rows, &mut slot, entry("12:00:00"));
        assert_eq!(rows[slot.unwrap()].name(), draft.name());
        assert!(rows[0].daily);
        let mut legacy = None;
        insert_entry(&mut rows, &mut legacy, entry("13:00:00"));
        assert_eq!(legacy, None);
    }
}
