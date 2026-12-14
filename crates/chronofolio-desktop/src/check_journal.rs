use std::path::{Path, PathBuf};

use super::*;
use crate::review::Period;

const PHOTO: &str = "湖面晨光.jpg";
const PREVIEW_TASK: &str = "挑一张适合做封面的照片";
const BOARD_TASK: &str = "绘制下次散步的路线";
const QUERY: &str = "银纹";

/// Bridges isolated smoke events to production actions that require global Win32 modifier state
/// or mouse coordinates. The fixture supplies the chosen attachment without opening a dialog.
pub(super) fn key(this: &mut Journal, key: &str, w: &mut Window, cx: &mut Context<Journal>) {
    if !matches!(key, "f14" | "f18" | "f19" | "f20") {
        return;
    }
    let Some(fixture) = fixture() else { return };
    match (key, this.hub.as_ref().map(|hub| hub.page)) {
        ("f18", None) if !this.split => dispatch("ctrl-shift-e", w, cx),
        ("f18", None) => split_attachment_and_task(this, &fixture, w, cx),
        ("f19", None) => dispatch("ctrl-shift-t", w, cx),
        ("f19", Some(Page::Tasks)) => toggle_and_jump(this, &fixture, w, cx),
        ("f20", None) => dispatch("ctrl-shift-r", w, cx),
        ("f20", Some(Page::Review)) => select_year(this, &fixture, cx),
        ("f14", None) => check_search(this, &fixture, w, cx),
        ("f14", Some(Page::Tasks)) => check_stale_source(this, &fixture, w, cx),
        _ => {}
    }
}

fn fixture() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let folder = executable.parent()?;
    let name = folder.file_name()?.to_str()?;
    (name.starts_with("smoke-journal-") && folder.join(PHOTO).is_file()).then(|| folder.to_owned())
}

fn dispatch(keystroke: &'static str, w: &mut Window, cx: &mut Context<Journal>) {
    w.defer(cx, move |w, cx| {
        w.dispatch_keystroke(Keystroke::parse(keystroke).unwrap(), cx);
    });
}

fn split_attachment_and_task(
    this: &mut Journal,
    fixture: &Path,
    w: &mut Window,
    cx: &mut Context<Journal>,
) {
    if this.importing {
        return;
    }
    let body = this.editor.read(cx).committed();
    if !body.contains("![湖面晨光.jpg](assets/") {
        let end = body.len();
        this.editor
            .update(cx, |editor, cx| editor.select(end..end, cx));
        this.import_files(vec![fixture.join(PHOTO)], w, cx);
        return;
    }
    let marker = chronofolio_core::tasks::extract(body)
        .into_iter()
        .find(|task| task.label == PREVIEW_TASK)
        .expect("missing split preview task");
    if !marker.done {
        this.toggle_preview_marker(&marker, cx);
        dispatch("ctrl-s", w, cx);
    }
}

fn toggle_and_jump(this: &mut Journal, fixture: &Path, w: &mut Window, cx: &mut Context<Journal>) {
    let Some(item) = this
        .hub
        .as_ref()
        .unwrap()
        .board
        .matches(&this.index, cx)
        .into_iter()
        .find(|item| item.task.label == BOARD_TASK)
        .cloned()
    else {
        return;
    };
    assert_ne!(
        item.date,
        this.active().date(),
        "task must jump across dates"
    );
    this.toggle_task(&item, cx);
    let updated = this
        .index
        .tasks
        .iter()
        .find(|candidate| {
            candidate.date == item.date
                && candidate.name == item.name
                && candidate.task.offset == item.task.offset
        })
        .cloned()
        .expect("missing task after toggle");
    assert!(updated.task.done, "task board did not update the marker");
    this.jump_to_task(&updated, w, cx);
    assert!(this.hub.is_none());
    assert_eq!(this.active().date(), updated.date);
    assert_eq!(this.active().name(), updated.name);
    let offset = updated.task.offset;
    assert_eq!(this.editor.read(cx).selection(), offset..offset + 3);
    proof(fixture, "jump");
}

fn select_year(this: &mut Journal, fixture: &Path, cx: &mut Context<Journal>) {
    let review = &mut this.hub.as_mut().unwrap().review;
    let anniversary = review.data(&this.index);
    assert_eq!(review.period, Period::Anniversary);
    assert_eq!(anniversary.entries.len(), 2);
    assert_eq!(anniversary.rated_days, 2);
    review.select(Period::Year);
    let year = review.data(&this.index);
    assert_eq!(year.buckets.len(), 12);
    assert!(!year.entries.is_empty());
    assert!(year.completed_tasks > 0);
    cx.notify();
    proof(fixture, "year");
}

fn check_search(this: &Journal, fixture: &Path, w: &Window, cx: &Context<Journal>) {
    if !this.browsing || this.querying.is_some() || this.loading || this.snippets.is_empty() {
        return;
    }
    assert_eq!(this.search.read(cx).committed(), QUERY);
    assert_eq!(this.snippets.len(), 1);
    let ((date, name), snippet) = this.snippets.iter().next().unwrap();
    let summary = this
        .index
        .summaries
        .iter()
        .find(|summary| summary.date == *date && summary.name == *name)
        .expect("search result must have an indexed summary");
    assert!(!summary.title.contains(QUERY) && !summary.excerpt.contains(QUERY));
    assert!(snippet.contains(QUERY));
    proof(fixture, "search");
    let field = this.editor.read(cx);
    if field.committed().get(field.selection()) == Some(QUERY) {
        assert!(
            field.focus().is_focused(w),
            "the active result must receive further text input"
        );
        proof(fixture, "located");
    }
}

fn check_stale_source(
    this: &mut Journal,
    fixture: &Path,
    w: &mut Window,
    cx: &mut Context<Journal>,
) {
    if this.loading {
        return;
    }
    let Some(item) = this
        .index
        .tasks
        .iter()
        .find(|t| t.name == this.active().name() && t.task.label == BOARD_TASK)
        .cloned()
    else {
        return;
    };
    if !fixture.join("ready.proof").is_file() {
        proof(fixture, "ready");
        return;
    }
    let selection = this.editor.read(cx).selection();
    this.jump_to_task(&item, w, cx);
    assert!(
        this.hub
            .as_ref()
            .is_some_and(|h| h.page == Page::Tasks && h.warning.is_some())
    );
    assert_eq!(this.editor.read(cx).selection(), selection);
    proof(fixture, "stale");
}

fn proof(fixture: &Path, name: &str) {
    std::fs::write(fixture.join(format!("{name}.proof")), b"ok").unwrap();
}
