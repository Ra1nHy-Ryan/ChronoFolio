#![windows_subsystem = "windows"]

mod attachments;
mod browsing;
#[cfg(feature = "visual-test")]
mod check_data;
#[cfg(feature = "visual-test")]
mod check_input;
#[cfg(feature = "visual-test")]
mod check_journal;
#[cfg(feature = "visual-test")]
mod check_settings;
mod drafts;
mod editor_scroll;
mod fields;
mod hotkey;
mod hub;
mod organization;
mod quick;
mod syntax;
use chronofolio_storage::{Classification, Notebooks, QuickTarget, Settings};
use hub::{Hub, Page};
use organization::{Criterion, Filters, Panel};
mod reader;
mod review;
mod tasks;
mod templates;
mod views;
mod workspace;
use chrono::{Datelike, Local, NaiveDate};
use chronofolio_core::search::fold;
use chronofolio_storage::IndexSnapshot;
use chronofolio_storage::{DataDir, Day, Entry};
use editor_scroll::EditorScroll;
use ely_core::forms::{InputEvent, TextInput};
use gpui::{prelude::*, *};
use std::sync::Arc;
use std::{io, time::Duration};

actions!(
    chronofolio,
    [
        Capture,
        QuickCapture,
        Preferences,
        Properties,
        ReviewJournal,
        TaskBoard,
        DataTools,
        Split,
        AttachFile,
        SubmitQuick,
        BlankCapture,
        ManageTemplates,
        ChooseTemplate,
        Save,
        Today,
        Preview,
        FocusMode,
        EscapeView,
        Find,
        Browse,
        Star,
        Organize,
        ManageBooks
    ]
);

struct Journal {
    settings: Settings,
    shortcut: Option<hub::Shortcut>,
    shortcut_warning: Option<String>,
    hub: Option<Hub>,
    workspace: workspace::Workspace,
    draft: drafts::Draft,
    external: Option<String>,
    discard_confirm: bool,
    editor: Entity<TextInput>,
    editor_scroll: EditorScroll,
    data: Arc<DataDir>,
    preview: bool,
    split: bool,
    importing: bool,
    pending_links: Option<String>,
    focus_mode: bool,
    reading_focus: FocusHandle,
    main_display: Option<DisplayId>,
    reader_cache: reader::ReaderCache,
    search: Entity<TextInput>,
    browsing: bool,
    index: IndexSnapshot,
    snippets: std::collections::HashMap<(NaiveDate, String), String>,
    querying: Option<Task<()>>,
    open_search: Option<Task<()>>,
    filters: Filters,
    books: Notebooks,
    manager: Option<templates::Manager>,
    panel: Option<(Panel, Entity<TextInput>)>,
    tags: std::collections::BTreeSet<String>,
    loading: bool,
    limit: usize,
    scan: Option<Task<()>>,
    full_scan: bool,
    changed_days: std::collections::BTreeSet<NaiveDate>,
    cover: Arc<Image>,
    day: Day,
    month: NaiveDate,
    show_calendar: bool,
    marked: Vec<NaiveDate>,
    // Slot zero is the daily page, even before its first save.
    slot: Option<usize>,
    legacy: Option<Entry>,
    error: Option<String>,
    notice: Option<String>,
    template_notice: Option<String>,
    timer: Option<Task<()>>,
    waiting_to_save: bool,
}

fn open_day(data: &DataDir, date: NaiveDate) -> io::Result<Day> {
    let mut day = data.load_day(date)?;
    if !day.entries.first().is_some_and(|e| e.daily) {
        day.entries.insert(0, Entry::new(date, true));
    }
    Ok(day)
}

