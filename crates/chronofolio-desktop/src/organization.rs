use super::*;
use chronofolio_storage::Template;

#[derive(Default, PartialEq, Eq)]
pub(super) struct Filters {
    pub book: Option<String>,
    pub tag: Option<String>,
    pub favorite: bool,
}

impl Filters {
    pub fn matches(&self, class: &Classification) -> bool {
        (!self.favorite || class.favorite)
            && self.book.as_ref().is_none_or(|id| class.notebook == *id)
            && self.tag.as_ref().is_none_or(|tag| class.tags.contains(tag))
    }
}

#[derive(PartialEq, Eq, Clone)]
pub(super) enum Panel {
    Classify,
    Templates(Vec<Template>),
    Books(Option<String>),
}

pub(super) enum Criterion {
    Book(String),
    Tag(String),
    Favorite,
}

fn add_tags(list: &mut Vec<String>, input: &str) {
    for name in input
        .split([',', '，', '、', '\n'])
        .map(|s| s.trim().trim_start_matches('#').trim())
        .filter(|s| !s.is_empty())
    {
        let key = fold(name);
        if !list.iter().any(|t| fold(t) == key) {
            list.push(name.to_owned());
        }
    }
}

impl Journal {
    pub(super) fn can_apply_template(&self, cx: &Context<Self>) -> bool {
        let editor = self.editor.read(cx);
        self.slot.is_some()
            && !self.preview
            && !self.active().is_saved()
            && editor.is_empty()
            && editor.committed().is_empty()
    }

    pub(super) fn choose_template(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_apply_template(cx) {
            return;
        }
        match self.data.templates() {
            Ok(items) => self.show_panel(Panel::Templates(items), w, cx),
            Err(e) => {
                self.notice = Some(format!("模板读取失败 · {e}"));
                cx.notify();
            }
        }
    }

    pub(super) fn apply_template(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some((Panel::Templates(items), _)) = &self.panel else {
            return;
        };
        let Some(item) = items.get(index) else { return };
        self.insert_template(item, cx);
        self.escape_view(w, cx);
    }

    pub(super) fn insert_template(&self, item: &Template, cx: &mut Context<Self>) {
        if self.can_apply_template(cx) {
            let entry = self.active();
            let body = chronofolio_core::expand_template(
                &item.body,
                self.day.date,
                &entry.time,
                &self.book_name(&entry.classification.notebook),
            );
            // set_text emits Changed. Only flush may advance the saved body.
            self.editor.update(cx, |field, cx| field.set_text(body, cx));
        }
    }

    pub(super) fn book_name(&self, id: &str) -> String {
        self.books
            .items
            .iter()
            .find(|b| b.id == id)
            .map(|b| format!("{}{}", b.name, if b.archived { "（已归档）" } else { "" }))
            .unwrap_or_else(|| id.to_string())
    }

    pub(super) fn show_panel(&mut self, panel: Panel, w: &mut Window, cx: &mut Context<Self>) {
        if panel == Panel::Classify && self.slot.is_none() {
            return;
        }
        if !self.flush(cx) {
            return;
        }
        self.focus_mode = false;
        self.split = false;
        let initial = match &panel {
            Panel::Books(Some(id)) => self
                .books
                .items
                .iter()
                .find(|b| b.id == *id)
                .map(|b| b.name.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let field = cx.new(|cx| {
            let mut input = TextInput::new(w, cx).placeholder(match panel {
                Panel::Classify => "输入标签，用逗号分隔",
                Panel::Templates(_) => "筛选模板名称",
                Panel::Books(_) => "日志本名称",
            });
            input.set_text(initial, cx);
            input
        });
        cx.subscribe_in(&field, w, |this, source, event, w, cx| {
            if this.panel.as_ref().is_some_and(|(_, f)| f == source) {
                if matches!(event, InputEvent::Submit) {
                    this.submit_panel(w, cx);
                }
                cx.notify();
            }
        })
        .detach();
        field.read(cx).focus().clone().focus(w, cx);
        self.panel = Some((panel, field));
        cx.notify();
    }

    pub(super) fn submit_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((panel, input)) = &self.panel else {
            return;
        };
        let value = input.read(cx).committed().trim().to_string();
        match panel {
            Panel::Templates(items) => {
                let query = fold(&value);
                if let Some(index) = items.iter().position(|t| fold(&t.name).contains(&query)) {
                    self.apply_template(index, w, cx);
                }
            }
            _ if value.is_empty() => return,
            Panel::Classify => {
                let mut class = self.active().classification.clone();
                add_tags(&mut class.tags, &value);
                if self.reclassify(class, cx) {
                    self.show_panel(Panel::Classify, w, cx);
                }
            }
            Panel::Books(id) => {
                let result = if let Some(id) = id {
                    self.data.rename_book(&mut self.books, id, &value)
                } else {
                    self.data.create_book(&mut self.books, &value).map(|_| ())
                };
                self.notice = result.err().map(|err| format!("日志本保存失败 · {err}"));
                if self.notice.is_none() {
                    self.show_panel(Panel::Books(None), w, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn archive(&mut self, id: &str, archive: bool, cx: &mut Context<Self>) {
        self.notice = self
            .data
            .archive_book(&mut self.books, id, archive)
            .err()
            .map(|e| format!("日志本更新失败 · {e}"));
        cx.notify();
    }

    pub(super) fn toggle_star(&mut self, cx: &mut Context<Self>) {
        let mut class = self.active().classification.clone();
        class.favorite = !class.favorite;
        self.reclassify(class, cx);
    }

    pub(super) fn reclassify(&mut self, value: Classification, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.slot else { return false };
        if !self.flush(cx) {
            return false;
        }
        let entry = &mut self.day.entries[index];
        match self.data.classify(entry, value) {
            Ok(()) => {
                self.notice = None;
                if entry.is_saved() {
                    self.changed_date(self.day.date, cx);
                }
                cx.notify();
                true
            }
            Err(e) => {
                self.notice = Some(format!("分类未保存 · {e}"));
                cx.notify();
                false
            }
        }
    }

    pub(super) fn filter_by(&mut self, by: Criterion, w: &mut Window, cx: &mut Context<Self>) {
        if !self.browsing {
            self.browse(false, w, cx);
            if !self.browsing {
                return;
            }
        }
        self.panel = None;
        self.limit = 60;
        match by {
            Criterion::Book(id) => {
                self.filters.book = (self.filters.book.as_ref() != Some(&id)).then_some(id)
            }
            Criterion::Tag(tag) => {
                self.filters.tag = (self.filters.tag.as_ref() != Some(&tag)).then_some(tag)
            }
            Criterion::Favorite => self.filters.favorite = !self.filters.favorite,
        }
        self.search.read(cx).focus().clone().focus(w, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Classification, Filters, add_tags};
    #[test]
    fn combined_filters_and_tags() {
        let mut class = Classification {
            favorite: true,
            ..Default::default()
        };
        add_tags(&mut class.tags, " #阅读， Rust, rust、 读书笔记,中文 标题,");
        assert_eq!(class.tags, ["阅读", "Rust", "读书笔记", "中文 标题"]);
        let mut filters = Filters {
            book: Some("default".into()),
            tag: Some("阅读".into()),
            favorite: true,
        };
        assert!(filters.matches(&class));
        class.favorite = false;
        assert!(!filters.matches(&class));
        filters.favorite = false;
        class.notebook = "other".into();
        assert!(!filters.matches(&class));
        filters.book = None;
        assert!(filters.matches(&class));
        class.tags.clear();
        assert!(!filters.matches(&class));
    }
}
