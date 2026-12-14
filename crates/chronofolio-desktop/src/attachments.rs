use super::*;
use std::path::PathBuf;

impl Journal {
    pub(super) fn choose_attachment(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.importing || self.pending_links.is_some() {
            return;
        }
        if self.preview || self.slot.is_none() || self.editor.read(cx).edits().1 {
            self.notice = Some("请先切换到日志编辑模式，并完成输入法组字。".into());
            cx.notify();
            return;
        }
        let selected_editor = self.editor.clone();
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添加到日志".into()),
        });
        cx.spawn_in(w, async move |owner, cx| {
            let result = dialog.await;
            let _ = owner.update_in(cx, |this, w, cx| {
                match result {
                    Ok(Ok(Some(paths)))
                        if this.editor == selected_editor
                            && this.hub.is_none()
                            && this.manager.is_none() =>
                    {
                        this.import_files(paths, w, cx);
                    }
                    Ok(Ok(Some(_))) => this.notice = Some("日志已切换，未导入附件。".into()),
                    Ok(Err(e)) => this.notice = Some(format!("无法选择附件 · {e}")),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn import_files(
        &mut self,
        paths: Vec<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.importing || self.pending_links.is_some() || paths.is_empty() || self.slot.is_none()
        {
            return;
        }
        self.importing = true;
        self.notice = None;
        let date = self.day.date;
        let data = self.data.clone();
        let task = cx.background_executor().spawn(async move {
            let mut links = Vec::new();
            let mut errors = Vec::new();
            for path in paths {
                match data.import_attachment(date, &path) {
                    Ok(file) => links.push(file.markdown),
                    Err(e) => errors.push(format!(
                        "{} · {e}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    )),
                }
            }
            (links, errors)
        });
        cx.spawn_in(w, async move |owner, cx| {
            let (links, errors) = task.await;
            let _ = owner.update_in(cx, |this, w, cx| {
                this.importing = false;
                if let Some(reason) = errors.first() {
                    this.notice = Some(format!("有 {} 个附件未导入 · {reason}", errors.len()));
                }
                if !links.is_empty() {
                    let newline = if this.editor.read(cx).committed().contains("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    };
                    this.pending_links = Some(links.join(newline));
                    this.insert_attachment_links(w, cx);
                } else if this.settings.autosave_ms > 0 {
                    this.flush(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn insert_attachment_links(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).edits().1 {
            return;
        }
        if let Some(links) = self.pending_links.take() {
            self.editor.update(cx, |edit, cx| {
                // Do not replace a selection that changed while file copying ran.
                let end = edit.selection().end;
                edit.select(end..end, cx);
                edit.insert(&links, cx);
            });
            self.restore_focus(w, cx);
        }
    }
}
