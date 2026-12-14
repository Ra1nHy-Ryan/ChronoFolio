use super::*;
use chronofolio_storage::Checkpoint;

/// Exactly one rolling checkpoint per open editor; never a per-keystroke history.
#[derive(Default)]
pub(super) struct Draft {
    pub pending: Option<Task<()>>,
    written: Option<Checkpoint>,
    pub warning: Option<String>,
}

impl Draft {
    pub fn store(&mut self, data: &DataDir, entry: &Entry, body: &str) {
        self.pending = None;
        match data.checkpoint(self.written.as_ref(), entry, body) {
            Ok(receipt) => {
                self.written = Some(receipt);
                self.warning = None;
            }
            Err(e) => self.warning = Some(format!("恢复快照未写入 · {e}")),
        }
    }

    pub fn clear(&mut self, data: &DataDir) {
        self.pending = None;
        if let Some(receipt) = self.written.take() {
            self.warning = data
                .clear_checkpoint(receipt)
                .err()
                .map(|e| format!("快照清理失败 · {e}"));
        }
    }
}

impl Journal {
    pub(super) fn schedule_checkpoint(&mut self, cx: &mut Context<Self>) {
        // Throttle instead of debouncing: continuous typing also gets a snapshot.
        if self.draft.pending.is_none() {
            self.draft.pending = Some(cx.spawn(async move |owner, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
                let _ = owner.update(cx, |this, cx| this.checkpoint(cx));
            }));
        }
    }

    pub(super) fn checkpoint(&mut self, cx: &mut Context<Self>) {
        let entry = match self.slot {
            Some(i) => &self.day.entries[i],
            None => self.legacy.as_ref().unwrap(),
        };
        let text = self.editor.read(cx).committed();
        if entry.body != text {
            self.draft.store(&self.data, entry, text);
        } else {
            self.draft.clear(&self.data);
        }
        cx.notify();
    }

    pub(super) fn check_external(&mut self, cx: &mut Context<Self>) {
        self.external = self
            .data
            .check_entry(self.active())
            .err()
            .map(|err| match err.kind() {
                io::ErrorKind::AlreadyExists => "原文件在外部已更改或移除。".into(),
                _ => format!("无法核对原文件 · {err}"),
            });
        cx.notify();
    }

    pub(super) fn reload_entry(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).edits().1 || self.importing || self.pending_links.is_some() {
            return;
        }
        if self.editor.read(cx).committed() != self.active().body && !self.discard_confirm {
            self.discard_confirm = true;
            cx.notify();
            return;
        }
        let date = self.day.date;
        let name = self.active().name().to_owned();
        let source = if self.slot.is_some() {
            open_day(&self.data, date).map(|day| {
                self.day = day;
                Some(
                    self.day
                        .entries
                        .iter()
                        .position(|e| e.name() == name)
                        .unwrap_or(0),
                )
            })
        } else {
            self.data.legacy().map(|entry| {
                self.legacy = entry;
                self.legacy.is_none().then_some(0)
            })
        };
        match source {
            Ok(slot) => {
                self.draft.clear(&self.data);
                self.error = None;
                self.notice = None;
                self.switch(slot, w, cx);
                self.refresh_marks();
                self.rescan(cx);
            }
            Err(e) => self.error = Some(format!("重载失败，编辑内容仍在 · {e}")),
        }
        cx.notify();
    }

    pub(super) fn save_copy(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let input = self.editor.read(cx);
        if input.edits().1 || self.importing || self.pending_links.is_some() {
            return;
        }
        let date = self.active().date();
        let mut copy = Entry::new(date, false);
        copy.classification = self.active().classification.clone();
        if let Err(e) = self.data.save_entry(&mut copy, input.committed()) {
            self.error = Some(format!("副本未保存 · {e}"));
        } else {
            self.draft.clear(&self.data);
            self.error = None;
            self.timer = None;
            self.notice = Some("已另存为独立日志，原文件未改动。".into());
            if self.slot.is_none()
                && let Ok(entry) = self.data.legacy()
            {
                self.legacy = entry;
            }
            match self.read_day_with_drafts(date) {
                Ok(day) => {
                    self.day = day;
                    let slot = self
                        .day
                        .entries
                        .iter()
                        .position(|e| e.name() == copy.name())
                        .unwrap_or_else(|| {
                            self.day.entries.push(copy);
                            self.day.entries.len() - 1
                        });
                    self.month = date.with_day(1).unwrap();
                    self.switch(Some(slot), w, cx);
                }
                Err(e) => {
                    // A problem reading day.toml must not trigger a second write of the original.
                    self.notice = Some(format!("副本已写入 {}，重载该日失败 · {e}", copy.name()));
                    if self.day.date == date {
                        self.day.entries.push(copy);
                        self.switch(Some(self.day.entries.len() - 1), w, cx);
                    } else {
                        self.switch(Some(0), w, cx);
                    }
                }
            }
            self.refresh_marks();
            self.rescan(cx);
        }
        cx.notify();
    }
}