impl Journal {
    // Blank rows can have a notebook, tags or a star before their first body
    // edit. A same-day refresh (for example, restoring another note from trash)
    // must not silently drop that staged work.
    fn read_day_with_drafts(&self, date: NaiveDate) -> io::Result<Day> {
        let mut day = open_day(&self.data, date)?;
        if date == self.day.date {
            if !self.day.entries[0].is_saved() && !day.entries[0].is_saved() {
                day.entries[0] = self.day.entries[0].clone();
            }
            let staged = self
                .day
                .entries
                .iter()
                .skip(1)
                .filter(|entry| {
                    !entry.is_saved() && !day.entries.iter().any(|row| row.name() == entry.name())
                })
                .cloned()
                .collect::<Vec<_>>();
            day.entries.splice(1..1, staged);
        }
        Ok(day)
    }

    fn new(data: DataDir, day: Day, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(window, cx).placeholder("搜索全文、标签或日期"));
        cx.subscribe_in(&search, window, |this, _, event, w, cx| {
            if matches!(event, InputEvent::Changed) {
                this.open_search = None;
                this.limit = 60;
                this.search_text(cx);
                cx.notify();
            } else if matches!(event, InputEvent::Submit) {
                this.open_first_match(w, cx);
            }
        })
        .detach();
        let editor = Self::field(&day.entries[0].body, window, cx);
        let view = cx.weak_entity();
        cx.observe_window_bounds(window, |this, w, cx| {
            this.main_display = w.display(cx).map(|display| display.id());
        })
        .detach();
        cx.observe_window_activation(window, |this, w, cx| {
            if w.is_window_active() {
                this.main_display = w.display(cx).map(|display| display.id());
                this.reader_cache.clear();
                this.check_external(cx);
            }
        })
        .detach();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |this, cx| {
                if this.job_finished(cx)
                    && this.hub_resolved(cx)
                    && this.template_changes_resolved(cx)
                    && this.flush(cx)
                    && this.close_quick(cx)
                {
                    this.shortcut = None;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(true)
        });
        let (legacy, mut notice) = match data.legacy() {
            Ok(old) => (old, None),
            Err(e) => (None, Some(format!("旧草稿读取失败 · {e}"))),
        };
        let books = data.notebooks().unwrap_or_else(|e| {
            notice = Some(format!("日志本配置无法读取 · {e}"));
            Notebooks::default()
        });
        let settings = data.settings().unwrap_or_else(|e| {
            notice = Some(format!("设置读取失败，已使用默认设置 · {e}"));
            Settings::default()
        });
        let mut journal = Self {
            settings,
            shortcut: None,
            shortcut_warning: None,
            hub: None,
            workspace: workspace::Workspace::new(&data),
            draft: Default::default(),
            external: None,
            discard_confirm: false,
            books,
            manager: None,
            panel: None,
            filters: Filters::default(),
            tags: Default::default(),
            month: day.date.with_day(1).unwrap(),
            show_calendar: false,
            marked: Vec::new(),
            editor,
            editor_scroll: Default::default(),
            data: Arc::new(data),
            preview: false,
            split: false,
            importing: false,
            pending_links: None,
            focus_mode: false,
            reading_focus: cx.focus_handle(),
            main_display: window.display(cx).map(|display| display.id()),
            reader_cache: Default::default(),
            search,
            browsing: false,
            index: IndexSnapshot::default(),
            querying: None,
            open_search: None,
            snippets: Default::default(),
            loading: false,
            limit: 60,
            scan: None,
            full_scan: false,
            changed_days: Default::default(),
            cover: Arc::new(Image::from_bytes(
                ImageFormat::Jpeg,
                include_bytes!("../assets/lake.jpg").to_vec(),
            )),
            day,
            slot: Some(0),
            legacy,
            notice,
            template_notice: None,
            timer: None,
            waiting_to_save: false,
            error: None,
        };
        journal.refresh_marks();
        journal.start_shortcut(cx);
        journal.rescan(cx);
        if journal.settings.daily_backup {
            journal.run_job(workspace::Action::Daily, cx);
        }
        journal
    }

    fn refresh_marks(&mut self) {
        self.marked = chronofolio_core::calendar(self.month)
            .into_iter()
            .flatten()
            .filter(|date| self.data.has_record(*date))
            .collect();
    }

    // Isolate undo history and input-method composition between documents.
    fn field(text: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        let editor = cx.new(|cx| {
            let mut field = TextInput::new(window, cx)
                .highlighter(syntax::markdown_highlighter(cx.weak_entity()))
                .multi_line(14, usize::MAX)
                .placeholder("写下此刻的想法…");
            field.set_text(text, cx);
            field
        });
        editor.read(cx).focus().clone().focus(window, cx);
        cx.subscribe(&editor, |this, source, event, cx| {
            if source == this.editor && matches!(event, InputEvent::Changed) {
                this.discard_confirm = false;
                this.schedule_checkpoint(cx);
                if matches!(this.panel, Some((Panel::Templates(_), _)))
                    && !this.can_apply_template(cx)
                {
                    this.panel = None;
                }
                this.waiting_to_save = false;
                this.defer_save(this.settings.autosave_ms, cx);
                cx.notify();
            }
        })
        .detach();
        editor
    }

    fn active(&self) -> &Entry {
        match self.slot {
            Some(i) => &self.day.entries[i],
            None => self.legacy.as_ref().unwrap(),
        }
    }

    fn defer_save(&mut self, delay: u64, cx: &mut Context<Self>) {
        self.timer = (delay > 0).then(|| {
            cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
                let _ = view.update(cx, |this, cx| {
                    // Cancelling marked text can leave the committed string unchanged.
                    // Ely emits no Changed event in that case, so retain the pending save.
                    if this.editor.read(cx).edits().1 {
                        this.defer_save(250, cx);
                    } else {
                        this.flush(cx);
                    }
                });
            })
        });
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> bool {
        if self.importing || self.pending_links.is_some() || self.editor.read(cx).edits().1 {
            cx.notify();
            return false;
        }
        let text = self.editor.read(cx).committed();
        let entry = match self.slot {
            Some(i) => &mut self.day.entries[i],
            None => self.legacy.as_mut().unwrap(),
        };
        self.error = None;
        self.waiting_to_save = false;
        if text != entry.body {
            match self.data.save_entry(entry, text) {
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    self.waiting_to_save = true;
                    self.defer_save(750, cx);
                    cx.notify();
                    return false;
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    self.error = Some("原文件已在外部更改或移除，当前修改尚未保存。".into());
                }
                Err(err) => self.error = Some(format!("未保存 · {err}")),
                Ok(()) if self.slot.is_some() && !self.marked.contains(&self.day.date) => {
                    self.marked.push(self.day.date);
                    self.changed_date(self.day.date, cx);
                }
                Ok(()) if self.slot.is_some() => self.changed_date(self.day.date, cx),
                Ok(()) => (),
            }
        }
        if self.error.is_none() {
            self.draft.clear(&self.data);
            self.timer = None;
        } else {
            self.checkpoint(cx);
        }
        cx.notify();
        self.error.is_none()
    }

    fn switch(&mut self, slot: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.reader_cache.clear();
        self.external = None;
        self.waiting_to_save = false;
        self.discard_confirm = false;
        self.timer = None;
        self.template_notice = None;
        self.panel = None;
        self.slot = slot;
        self.preview = false;
        self.editor = Self::field(&self.active().body, window, cx);
        self.editor_scroll = EditorScroll::default();
        self.check_external(cx);
        cx.notify();
    }

    fn select(&mut self, slot: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.slot == slot {
            self.restore_focus(window, cx);
        } else if self.flush(cx) {
            self.switch(slot, window, cx);
        }
    }

    fn go(&mut self, date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flush(cx) {
            return;
        }
        match self.read_day_with_drafts(date) {
            Ok(day) => {
                self.leave_list();
                self.notice = None;
                self.month = date.with_day(1).unwrap();
                self.day = day;
                self.refresh_marks();
                self.switch(Some(0), window, cx);
            }
            Err(e) => self.notice = Some(format!("无法打开 {date} · {e}")),
        }
        cx.notify();
    }

    fn capture(
        &mut self,
        book: &str,
        use_default: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flush(cx) {
            return;
        }
        self.leave_list();
        // Reuse a blank draft only in the requested notebook. Preserve staged tags.
        if let Some(index) = self
            .day
            .entries
            .iter()
            .position(|e| !e.daily && !e.is_saved() && e.classification.notebook == book)
        {
            self.day.entries.swap(1, index);
        } else {
            let mut entry = Entry::new(self.day.date, false);
            entry.classification.notebook = book.to_owned();
            self.day.entries.insert(1, entry);
        }
        self.switch(Some(1), window, cx);
        if use_default {
            self.apply_book_default(book, cx);
        }
    }

    fn rate(&mut self, mood: Option<u8>, cx: &mut Context<Self>) {
        if self.day.mood != mood {
            self.notice = self
                .data
                .save_mood(&mut self.day, mood)
                .err()
                .map(|e| format!("心情未保存 · {e}"));
            self.marked.retain(|d| *d != self.day.date);
            if self.data.has_record(self.day.date) {
                self.marked.push(self.day.date);
            }
            self.changed_date(self.day.date, cx);
            cx.notify();
        }
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(ely_core::Assets)
        .run(launch);
}

