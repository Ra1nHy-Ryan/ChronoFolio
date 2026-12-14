use super::*;

impl Journal {
    pub(super) fn leave_list(&mut self) {
        self.browsing = false;
        self.filters = Filters::default();
        self.panel = None;
        self.querying = None;
        self.open_search = None;
        self.snippets.clear();
    }

    pub(super) fn rescan(&mut self, cx: &mut Context<Self>) {
        self.full_scan = true;
        self.start_scan(cx);
    }

    pub(super) fn changed_date(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        self.changed_days.insert(date);
        self.start_scan(cx);
    }

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        // Keep one worker for this workspace. Changes made during I/O run in the next batch.
        self.scan = Some(cx.spawn(async move |owner, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let Ok((full, changed, data)) = owner.update(cx, |this, _| {
                    let days = std::mem::take(&mut this.changed_days)
                        .into_iter()
                        .collect::<Vec<_>>();
                    (std::mem::take(&mut this.full_scan), days, this.data.clone())
                }) else {
                    return;
                };
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        if full {
                            data.refresh_index()
                        } else {
                            data.refresh_index_dates(&changed)
                        }
                    })
                    .await;
                let more = owner.update(cx, |this, cx| {
                    match result {
                        Ok(index) => this.apply_index(index, cx),
                        Err(e) => this.notice = Some(format!("读取日志列表失败 · {e}")),
                    }
                    this.loading = this.full_scan || !this.changed_days.is_empty();
                    cx.notify();
                    this.loading
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn apply_index(&mut self, index: IndexSnapshot, cx: &mut Context<Self>) {
        self.tags = index
            .summaries
            .iter()
            .flat_map(|s| s.classification.tags.iter().cloned())
            .collect();
        self.index = index;
        self.search_text(cx);
        cx.notify();
    }

    pub(super) fn search_text(&mut self, cx: &mut Context<Self>) {
        self.querying = None;
        self.snippets.clear();
        let query = self.search.read(cx).committed().trim().to_owned();
        if !self.browsing || query.is_empty() {
            return;
        }
        let data = self.data.clone();
        self.querying = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(140))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move { data.search_index(&query) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.querying = None;
                match result {
                    Ok(result) => {
                        this.snippets = result
                            .matches
                            .into_iter()
                            .map(|item| ((item.summary.date, item.summary.name), item.snippet))
                            .collect();
                        if let Some(msg) = result.warnings.first() {
                            this.notice = Some(msg.clone());
                        }
                    }
                    Err(e) => this.notice = Some(format!("全文检索失败 · {e}")),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn browse(&mut self, find: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.flush(cx) {
            return;
        }
        self.focus_mode = false;
        self.split = false;
        self.panel = None;
        if !find {
            self.filters = Filters::default();
        }
        self.browsing = true;
        self.limit = 60;
        if !find {
            self.search.update(cx, |field, cx| field.set_text("", cx));
        }
        self.search.read(cx).focus().clone().focus(w, cx);
        self.rescan(cx);
        cx.notify();
    }

    pub(super) fn matching_entries(&self, query: &str) -> Vec<&chronofolio_storage::Summary> {
        self.index
            .summaries
            .iter()
            .filter(|entry| self.filters.matches(&entry.classification))
            .filter(|entry| {
                query.is_empty()
                    || self
                        .snippets
                        .contains_key(&(entry.date, entry.name.clone()))
                    || entry
                        .classification
                        .tags
                        .iter()
                        .any(|tag| fold(tag).contains(query.trim_start_matches('#')))
                    || fold(&self.book_name(&entry.classification.notebook)).contains(query)
                    || fold(&entry.title).contains(query)
                    || fold(&entry.excerpt).contains(query)
                    || entry.date.to_string().contains(query)
            })
            .collect()
    }

    pub(super) fn open_first_match(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_search = None;
        // If the results are ready, change focus in Enter's event, before the
        // next key can reach the search field. Only wait for an in-flight query.
        if !self.loading && self.querying.is_none() {
            self.open_ready_match(w, cx);
            return;
        }
        self.open_search = Some(cx.spawn_in(w, async move |owner, cx| {
            loop {
                let wait = owner.update_in(cx, |this, w, cx| {
                    if !this.browsing || !this.search.read(cx).focus().is_focused(w) {
                        return false;
                    }
                    if this.loading || this.querying.is_some() {
                        return true;
                    }
                    if this.open_ready_match(w, cx) {
                        // Windows can deliver IME text without another key event.
                        // Bind the new native input handler as soon as Journal's
                        // update finishes, even if frame delivery is suspended.
                        w.defer(cx, |window, cx| window.draw(cx).clear(cx));
                    }
                    false
                });
                if !matches!(wait, Ok(true)) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
            }
        }));
    }

    fn open_ready_match(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.browsing || !self.search.read(cx).focus().is_focused(w) {
            return false;
        }
        let query = fold(self.search.read(cx).committed().trim());
        if let Some(item) = self.matching_entries(&query).first() {
            let (date, name) = (item.date, item.name.clone());
            return self.open_result(date, &name, w, cx);
        }
        false
    }

    pub(super) fn open_result(
        &mut self,
        date: NaiveDate,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.flush(cx) {
            return false;
        }
        match self.read_day_with_drafts(date) {
            Ok(day) => {
                if let Some(slot) = day
                    .entries
                    .iter()
                    .position(|e| e.name() == name && e.is_saved())
                {
                    // Keep the task/review page intact if the source has disappeared.
                    if self.hub.take().is_some() {
                        self.leave_list();
                    }
                    self.day = day;
                    self.month = date.with_day(1).unwrap();
                    self.refresh_marks();
                    self.switch(Some(slot), w, cx);
                    let found = self
                        .browsing
                        .then(|| {
                            chronofolio_core::search::first_match(
                                self.editor.read(cx).committed(),
                                self.search.read(cx).committed().trim(),
                            )
                        })
                        .flatten();
                    if let Some(range) = found {
                        self.editor
                            .update(cx, |editor, cx| editor.select(range, cx));
                        self.restore_focus(w, cx);
                    } else {
                        self.toggle_preview(w, cx);
                    }
                    self.notice = None;
                    cx.notify();
                    return true;
                } else {
                    self.notice = Some("记录已移动或无法读取，已刷新列表".into());
                    self.rescan(cx);
                }
            }
            Err(e) => self.notice = Some(format!("无法打开 {date} · {e}")),
        }
        if let Some(h) = &mut self.hub {
            h.warning = self.notice.take();
        }
        cx.notify();
        false
    }

    pub(super) fn toggle_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.preview && !self.flush(cx) {
            return;
        }
        self.preview = !self.preview;
        self.split = false;
        if matches!(self.panel, Some((Panel::Templates(_), _))) {
            self.panel = None;
        }
        self.restore_focus(w, cx);
    }

    pub(super) fn restore_focus(&self, w: &mut Window, cx: &mut Context<Self>) {
        if self.preview {
            self.reading_focus.focus(w, cx);
        } else {
            self.editor.read(cx).focus().clone().focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        self.split = false;
        self.focus_mode = !self.focus_mode;
        self.restore_focus(w, cx);
    }

    pub(super) fn toggle_split(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        self.focus_mode = false;
        self.preview = false;
        self.split = !self.split;
        self.restore_focus(w, cx);
    }

    pub(super) fn escape_view(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.panel.take().is_some() {
            self.restore_focus(w, cx);
        } else if self.split {
            self.toggle_split(w, cx);
        } else if self.focus_mode {
            self.toggle_focus(w, cx);
        } else if self.browsing {
            self.leave_list();
            self.restore_focus(w, cx);
        } else if self.preview {
            self.toggle_preview(w, cx);
        }
    }
}
