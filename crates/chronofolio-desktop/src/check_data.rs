use super::*;
use crate::workspace::{Action, Area};
use chronofolio_storage::ExportFormat;
use std::{fs, path::PathBuf};

/// Coordinate the native data smoke test without global modifiers or screen coordinates.
pub(super) fn key(this: &mut Journal, key: &str, w: &mut Window, cx: &mut Context<Journal>) {
    if key == "f21" && this.hub.is_none() {
        w.defer(cx, |w, cx| {
            w.dispatch_keystroke(Keystroke::parse("ctrl-shift-b").unwrap(), cx);
        });
        return;
    }
    if !matches!(key, "f22" | "f23") || !this.hub.as_ref().is_some_and(|hub| hub.page == Page::Data)
    {
        return;
    }
    let Some(directory) = fixture_directory() else {
        return;
    };
    let Ok(request) = fs::read_to_string(directory.join("data-smoke-command.txt")) else {
        return;
    };
    if key == "f22" {
        run(this, request.trim(), w, cx);
    } else {
        let data = &this.workspace;
        let output = data
            .output
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let status = format!(
            "command={}\nbusy={}\nresult={}\nissue={}\noutput={}\nconfirm_trash={}\nrecoveries={}\ntrash={}\nentries={}\ntasks={}\n",
            request.trim(),
            data.running.is_some(),
            single_line(data.result.as_deref()),
            single_line(data.issue.as_deref()),
            output,
            data.confirm_trash,
            data.recoveries.len(),
            data.trash.len(),
            this.index.summaries.len(),
            this.index.tasks.len(),
        );
        fs::write(directory.join("data-smoke-status.txt"), status)
            .expect("write data smoke status");
    }
}

fn fixture_directory() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?;
    let directory = path.parent()?;
    directory
        .file_name()?
        .to_str()?
        .starts_with("smoke-data-visual-")
        .then(|| directory.to_path_buf())
}

fn run(this: &mut Journal, command: &str, w: &mut Window, cx: &mut Context<Journal>) {
    let area = match command {
        "archives" => Some(Area::Archives),
        "recovery" => Some(Area::Recover),
        "trash-area" => Some(Area::Trash),
        _ => None,
    };
    if let Some(area) = area {
        this.workspace.clear_result();
        this.workspace_area(area, cx);
        return;
    }
    let archive = this.workspace.backups.first().cloned();
    let action = match command {
        "backup" => Some(Action::Backup),
        "verify" => archive.map(Action::Verify),
        "restore" => archive.map(Action::Restore),
        "markdown" => Some(Action::Export(ExportFormat::Markdown)),
        "html" => Some(Action::Export(ExportFormat::Html)),
        "rebuild" => Some(Action::Rebuild),
        _ => None,
    };
    if let Some(action) = action {
        this.run_job(action, cx);
        return;
    }
    match command {
        "trash-confirm" | "trash" => this.trash_current(w, cx),
        "restore-trash" => {
            if let Some(item) = this.workspace.trash.first().cloned() {
                this.restore_trashed(&item, w, cx);
            }
        }
        "recover-copy" => {
            if let Some(id) = this.workspace.recoveries.first().map(|item| item.id) {
                this.recover_draft(id, w, cx);
            }
        }
        _ => {}
    }
}

fn single_line(text: Option<&str>) -> String {
    text.unwrap_or_default().replace(['\r', '\n'], " ")
}