fn launch(cx: &mut App) {
    ely_core::init(cx).expect("Ely initialization failed");
    cx.bind_keys([
        KeyBinding::new("f12", QuickCapture, None),
        KeyBinding::new("ctrl-,", Preferences, None),
        KeyBinding::new("ctrl-shift-p", Properties, None),
        KeyBinding::new("ctrl-shift-r", ReviewJournal, None),
        KeyBinding::new("ctrl-shift-t", TaskBoard, None),
        KeyBinding::new("ctrl-shift-b", DataTools, None),
        KeyBinding::new("ctrl-shift-e", Split, None),
        KeyBinding::new("ctrl-shift-a", AttachFile, None),
        KeyBinding::new("f5", SubmitQuick, Some("QuickCapture")),
        KeyBinding::new("f1", ManageTemplates, None),
        KeyBinding::new("ctrl-shift-n", BlankCapture, None),
        KeyBinding::new("ctrl-d", Star, None),
        KeyBinding::new("f7", Star, None),
        KeyBinding::new("f8", Organize, None),
        KeyBinding::new("f5", ManageBooks, None),
        KeyBinding::new("ctrl-e", Preview, None),
        KeyBinding::new("f4", Preview, None),
        KeyBinding::new("f6", FocusMode, None),
        KeyBinding::new("escape", EscapeView, None),
        KeyBinding::new("ctrl-k", Find, None),
        KeyBinding::new("f3", Find, None),
        KeyBinding::new("ctrl-l", Browse, None),
        KeyBinding::new("f2", Capture, None),
        KeyBinding::new("f10", ChooseTemplate, None),
        KeyBinding::new("ctrl-n", Capture, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-t", Today, None),
    ]);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let bounds = Bounds::centered(None, size(px(1180.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(860.), px(520.))),
        titlebar: Some(TitlebarOptions {
            title: Some("ChronoFolio · 日有页".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let result = DataDir::beside_exe()
        .and_then(|data| Ok((open_day(&data, Local::now().date_naive())?, data)));
    cx.open_window(options,move |window,cx|{
        cx.activate(true);
        cx.new(|cx| Root(match result {
            Ok((day,data))=>Ok(cx.new(|cx| Journal::new(data,day,window,cx))),
            Err(error)=>Err(format!("无法打开程序旁的 data 目录或今日日志。请检查写入权限和文件格式，确认没有其他实例正在使用。\n{error}"))
        }))
    }).expect("Cannot open window");
}

struct Root(Result<Entity<Journal>, String>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match &self.0 {
            Ok(journal) => journal.clone().into_any_element(),
            Err(msg) => div()
                .p_8()
                .bg(rgb(0xffffff))
                .size_full()
                .text_color(rgb(0x973c28))
                .child(msg.clone())
                .into_any_element(),
        }
    }
}
