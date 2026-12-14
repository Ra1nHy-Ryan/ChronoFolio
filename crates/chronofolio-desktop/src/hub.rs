use super::*;

pub(super) struct Shortcut {
    // Cancel pending UI delivery before releasing the registration.
    _listener: Task<()>,
    _registration: hotkey::Hotkey,
}

impl Shortcut {
    #[cfg(feature = "visual-test")]
    pub(super) fn signal_for_check(&self) {
        self._registration.signal_for_check();
    }

    fn new(key: &str, cx: &mut Context<Journal>) -> Result<Self, String> {
        let (registration, events) = hotkey::Hotkey::register(key).map_err(|err| {
            if hotkey::is_occupied(&err) {
                format!("{key} 已被占用。可按 F12 快速记录，或在设置中修改并重试。")
            } else {
                format!("全局快捷键注册失败 · {err}，仍可使用 F12。")
            }
        })?;
        let listener = cx.spawn(async move |journal, cx| {
            while events.recv().await.is_ok() {
                if journal.update(cx, |this, cx| this.open_quick(cx)).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            _listener: listener,
            _registration: registration,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Settings,
    Fields,
    Values,
    Review,
    Tasks,
    Data,
}

pub(super) struct Hub {
    pub page: Page,
    pub fields: Option<crate::fields::Fields>,
    pub review: crate::review::Review,
    pub board: crate::tasks::Board,
    pub draft: Settings,
    pub key: Entity<TextInput>,
    pub feedback: Option<String>,
    pub warning: Option<String>,
}

impl Journal {
    pub(super) fn start_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.settings.hotkey_enabled {
            match Shortcut::new(&self.settings.hotkey, cx) {
                Ok(binding) => self.shortcut = Some(binding),
                Err(reason) => self.shortcut_warning = Some(reason),
            }
        }
    }

    pub(super) fn hub_dirty(&self, cx: &App) -> bool {
        self.hub.as_ref().is_some_and(|h| {
            h.draft != self.settings
                || h.key.read(cx).text() != self.settings.hotkey
                || h.fields.as_ref().is_some_and(|f| f.dirty(cx))
        })
    }

    pub(super) fn hub_resolved(&mut self, cx: &mut Context<Self>) -> bool {
        if self.hub_dirty(cx) {
            if let Some(h) = &mut self.hub {
                h.warning = Some("修改尚未保存。请先保存，或放弃修改并返回。".into());
            }
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn show_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        if !self.hub_resolved(cx) || !self.flush(cx) {
            return;
        }
        self.panel = None;
        let key = cx.new(|cx| {
            let mut key = TextInput::new(w, cx).placeholder("Ctrl+Alt+J");
            key.set_text(&self.settings.hotkey, cx);
            key
        });
        cx.subscribe(&key, |_, _, _, cx| cx.notify()).detach();
        let board = crate::tasks::Board::new(w, cx);
        self.hub = Some(Hub {
            page,
            key,
            fields: None,
            draft: self.settings.clone(),
            feedback: None,
            warning: None,
            review: crate::review::Review::new(self.day.date),
            board,
        });
        self.reading_focus.focus(w, cx);
        if matches!(page, Page::Fields | Page::Values) {
            self.init_fields(w, cx);
        }
        if matches!(page, Page::Review | Page::Tasks) {
            self.rescan(cx);
        }
        if page == Page::Data {
            self.workspace_area(self.workspace.area, cx);
        }
        cx.notify();
    }

    pub(super) fn exit_hub(&mut self, discard: bool, w: &mut Window, cx: &mut Context<Self>) {
        if discard || self.hub_resolved(cx) {
            self.hub = None;
            self.restore_focus(w, cx);
        }
    }

    pub(super) fn open_hub_entry(
        &mut self,
        date: NaiveDate,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.hub_resolved(cx) && self.open_result(date, name, w, cx)
    }

    pub(super) fn open_hub_date(
        &mut self,
        date: NaiveDate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.hub_resolved(cx) {
            return;
        }
        self.exit_hub(false, w, cx);
        self.go(date, w, cx);
    }

    pub(super) fn edit_prefs(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Settings)) {
        if let Some(h) = &mut self.hub {
            edit(&mut h.draft);
            h.feedback = None;
            h.warning = None;
            cx.notify();
        }
    }

    pub(super) fn save_hub(&mut self, cx: &mut Context<Self>) {
        match self.hub.as_ref().map(|h| h.page) {
            Some(Page::Settings) => {}
            Some(Page::Fields | Page::Values) => return self.save_fields(cx),
            Some(Page::Tasks | Page::Review) => return self.rescan(cx),
            Some(Page::Data) => return self.workspace_area(self.workspace.area, cx),
            _ => return,
        }
        let result = self.save_preferences(cx);
        if let Some(h) = &mut self.hub {
            h.warning = result.err();
            h.feedback = h
                .warning
                .is_none()
                .then(|| "设置已保存，下一次打开快速记录时使用新策略。".into());
        }
        cx.notify();
    }

    fn save_preferences(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(h) = &self.hub else { return Ok(()) };
        let mut next = h.draft.clone();
        if h.key.read(cx).edits().1 {
            return Err("请先完成输入法组字。".into());
        }
        let key = h.key.read(cx).committed().trim();
        next.hotkey = if next.hotkey_enabled {
            hotkey::normalize(key).map_err(|e| e.to_string())?
        } else {
            hotkey::normalize(key).unwrap_or_else(|_| self.settings.hotkey.clone())
        };
        let keep = next.hotkey_enabled
            && self.shortcut.is_some()
            && hotkey::normalize(&self.settings.hotkey).ok().as_ref() == Some(&next.hotkey);
        // Test a new binding before changing either the saved preference or old registration.
        let replacement = if next.hotkey_enabled && !keep {
            Some(Shortcut::new(&next.hotkey, cx)?)
        } else {
            None
        };
        self.data
            .save_settings(&mut next)
            .map_err(|err| format!("设置未保存 · {err}"))?;
        if !keep {
            self.shortcut = replacement;
        }
        self.shortcut_warning = None;
        self.settings = next.clone();
        if let Some(h) = &mut self.hub {
            h.key
                .update(cx, |field, cx| field.set_text(&next.hotkey, cx));
            h.draft = next;
        }
        Ok(())
    }
}
