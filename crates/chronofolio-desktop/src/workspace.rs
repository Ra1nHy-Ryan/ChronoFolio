use super::*;
use chronofolio_storage::{Backup, ExportFormat, IndexProgress, Recovery, Trashed};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Area {
    #[default]
    Archives,
    Recover,
    Trash,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Scope {
    Day,
    Month,
    Year,
    #[default]
    All,
}

impl Scope {
    fn range(self, date: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
        let start = match self {
            Self::Day => return Some((date, date)),
            Self::Month => date.with_day(1)?,
            Self::Year => date.with_ordinal(1)?,
            Self::All => return None,
        };
        let months = if self == Self::Month { 1 } else { 12 };
        let end = start
            .checked_add_months(chrono::Months::new(months))?
            .pred_opt()?;
        Some((start, end))
    }
}

pub(super) enum Action {
    Backup,
    Daily,
    Verify(Backup),
    Restore(Backup),
    Export(ExportFormat),
    Rebuild,
}

pub(super) struct Job {
    pub label: &'static str,
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<IndexProgress>,
}

#[derive(Default)]
pub(super) struct Workspace {
    pub area: Area,
    pub scope: Scope,
    pub recoveries: Vec<Recovery>,
    pub diagnostics: Vec<String>,
    pub trash: Vec<Trashed>,
    pub backups: Vec<Backup>,
    pub running: Option<Job>,
    pub result: Option<String>,
    pub output: Option<PathBuf>,
    pub issue: Option<String>,
    pub confirm_trash: bool,
    pub confirm_delete: Option<uuid::Uuid>,
    pub limit: usize,
}

impl Workspace {
    pub fn new(data: &DataDir) -> Self {
        let (recoveries, diagnostics) = data
            .list_recovery_with_warnings()
            .unwrap_or_else(|err| (vec![], vec![format!("无法读取恢复快照 · {err}")]));
        Self {
            recoveries,
            diagnostics,
            limit: 30,
            ..Default::default()
        }
    }

    pub fn clear_result(&mut self) {
        self.issue = None;
        self.output = None;
        self.result = None;
        self.confirm_trash = false;
        self.confirm_delete = None;
    }
}

#[derive(Default)]
struct Outcome {
    message: Option<String>,
    path: Option<PathBuf>,
    index: Option<IndexSnapshot>,
}

impl Outcome {
    fn saved(message: String, path: PathBuf) -> Self {
        Self {
            message: Some(message),
            path: Some(path),
            index: None,
        }
    }
}

impl Journal {
    pub(super) fn job_finished(&mut self, cx: &mut Context<Self>) -> bool {
        if self.workspace.running.is_some() {
            self.workspace.issue = Some("数据操作仍在进行，请稍候再关闭。".into());
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn workspace_area(&mut self, area: Area, cx: &mut Context<Self>) {
        self.workspace.area = area;
        self.workspace.confirm_trash = false;
        self.workspace.confirm_delete = None;
        self.workspace.limit = 30;
        if self.workspace.running.is_none() {
            let result = match area {
                Area::Archives => self
                    .data
                    .list_backups()
                    .map(|items| self.workspace.backups = items),
                Area::Trash => self
                    .data
                    .list_trash()
                    .map(|items| self.workspace.trash = items),
                // Only offer snapshots that predate launch. Never discard an active editor's checkpoint.
                Area::Recover => Ok(()),
            };
            if let Err(err) = result {
                self.workspace.issue = Some(format!("无法读取列表 · {err}"));
            }
        }
        cx.notify();
    }

    pub(super) fn run_job(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.workspace.running.is_some() {
            return;
        }
        if !self.flush(cx) {
            return;
        }
        let label = match &action {
            Action::Backup | Action::Daily => "正在创建备份",
            Action::Verify(_) => "正在校验备份",
            Action::Restore(_) => "正在恢复到独立目录",
            Action::Export(_) => "正在导出",
            Action::Rebuild => "正在重建索引",
        };
        let cancel = matches!(action, Action::Rebuild).then(|| Arc::new(AtomicBool::new(false)));
        let range = self.workspace.scope.range(self.day.date);
        let data = self.data.clone();
        self.workspace.clear_result();
        self.workspace.running = Some(Job {
            label,
            cancel: cancel.clone(),
            progress: None,
        });
        let (tx, rx) = async_channel::bounded(1);
        let work = cx.background_executor().spawn(async move {
            match action {
                Action::Backup => data
                    .create_backup()
                    .map(|b| Outcome::saved("已创建并校验 ZIP 备份。".into(), b.path)),
                Action::Daily => data.create_daily_backup().map(|b| match b {
                    None => Outcome::default(),
                    Some(b) => Outcome::saved("今日启动备份已保存。".into(), b.path),
                }),
                Action::Verify(b) => data.verify_backup(&b).map(|_| {
                    Outcome::saved("备份完整，文件清单与 SHA-256 校验通过。".into(), b.path)
                }),
                Action::Restore(b) => data.restore_backup(&b).map(|path| {
                    Outcome::saved("已恢复到新的 data 目录，当前工作区未改动。".into(), path)
                }),
                Action::Export(format) => data.export(format, range).map(|result| {
                    Outcome::saved(format!("已导出 {} 篇日志。", result.count), result.path)
                }),
                Action::Rebuild => data
                    .refresh_index_with_progress(true, |p| {
                        let _ = tx.try_send(p);
                        !cancel
                            .as_ref()
                            .is_some_and(|flag| flag.load(Ordering::Relaxed))
                    })
                    .map(|index| Outcome {
                        message: Some(format!(
                            "索引已重建，包含 {} 篇日志和 {} 项任务。",
                            index.summaries.len(),
                            index.tasks.len()
                        )),
                        index: Some(index),
                        path: None,
                    }),
            }
        });
        cx.spawn(async move |owner, cx| {
            while let Ok(progress) = rx.recv().await {
                let _ = owner.update(cx, |this, cx| {
                    if let Some(job) = &mut this.workspace.running {
                        job.progress = Some(progress);
                        cx.notify();
                    }
                });
            }
            let result = work.await;
            let _ = owner.update(cx, |this, cx| {
                this.workspace.running = None;
                this.workspace.issue = None;
                match result {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                        this.workspace.result = Some("已取消重建，保留原索引。".into())
                    }
                    Err(e) => this.workspace.issue = Some(format!("操作未完成 · {e}")),
                    Ok(done) => {
                        this.workspace.output = done.path;
                        this.workspace.result = done.message;
                        if let Some(index) = done.index {
                            this.apply_index(index, cx);
                        }
                    }
                }
                this.workspace_area(this.workspace.area, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn trash_current(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.running.is_some() || self.slot.is_none() || !self.active().is_saved() {
            return;
        }
        if !self.workspace.confirm_trash {
            self.workspace.confirm_trash = true;
            cx.notify();
            return;
        }
        if !self.flush(cx) {
            return;
        }
        self.workspace.clear_result();
        match self.data.trash_entry(self.active()) {
            Ok(item) => {
                let slot = self.slot.unwrap();
                if slot == 0 {
                    self.day.entries[0] = Entry::new(item.date, true);
                } else {
                    self.day.entries.remove(slot);
                }
                self.switch(Some(0), w, cx);
                self.reading_focus.focus(w, cx);
                self.refresh_marks();
                self.changed_date(item.date, cx);
                self.workspace.result = Some("日志已移入回收站，日期属性和附件仍保留。".into());
                self.workspace_area(Area::Trash, cx);
            }
            Err(e) => self.workspace.issue = Some(format!("未移入回收站 · {e}")),
        }
        cx.notify();
    }

    pub(super) fn restore_trashed(
        &mut self,
        item: &Trashed,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.running.is_some() {
            return;
        }
        self.workspace.clear_result();
        if item.date == self.day.date
            && self.day.entries.iter().any(|entry| {
                !entry.is_saved()
                    && entry.name() == item.name
                    && entry.classification != Classification::default()
            })
        {
            self.workspace.issue = Some("同名空白记录已有暂存分类，请先保存或清除分类。".into());
            cx.notify();
            return;
        }
        match self.data.restore_entry(item) {
            Ok(()) => {
                self.workspace.result = Some("已恢复原始文件。".into());
                self.workspace_area(Area::Trash, cx);
                self.reload_after_restore(item.date, w, cx);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                self.workspace.issue =
                    Some("原路径已被占用，保留了现有日志和回收站中的文件。".into())
            }
            Err(err) => self.workspace.issue = Some(format!("恢复失败 · {err}")),
        }
        cx.notify();
    }

    fn reload_after_restore(&mut self, date: NaiveDate, w: &mut Window, cx: &mut Context<Self>) {
        self.changed_date(date, cx);
        self.refresh_marks();
        if self.day.date != date {
            return;
        }
        let name = self.active().name().to_owned();
        match self.read_day_with_drafts(date) {
            Ok(day) => {
                let slot = self.slot.map(|_| {
                    day.entries
                        .iter()
                        .position(|e| e.name() == name)
                        .unwrap_or(0)
                });
                self.day = day;
                self.switch(slot, w, cx);
                self.reading_focus.focus(w, cx);
            }
            Err(e) => self.workspace.issue = Some(format!("原文件已恢复，无法重新打开该日 · {e}")),
        }
    }

    pub(super) fn recover_draft(&mut self, id: uuid::Uuid, w: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.running.is_some() {
            return;
        }
        self.workspace.clear_result();
        let Some(item) = self.workspace.recoveries.iter().find(|r| r.id == id) else {
            return;
        };
        match self.data.recover_copy(item) {
            Ok(saved) => {
                self.workspace.recoveries.retain(|r| r.id != id);
                self.workspace.result = Some(format!("已在 {} 恢复为独立日志。", saved.date()));
                self.reload_after_restore(saved.date(), w, cx);
                self.open_hub_entry(saved.date(), saved.name(), w, cx);
            }
            Err(e) => self.workspace.issue = Some(format!("恢复草稿时遇到问题 · {e}")),
        }
        cx.notify();
    }

    pub(super) fn discard_draft(&mut self, id: uuid::Uuid, cx: &mut Context<Self>) {
        if self.workspace.running.is_some() {
            return;
        }
        if self.workspace.confirm_delete != Some(id) {
            self.workspace.confirm_delete = Some(id);
            cx.notify();
            return;
        }
        self.workspace.clear_result();
        let Some(item) = self.workspace.recoveries.iter().find(|r| r.id == id) else {
            return;
        };
        match self.data.discard_recovery(item) {
            Ok(()) => {
                self.workspace.recoveries.retain(|r| r.id != id);
                self.workspace.result = Some("已删除所选恢复快照。".into());
            }
            Err(e) => self.workspace.issue = Some(format!("快照未删除 · {e}")),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Datelike, NaiveDate, Scope};
    #[test]
    fn export_scopes_cover_leap_day_and_year_end() {
        let date = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
        let month = Scope::Month.range(date).unwrap();
        assert_eq!((month.0.day(), month.1.day()), (1, 29));
        let year = Scope::Year.range(date).unwrap();
        assert_eq!((year.0.ordinal(), year.1.ordinal()), (1, 366));
        assert_eq!(Scope::All.range(date), None);
        assert_eq!(Scope::Day.range(date), Some((date, date)));
    }
}
