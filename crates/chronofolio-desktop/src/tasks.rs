use super::*;
use chronofolio_core::tasks::{self, Task as Marker};
use chronofolio_storage::IndexedTask;

pub(super) struct Board {
    pub query: Entity<TextInput>,
    pub done: Option<bool>,
    pub limit: usize,
}

impl Board {
    pub fn new(w: &mut Window, cx: &mut Context<Journal>) -> Self {
        let query = cx.new(|cx| TextInput::new(w, cx).placeholder("筛选任务或日期"));
        cx.subscribe(&query, |journal, _, event, cx| {
            if let Some(h) = &mut journal.hub
                && matches!(event, InputEvent::Changed)
            {
                h.board.limit = 60;
                cx.notify();
            }
        })
        .detach();
        Self {
            query,
            done: Some(false),
            limit: 60,
        }
    }

    pub fn matches<'a>(&self, index: &'a IndexSnapshot, cx: &App) -> Vec<&'a IndexedTask> {
        let query = fold(self.query.read(cx).committed().trim());
        index
            .tasks
            .iter()
            .filter(|item| {
                self.done.is_none_or(|done| done == item.task.done)
                    && (query.is_empty()
                        || fold(&item.task.label).contains(&query)
                        || item.date.to_string().contains(&query))
            })
            .collect()
    }
}

impl Journal {
    pub(super) fn jump_to_task(
        &mut self,
        item: &IndexedTask,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_hub_entry(item.date, &item.name, w, cx) {
            return;
        }
        let body = self.editor.read(cx).committed();
        if tasks::toggle(body, &item.task).is_none() {
            self.notice = Some("原文已变化，已打开当前版本。请在任务页重新定位。".into());
            self.rescan(cx);
            return;
        }
        self.preview = false;
        let offset = item.task.offset;
        self.editor
            .update(cx, |editor, cx| editor.select(offset..offset + 3, cx));
        self.restore_focus(w, cx);
    }

    pub(super) fn toggle_task(&mut self, item: &IndexedTask, cx: &mut Context<Self>) {
        let result = self.toggle_saved_marker(item, cx);
        if let Some(h) = &mut self.hub {
            h.feedback = result.is_ok().then(|| "已更新原文中的任务标记。".into());
            h.warning = result.err().map(|e| format!("任务未更新 · {e}"));
        }
        self.changed_date(item.date, cx);
        cx.notify();
    }

    fn toggle_saved_marker(
        &mut self,
        item: &IndexedTask,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        // The selected entry might be open behind this page. Use the same baseline in that case.
        let local = (self.day.date == item.date)
            .then(|| self.day.entries.iter().position(|e| e.name() == item.name))
            .flatten();
        let editing = local.is_some() && local == self.slot;
        let mut entry = if let Some(i) = local {
            if editing
                && (self.editor.read(cx).edits().1
                    || self.editor.read(cx).committed() != self.day.entries[i].body)
            {
                return Err(io::Error::other("请先返回日志，完成输入并保存。"));
            }
            self.day.entries[i].clone()
        } else {
            self.data
                .load_day(item.date)?
                .entries
                .into_iter()
                .find(|e| e.name() == item.name)
                .ok_or_else(|| io::Error::other("原文已移动或不可读。"))?
        };
        let updated = tasks::toggle(&entry.body, &item.task)
            .ok_or_else(|| io::Error::other("原文已变化，正在刷新任务。"))?;
        self.data.save_entry(&mut entry, &updated)?;
        if let Some(i) = local {
            self.day.entries[i] = entry;
        }
        if editing {
            self.edit_marker(&item.task, cx);
        }
        // Refresh all offsets' revision hashes at once, so two quick clicks can succeed.
        let markers = tasks::extract(&updated);
        for task in self
            .index
            .tasks
            .iter_mut()
            .filter(|t| t.date == item.date && t.name == item.name)
        {
            if let Ok(i) = markers.binary_search_by_key(&task.task.offset, |m| m.offset) {
                task.task = markers[i].clone();
            }
        }
        Ok(())
    }

    fn edit_marker(&mut self, marker: &Marker, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let selection = editor.selection();
            editor.select(marker.offset + 1..marker.offset + 2, cx);
            editor.insert(if marker.done { " " } else { "x" }, cx);
            editor.select(selection, cx);
        });
    }

    pub(super) fn toggle_preview_marker(&mut self, marker: &Marker, cx: &mut Context<Self>) {
        let input = self.editor.read(cx);
        if input.edits().1 || tasks::toggle(input.committed(), marker).is_none() {
            self.notice = Some("任务位置已变化或正在组字，请稍后重试。".into());
        } else {
            self.edit_marker(marker, cx);
            if self.preview {
                self.flush(cx);
            }
        }
        cx.notify();
    }
}
