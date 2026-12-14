use super::*;
use chronofolio_storage::Template;

pub(super) struct Manager {
    pub items: Vec<Template>,
    pub selected: Option<usize>,
    pub book: usize,
    pub name: Entity<TextInput>,
    pub body: Entity<TextInput>,
    pub editor_scroll: EditorScroll,
    pub preview: bool,
    pub warning: Option<String>,
}

impl Manager {
    pub fn original(&self) -> Option<&Template> {
        self.selected.map(|i| &self.items[i])
    }

    pub fn dirty(&self, cx: &App) -> bool {
        let body = self.body.read(cx);
        match self.original() {
            Some(t) => body.text() != t.body || body.committed() != t.body,
            None => !self.name.read(cx).is_empty() || !body.is_empty(),
        }
    }
}

impl Journal {
    pub(super) fn book_template(&self, id: &str) -> Result<Option<Template>, String> {
        let Some(name) = self
            .books
            .items
            .iter()
            .find(|b| b.id == id)
            .and_then(|b| b.default_template.as_deref())
        else {
            return Ok(None);
        };
        match self
            .data
            .templates()
            .map(|list| list.into_iter().find(|t| t.name == name))
        {
            Ok(Some(t)) => Ok(Some(t)),
            Ok(None) => Err(format!("找不到默认模板「{name}」，可以直接记录。")),
            Err(e) => Err(format!("默认模板读取失败，可直接记录 · {e}")),
        }
    }

    pub(super) fn apply_book_default(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.book_template(id) {
            Ok(Some(t)) => self.insert_template(&t, cx),
            Ok(None) => return,
            Err(e) => self.template_notice = Some(e),
        }
        cx.notify();
    }

    pub(super) fn manage_templates(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.flush(cx) {
            return;
        }
        match self.data.templates() {
            Ok(items) => {
                self.panel = None;
                let book = self
                    .books
                    .items
                    .iter()
                    .position(|b| !b.archived && b.id == self.active().classification.notebook)
                    .unwrap_or(0);
                let selected = (!items.is_empty()).then_some(0);
                self.load_template(items, selected, book, w, cx);
            }
            Err(e) => {
                self.notice = Some(format!("模板读取失败 · {e}"));
                cx.notify();
            }
        }
    }

    fn load_template(
        &mut self,
        items: Vec<Template>,
        selected: Option<usize>,
        book: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = cx.new(|cx| TextInput::new(w, cx).placeholder("模板名称（无需 .md）"));
        let body = cx.new(|cx| {
            let mut field = TextInput::new(w, cx)
                .highlighter(syntax::markdown_highlighter(cx.weak_entity()))
                .multi_line(12, usize::MAX)
                .placeholder("输入 Markdown 模板正文…");
            if let Some(i) = selected {
                field.set_text(&items[i].body, cx);
            }
            field
        });
        cx.subscribe_in(&name, w, |this, _, event, w, cx| {
            if let Some(m) = &this.manager
                && matches!(event, InputEvent::Submit)
            {
                m.body.read(cx).focus().clone().focus(w, cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&body, |_, _, _, cx| cx.notify()).detach();
        let focus = if selected.is_some() { &body } else { &name };
        focus.read(cx).focus().clone().focus(w, cx);
        self.manager = Some(Manager {
            items,
            selected,
            book,
            name,
            body,
            editor_scroll: Default::default(),
            preview: false,
            warning: None,
        });
        cx.notify();
    }

    pub(super) fn template_changes_resolved(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(m) = &mut self.manager
            && m.dirty(cx)
        {
            m.warning = Some("模板尚未保存，请先保存或放弃修改。".into());
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn select_template(
        &mut self,
        index: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.template_changes_resolved(cx)
            && let Some(m) = self.manager.take()
        {
            self.load_template(m.items, index, m.book, w, cx);
        }
    }

    pub(super) fn exit_templates(&mut self, discard: bool, w: &mut Window, cx: &mut Context<Self>) {
        if discard || self.template_changes_resolved(cx) {
            self.manager = None;
            self.restore_focus(w, cx);
        }
    }

    pub(super) fn preview_template(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &mut self.manager else { return };
        m.preview = !m.preview;
        if m.preview {
            self.reading_focus.focus(w, cx);
        } else {
            m.body.read(cx).focus().clone().focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn save_template(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &mut self.manager else { return };
        let name = m
            .original()
            .map(|t| t.name.as_str())
            .unwrap_or_else(|| m.name.read(cx).committed().trim());
        let body = m.body.read(cx).committed();
        if m.body.read(cx).edits().1 || m.name.read(cx).edits().1 {
            m.warning = Some("请先完成输入法组字。".into());
        } else {
            match self.data.save_template(m.original(), name, body) {
                Ok(saved) => {
                    let i = m.items.binary_search_by(|t| t.name.cmp(&saved.name));
                    m.selected = Some(match i {
                        Ok(i) => {
                            m.items[i] = saved;
                            i
                        }
                        Err(i) => {
                            m.items.insert(i, saved);
                            i
                        }
                    });
                    m.warning = None;
                    m.preview = false;
                    m.body.read(cx).focus().clone().focus(w, cx);
                }
                Err(e) => m.warning = Some(format!("模板未保存 · {e}")),
            }
        }
        cx.notify();
    }

    pub(super) fn set_book_template(&mut self, clear: bool, cx: &mut Context<Self>) {
        let Some(m) = &mut self.manager else { return };
        let book = &self.books.items[m.book];
        let name = m.original().map(|t| t.name.as_str());
        if !clear && (name.is_none() || m.dirty(cx)) {
            m.warning = Some("请先保存模板，再设为默认。".into());
        } else {
            let target = if clear || book.default_template.as_deref() == name {
                None
            } else {
                name
            };
            let id = book.id.clone();
            m.warning = self
                .data
                .set_default_template(&mut self.books, &id, target)
                .err()
                .map(|e| format!("默认模板未更新 · {e}"));
        }
        cx.notify();
    }
}
