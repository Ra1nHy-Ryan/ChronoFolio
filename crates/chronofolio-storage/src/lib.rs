use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, TryLockError},
};

use chrono::{Local, NaiveDate, NaiveTime};
use tempfile::Builder;
use toml_edit::{DocumentMut, Item, value};
use uuid::Uuid;

mod attachments;
mod browse;
pub use attachments::Attachment;
mod recovery;
pub use recovery::{Checkpoint, Recovery};
mod export;
pub use export::{Export, ExportFormat};
mod backups;
pub use backups::Backup;
mod index;
pub use index::*;
mod metadata;
mod notebooks;
mod properties;
mod settings;
mod templates;
mod trash;
pub use browse::Summary;
pub use metadata::Classification;
pub use notebooks::{Notebook, Notebooks};
pub use properties::*;
pub use settings::{QuickTarget, Settings};
pub use templates::Template;
pub use trash::Trashed;

const DRAFT_FILE: &str = "draft.md";
const DAILY_FILE: &str = "daily.md";
const DAY_FILE: &str = "day.toml";

pub struct DataDir {
    path: PathBuf,
    _lock: fs::File,
    writes: Mutex<()>,
    index_lock: Mutex<()>,
    index_publish: std::sync::RwLock<()>,
    recovery_lock: Mutex<()>,
}

#[derive(Clone)]
pub struct Day {
    pub date: NaiveDate,
    pub entries: Vec<Entry>,
    pub mood: Option<u8>,
    pub unreadable: Vec<String>,
    disk: Option<String>,
}

#[derive(Clone)]
pub struct Entry {
    pub body: String,
    pub time: String,
    pub daily: bool,
    pub classification: Classification,
    date: NaiveDate,
    clock: NaiveTime,
    id: Uuid,
    filename: String,
    header: String,
    disk: Option<String>,
}

impl Entry {
    pub fn new(date: NaiveDate, daily: bool) -> Self {
        Self::at(date, Local::now().time(), daily)
    }

    /// Take one local timestamp so the date and filename agree across midnight.
    pub fn quick(now: chrono::NaiveDateTime) -> Self {
        Self::at(now.date(), now.time(), false)
    }

    fn at(date: NaiveDate, clock: NaiveTime, daily: bool) -> Self {
        Self::with_id(date, clock, daily, Uuid::new_v4())
    }

    fn with_id(date: NaiveDate, clock: NaiveTime, daily: bool, id: Uuid) -> Self {
        let filename = if daily {
            DAILY_FILE.to_owned()
        } else {
            format!("{}-{id}.md", clock.format("%H%M%S"))
        };
        Self {
            body: String::new(),
            time: clock.format("%H:%M").to_string(),
            daily,
            classification: Classification::default(),
            date,
            clock,
            id,
            filename,
            header: String::new(),
            disk: None,
        }
    }

    pub fn is_saved(&self) -> bool {
        self.disk.is_some()
    }

    pub fn name(&self) -> &str {
        &self.filename
    }

    pub fn date(&self) -> NaiveDate {
        self.date
    }

    pub fn display_order(&self, other: &Self) -> std::cmp::Ordering {
        other
            .daily
            .cmp(&self.daily)
            .then_with(|| other.clock.cmp(&self.clock))
            .then_with(|| self.filename.cmp(&other.filename))
    }

    fn from_file(
        date: NaiveDate,
        path: &Path,
        filename: String,
        daily: bool,
        disk: String,
    ) -> io::Result<Self> {
        let (header, metadata, body) =
            front_matter(&disk).ok_or_else(|| invalid_data(path, "missing YAML front matter"))?;
        let clock = entry_clock(metadata)
            .ok_or_else(|| invalid_data(path, "invalid or missing entry time"))?;
        let classification = metadata::read(path, metadata)?;
        Ok(Self {
            body: body.to_owned(),
            time: clock.format("%H:%M").to_string(),
            daily,
            classification,
            date,
            clock,
            id: Uuid::nil(),
            filename,
            header: header.to_owned(),
            disk: Some(disk),
        })
    }

    fn new_header(&self) -> String {
        let kind = if self.daily { "daily" } else { "standard" };
        let id = self.id;
        let date = self.date;
        let time = self.clock.format("%H:%M:%S");
        format!(
            "---\nid: \"{id}\"\nkind: {kind}\ndate: \"{date}\"\ntime: \"{time}\"\nnotebook: \"default\"\n---\n"
        )
    }
}

impl DataDir {
    fn write_guard(&self) -> io::Result<MutexGuard<'_, ()>> {
        // Foreground callers can retry without blocking behind a background copy.
        // Successful writers still hold the same mutex through baseline checks and publication.
        match self.writes.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::WouldBlock) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "工作区正在进行备份、导出或其他写入，请稍后重试。",
            )),
            Err(TryLockError::Poisoned(_)) => {
                Err(io::Error::other("工作区写入锁已失效，请重新打开应用。"))
            }
        }
    }

    /// Check each existing component, including Windows junctions, before using a managed path.
    fn check_path(&self, path: &Path) -> io::Result<()> {
        use std::path::Component;
        let parts = path
            .strip_prefix(&self.path)
            .map_err(|_| invalid_data(path, "路径超出数据目录"))?;
        // A user may have moved the workspace or replaced it with a junction since open.
        let root = fs::symlink_metadata(&self.path)?;
        if !root.is_dir() || is_link(&root) {
            return Err(invalid_data(&self.path, "数据目录必须是本地普通目录"));
        }
        let mut current = self.path.clone();
        for part in parts.components() {
            let Component::Normal(name) = part else {
                return Err(invalid_data(path, "无效的相对路径"));
            };
            current.push(name);
            match fs::symlink_metadata(&current) {
                Ok(meta) if is_link(&meta) => {
                    return Err(invalid_data(&current, "不支持链接或重解析点"));
                }
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Opens or creates the portable data directory next to the executable.
    pub fn beside_exe() -> io::Result<Self> {
        Self::for_exe(&env::current_exe()?)
    }

    fn for_exe(executable: &Path) -> io::Result<Self> {
        let parent = executable
            .parent()
            .ok_or_else(|| io::Error::other("executable has no parent directory"))?;
        let path = parent.join("data");
        fs::create_dir_all(&path)?;
        if is_link(&fs::symlink_metadata(&path)?)
            || fs::symlink_metadata(path.join("session.lock")).is_ok_and(|m| is_link(&m))
        {
            return Err(invalid_data(&path, "数据目录和会话锁必须是本地普通路径"));
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.join("session.lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        Ok(Self {
            path,
            _lock: lock,
            writes: Mutex::new(()),
            index_lock: Mutex::new(()),
            index_publish: std::sync::RwLock::new(()),
            recovery_lock: Mutex::new(()),
        })
    }

    /// Loads the saved draft, or returns an empty draft on first launch.
    pub fn load_draft(&self) -> io::Result<String> {
        self.check_path(&self.path.join(DRAFT_FILE))?;
        Ok(read_optional(&self.path.join(DRAFT_FILE))?.unwrap_or_default())
    }

    /// Replaces the saved draft after writing and syncing a file in the same directory.
    pub fn save_draft(&self, text: &str) -> io::Result<()> {
        let _write = self.write_guard()?;
        let path = self.path.join(DRAFT_FILE);
        self.check_path(&path)?;
        let disk = read_optional(&path)?;
        save_checked(&path, disk.as_deref(), text)
    }

    /// Loads a date without creating its directory.
    pub fn load_day(&self, date: NaiveDate) -> io::Result<Day> {
        let directory = self.day_path(date);
        let day_file = directory.join(DAY_FILE);
        self.check_path(&day_file)?;
        let mut unreadable = Vec::new();
        let metadata = read_optional(&day_file).and_then(|disk| {
            let doc = day_document(&day_file, disk.as_deref())?;
            Ok((disk, read_mood(&day_file, doc.get("mood"))?))
        });
        let (disk, mood) = metadata.unwrap_or_else(|_| {
            unreadable.push(DAY_FILE.to_owned());
            (None, None)
        });
        let mut entries = Vec::new();
        match fs::read_dir(&directory) {
            Ok(files) => {
                for file in files {
                    let file = file?;
                    let Ok(filename) = file.file_name().into_string() else {
                        continue;
                    };
                    let daily = filename == DAILY_FILE;
                    if !daily && !is_standard_filename(&filename) {
                        continue;
                    }
                    let path = file.path();
                    match self
                        .check_path(&path)
                        .and_then(|_| fs::read_to_string(&path))
                        .and_then(|text| {
                            Entry::from_file(date, &path, filename.clone(), daily, text)
                        }) {
                        Ok(entry) => entries.push(entry),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                        Err(_) => unreadable.push(filename),
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        entries.sort_by(Entry::display_order);
        Ok(Day {
            date,
            entries,
            mood,
            unreadable,
            disk,
        })
    }

    /// Saves the Markdown body and retains the original metadata of existing entries.
    pub fn save_entry(&self, entry: &mut Entry, body: &str) -> io::Result<()> {
        let _write = self.write_guard()?;
        let (path, mut header) = if entry.filename == DRAFT_FILE {
            (self.path.join(DRAFT_FILE), String::new())
        } else {
            let directory = self.day_path(entry.date);
            let path = directory.join(&entry.filename);
            self.check_path(&path)?;
            let header = if entry.header.is_empty() {
                metadata::rewrite(&path, &entry.new_header(), &entry.classification)?
            } else {
                entry.header.clone()
            };
            fs::create_dir_all(&directory)?;
            (path, header)
        };
        if !body.is_empty() && !header.is_empty() && !header.ends_with('\n') {
            header.push('\n');
        }
        let text = format!("{header}{body}");
        self.check_path(&path)?;
        save_checked(&path, entry.disk.as_deref(), &text)?;
        entry.header = header;
        entry.disk = Some(text);
        entry.body = body.to_owned();
        Ok(())
    }

    /// Probe a document on foreground activation without writing to disk.
    pub fn check_entry(&self, entry: &Entry) -> io::Result<()> {
        let path = if entry.name() == DRAFT_FILE {
            self.path.join(DRAFT_FILE)
        } else {
            self.day_path(entry.date()).join(entry.name())
        };
        self.check_path(&path)?;
        check_disk(&path, entry.disk.as_deref())
    }

    /// Updates classification immediately for saved entries and stages it for new entries.
    pub fn classify(&self, entry: &mut Entry, value: Classification) -> io::Result<()> {
        if entry.filename == DRAFT_FILE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "旧版草稿无需分类",
            ));
        }
        let path = self.day_path(entry.date).join(&entry.filename);
        self.check_path(&path)?;
        let Some(disk) = &entry.disk else {
            metadata::rewrite(&path, &entry.new_header(), &value)?;
            entry.classification = value;
            return Ok(());
        };
        let _write = self.write_guard()?;
        let (_, _, body) =
            front_matter(disk).ok_or_else(|| invalid_data(&path, "missing YAML front matter"))?;
        let header = metadata::rewrite(&path, &entry.header, &value)?;
        if header == entry.header {
            check_disk(&path, Some(disk))?;
        } else {
            let text = format!("{header}{body}");
            save_checked(&path, Some(disk), &text)?;
            entry.header = header;
            entry.disk = Some(text);
        }
        entry.classification = value;
        Ok(())
    }

    /// Saves the optional mood independently from the day's Markdown entries.
    pub fn save_mood(&self, day: &mut Day, mood: Option<u8>) -> io::Result<()> {
        if mood.is_some_and(|mood| !(1..=5).contains(&mood)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mood must be between 1 and 5",
            ));
        }
        let _write = self.write_guard()?;
        let directory = self.day_path(day.date);
        let path = directory.join(DAY_FILE);
        self.check_path(&path)?;
        if day.disk.is_none() && mood.is_none() {
            return check_disk(&path, None);
        }
        let mut document = day_document(&path, day.disk.as_deref())?;
        if let Some(mood) = mood {
            if let Some(existing) = document.get_mut("mood").and_then(Item::as_value_mut) {
                let decor = existing.decor().clone();
                *existing = toml_edit::Value::from(i64::from(mood));
                *existing.decor_mut() = decor;
            } else {
                document["mood"] = value(i64::from(mood));
            }
        } else {
            document.remove("mood");
        }
        fs::create_dir_all(directory)?;
        let text = document.to_string();
        save_checked(&path, day.disk.as_deref(), &text)?;
        day.disk = Some(text);
        day.mood = mood;
        Ok(())
    }

    /// Opens the P0 draft as an editable plain Markdown entry.
    pub fn legacy(&self) -> io::Result<Option<Entry>> {
        self.check_path(&self.path.join(DRAFT_FILE))?;
        let Some(disk) = read_optional(&self.path.join(DRAFT_FILE))? else {
            return Ok(None);
        };
        let mut entry = Entry::new(Local::now().date_naive(), false);
        entry.filename = DRAFT_FILE.to_owned();
        entry.body = disk.clone();
        entry.disk = Some(disk);
        Ok(Some(entry))
    }

    fn day_path(&self, date: NaiveDate) -> PathBuf {
        self.path
            .join("entries")
            .join(date.format("%Y").to_string())
            .join(date.format("%m").to_string())
            .join(date.format("%d").to_string())
    }

    /// Calendar hint only. Avoid reading Markdown bodies when paging months.
    pub fn has_record(&self, date: NaiveDate) -> bool {
        let path = self.day_path(date);
        if self.check_path(&path).is_err() {
            return false;
        }
        fs::read_dir(&path).is_ok_and(|files| {
            files.flatten().any(|item| {
                if !fs::symlink_metadata(item.path())
                    .is_ok_and(|meta| meta.is_file() && !is_link(&meta))
                {
                    return false;
                }
                let name = item.file_name();
                let name = name.to_string_lossy();
                name == DAILY_FILE
                    || is_standard_filename(&name)
                    || (name == DAY_FILE
                        && fs::read_to_string(item.path()).is_ok_and(|s| {
                            day_document(&item.path(), Some(&s)).is_ok_and(|doc| {
                                read_mood(&item.path(), doc.get("mood"))
                                    .is_ok_and(|mood| mood.is_some())
                                    || property_table(&doc).is_some()
                            })
                        }))
            })
        })
    }
}

fn property_table(doc: &DocumentMut) -> Option<&Item> {
    doc.get("properties")
        .filter(|item| item.as_table_like().is_some_and(|table| !table.is_empty()))
}

fn is_standard_filename(filename: &str) -> bool {
    let Some((time, id)) = filename.strip_suffix(".md").and_then(|s| s.split_once('-')) else {
        return false;
    };
    time.len() == 6 && time.bytes().all(|byte| byte.is_ascii_digit()) && Uuid::parse_str(id).is_ok()
}

fn entry_clock(metadata: &str) -> Option<NaiveTime> {
    let time = metadata
        .lines()
        .find_map(|line| line.strip_prefix("time:"))?
        .split('#')
        .next()?
        .trim()
        .trim_matches(['"', '\'']);
    NaiveTime::parse_from_str(time, "%H:%M:%S")
        .or_else(|_| NaiveTime::parse_from_str(time, "%H:%M"))
        .ok()
}

fn front_matter(text: &str) -> Option<(&str, &str, &str)> {
    let mut lines = text.split_inclusive('\n');
    let opening = lines.next()?;
    if !matches!(
        opening.strip_prefix('\u{feff}').unwrap_or(opening),
        "---\n" | "---\r\n"
    ) {
        return None;
    }
    let mut start = opening.len();
    for line in lines {
        let end = start + line.len();
        if matches!(line, "---\n" | "---\r\n" | "---") {
            return Some((&text[..end], &text[opening.len()..start], &text[end..]));
        }
        start = end;
    }
    None
}

fn invalid_data(path: &Path, reason: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{}: {reason}", path.display()),
    )
}

fn day_document(path: &Path, disk: Option<&str>) -> io::Result<DocumentMut> {
    disk.unwrap_or_default()
        .parse()
        .map_err(|error| invalid_data(path, error))
}

fn read_mood(path: &Path, mood: Option<&Item>) -> io::Result<Option<u8>> {
    mood.map(|item| {
        item.as_integer()
            .filter(|mood| (1..=5).contains(mood))
            .and_then(|mood| u8::try_from(mood).ok())
            .ok_or_else(|| invalid_data(path, "mood must be an integer between 1 and 5"))
    })
    .transpose()
}

fn managed_directory(path: &Path) -> io::Result<Option<fs::ReadDir>> {
    let contents = fs::symlink_metadata(path).and_then(|metadata| {
        if metadata.is_dir() && !is_link(&metadata) {
            fs::read_dir(path).map(Some)
        } else {
            Ok(None)
        }
    });
    match contents {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result,
    }
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        // Windows junctions also carry FILE_ATTRIBUTE_REPARSE_POINT.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn check_disk(path: &Path, baseline: Option<&str>) -> io::Result<()> {
    if read_optional(path)?.as_deref() != baseline {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("磁盘文件已改变，请先复制未保存的内容。{}", path.display()),
        ));
    }
    Ok(())
}

fn save_checked(path: &Path, baseline: Option<&str>, text: &str) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("file has no parent directory"))?;
    let mut temp = Builder::new()
        .prefix(".chronofolio-")
        .suffix(".tmp")
        .tempfile_in(directory)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    let temp_path = temp.into_temp_path();
    check_disk(path, baseline)?;
    let saved = if baseline.is_some() {
        temp_path.persist(path)
    } else {
        temp_path.persist_noclobber(path)
    };
    saved.map_err(|error| error.error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save_while_writer_is_busy(data: &DataDir, entry: &mut Entry, text: &str) -> io::Result<()> {
        let writer = data.writes.lock().unwrap();
        let result = std::thread::scope(|scope| {
            let (sent, received) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let _ = sent.send(data.save_entry(entry, text));
            });
            let result = received.recv_timeout(std::time::Duration::from_secs(5));
            drop(writer);
            result
        });
        result.expect("foreground save must return while the other writer holds the lock")
    }

    #[test]
    fn only_real_day_values_create_calendar_marks() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = "2026-12-14".parse().unwrap();
        let dir = data.day_path(date);
        fs::create_dir_all(&dir)?;
        for (source, marked) in [
            ("# retained comment\n", false),
            ("[properties]\n# retained\n", false),
            ("[properties]\nsteps = 0\n", true),
            ("mood = 3\n", true),
            ("properties = { walked = false }\n", true),
        ] {
            fs::write(dir.join(DAY_FILE), source)?;
            assert_eq!(data.has_record(date), marked, "{source}");
        }
        Ok(())
    }

    #[test]
    fn busy_writer_leaves_new_entry_untouched_and_retry_saves_it() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = "2026-12-14".parse().unwrap();
        let mut entry = Entry::new(date, true);
        let draft = "未保存草稿 🍃\n";

        let error = save_while_writer_is_busy(&data, &mut entry, draft).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(!entry.is_saved());
        assert!(entry.body.is_empty());
        assert!(!data.day_path(date).exists());

        data.save_entry(&mut entry, draft)?;
        assert_eq!(data.load_day(date)?.entries[0].body, draft);
        Ok(())
    }

    #[test]
    fn retry_after_busy_writer_still_rejects_a_changed_disk_baseline() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = "2026-12-14".parse().unwrap();
        let mut entry = Entry::new(date, true);
        data.save_entry(&mut entry, "original")?;
        let path = data.day_path(date).join(DAILY_FILE);
        let baseline = fs::read_to_string(&path)?;
        assert_eq!(
            save_while_writer_is_busy(&data, &mut entry, "unsaved edit")
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(entry.disk.as_deref(), Some(baseline.as_str()));
        assert_eq!(fs::read_to_string(&path)?, baseline);

        let external = format!("{}external edit", entry.header);
        fs::write(&path, &external)?;
        assert_eq!(
            data.save_entry(&mut entry, "unsaved edit")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(entry.body, "original");
        assert_eq!(fs::read_to_string(&path)?, external);
        Ok(())
    }

    #[test]
    fn poisoned_writer_returns_a_non_retryable_error() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let poisoned = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _writer = data.writes.lock().unwrap();
                    panic!("poison fixture");
                })
                .join()
        });
        assert!(poisoned.is_err());
        let error = data.save_draft("unsaved").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert!(!data.path.join(DRAFT_FILE).exists());
        Ok(())
    }

    #[test]
    fn quick_capture_keeps_opening_timestamp_across_midnight() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let mut before = Entry::quick("2024-02-29T23:59:59".parse().unwrap());
        let mut after = Entry::quick("2024-03-01T00:00:00".parse().unwrap());
        data.save_entry(&mut after, "三月")?;
        data.save_entry(&mut before, "补记")?;
        for (day, prefix, body) in [
            ("2024-02-29", "235959-", "补记"),
            ("2024-03-01", "000000-", "三月"),
        ] {
            let records = data.load_day(day.parse().unwrap())?;
            assert_eq!(records.entries.len(), 1);
            let entry = &records.entries[0];
            assert!(!entry.daily);
            assert!(entry.name().starts_with(prefix));
            assert_eq!(entry.classification.notebook, "default");
            assert_eq!(entry.body, body);
        }
        Ok(())
    }

    #[test]
    fn damaged_files_do_not_hide_or_replace_valid_entries() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        assert!(!data.has_record(date));
        data.save_entry(&mut Entry::new(date, false), "保留的日志")?;
        assert!(data.has_record(date));
        let path = data.day_path(date);
        fs::write(path.join(DAILY_FILE), "损坏")?;
        fs::write(path.join(DAY_FILE), "mood = [")?;
        let mut day = data.load_day(date)?;
        assert_eq!(day.entries[0].body, "保留的日志");
        assert_eq!(day.unreadable.len(), 2);
        assert!(data.save_mood(&mut day, Some(4)).is_err());
        assert!(
            data.save_entry(&mut Entry::new(date, true), "错误覆盖")
                .is_err()
        );
        assert_eq!(fs::read_to_string(path.join(DAILY_FILE))?, "损坏");
        assert_eq!(fs::read_to_string(path.join(DAY_FILE))?, "mood = [");
        Ok(())
    }

    #[test]
    fn draft_roundtrip() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let executable = root.path().join("ChronoFolio.exe");
        let data = DataDir::for_exe(&executable)?;
        assert_eq!(data.path, root.path().join("data"));
        assert_eq!(data.load_draft()?, "");
        assert!(data.legacy()?.is_none());

        data.save_draft("# Draft 📝\r\nSecond line\r\n")?;
        let mut draft = data.legacy()?.expect("P0 draft exists");
        assert_eq!(draft.body, "# Draft 📝\r\nSecond line\r\n");
        data.save_entry(&mut draft, "Shorter edit")?;
        assert_eq!(data.load_draft()?, "Shorter edit");
        data.save_draft("")?;
        assert_eq!(data.load_draft()?, "");
        assert_eq!(fs::read_dir(&data.path)?.count(), 2);
        assert!(DataDir::for_exe(&executable).is_err());
        drop(data);
        DataDir::for_exe(&executable)?;
        Ok(())
    }

    #[test]
    fn day_roundtrip_preserves_metadata_and_has_one_daily_entry() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let executable = root.path().join("ChronoFolio.exe");
        let date = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let data = DataDir::for_exe(&executable)?;
        let mut day = data.load_day(date)?;
        assert!(day.entries.is_empty() && day.mood.is_none());
        assert!(!data.path.join("entries").exists());
        data.save_mood(&mut day, None)?;
        assert!(!data.path.join("entries").exists());

        data.save_mood(&mut day, Some(3))?;
        let directory = data.day_path(date);
        assert_eq!(directory, data.path.join("entries/2026/12/14"));
        assert_eq!(fs::read_dir(&directory)?.count(), 1);
        let day_file = directory.join(DAY_FILE);
        fs::write(
            &day_file,
            "mood = 3 # rating\n\n[properties]\nsleep = 7.5\n",
        )?;
        day = data.load_day(date)?;
        data.save_mood(&mut day, Some(4))?;
        assert_eq!(
            fs::read_to_string(&day_file)?,
            "mood = 4 # rating\n\n[properties]\nsleep = 7.5\n"
        );
        data.save_mood(&mut day, None)?;
        assert!(!fs::read_to_string(&day_file)?.contains("mood"));

        let mut daily = Entry::new(date, true);
        assert!(!daily.is_saved());
        data.save_entry(&mut daily, "# 日记 🌿\r\n\r\n---\r\n正文")?;
        assert!(daily.is_saved());
        let mut duplicate = Entry::new(date, true);
        assert_eq!(
            data.save_entry(&mut duplicate, "Duplicate")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(!duplicate.is_saved());
        let mut older = Entry::new(date, false);
        older.clock = NaiveTime::from_hms_opt(8, 5, 0).unwrap();
        data.save_entry(&mut older, "早上")?;
        let mut later = Entry::new(date, false);
        later.clock = NaiveTime::from_hms_opt(15, 22, 0).unwrap();
        data.save_entry(&mut later, "下午")?;
        assert_ne!(older.filename, later.filename);
        drop(data);

        let data = DataDir::for_exe(&executable)?;
        let reopened = data.load_day(date)?;
        assert_eq!(reopened.mood, None);
        assert_eq!(reopened.entries.len(), 3);
        assert!(reopened.entries[0].daily);
        assert_eq!(reopened.entries[0].body, "# 日记 🌿\r\n\r\n---\r\n正文");
        assert_eq!(reopened.entries[1].body, "下午");
        assert_eq!(reopened.entries[1].time, "15:22");
        assert_eq!(reopened.entries[2].body, "早上");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires PowerShell 7 and permission to create NTFS junctions"]
    fn windows_junctions_cannot_redirect_the_workspace() -> io::Result<()> {
        use std::{os::windows::process::CommandExt, process::Command};
        // Creating a directory junction on NTFS needs no symlink privilege. Both sides
        // of each junction live under this test's own temporary directory.
        let root = tempfile::tempdir()?;
        let mut data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let day = data.day_path(date);
        let outside = root.path().join("other");
        let other_exe = root.path().join("linked/ChronoFolio.exe");
        fs::create_dir(&outside)?;
        fs::create_dir(other_exe.parent().unwrap())?;
        fs::create_dir_all(day.parent().unwrap())?;
        let sentinel = outside.join(DAILY_FILE);
        fs::write(&sentinel, "---\ntime: '11:55'\n---\nprivate")?;
        let output = Command::new("pwsh")
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                concat!(
                    "$ErrorActionPreference = 'Stop'; ",
                    "foreach ($path in @($env:CF_DAY, $env:CF_TEMPLATES, $env:CF_ROOT)) { ",
                    "New-Item -ItemType Junction -Path $path -Target $env:CF_OUTSIDE | Out-Null }",
                ),
            ])
            .env("CF_DAY", &day)
            .env("CF_TEMPLATES", data.path.join("templates"))
            .env("CF_ROOT", root.path().join("linked/data"))
            .env("CF_OUTSIDE", &outside)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(DataDir::for_exe(&other_exe).is_err());
        assert!(data.load_day(date).is_err());
        assert!(!data.has_record(date));
        assert!(data.summaries()?.is_empty());
        assert!(data.templates()?.is_empty());
        assert!(data.save_template(None, "test", "blocked").is_err());
        assert!(
            data.save_entry(&mut Entry::new(date, false), "blocked")
                .is_err()
        );
        assert!(data.import_attachment(date, &sentinel).is_err());
        assert!(data.export(ExportFormat::Markdown, None).is_err());
        assert_eq!(
            data.create_backup().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(data.list_backups()?.is_empty());
        // Simulate a redirected root after acquiring the original session handle.
        data.path = root.path().join("linked/data");
        assert!(data.save_draft("blocked").is_err());
        assert!(data.save_template(None, "test", "blocked").is_err());
        assert_eq!(fs::read_dir(&outside)?.count(), 1);
        assert_eq!(
            fs::read_to_string(sentinel)?,
            "---\ntime: '11:55'\n---\nprivate"
        );
        Ok(())
    }

    #[test]
    fn editing_retains_unknown_front_matter_and_rejects_external_changes() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let directory = data.day_path(date);
        fs::create_dir_all(&directory)?;
        let path = directory.join(DAILY_FILE);
        let header = "---\r\ntime: '10:30:08' # local\r\ncustom: \"中文\"\r\n---\r\n";
        fs::write(&path, format!("{header}old"))?;
        let mut day = data.load_day(date)?;
        let entry = &mut day.entries[0];
        data.save_entry(entry, "updated")?;
        assert_eq!(fs::read_to_string(&path)?, format!("{header}updated"));

        let external = format!("{header}external edit");
        fs::write(&path, &external)?;
        assert_eq!(
            data.save_entry(entry, "unsaved draft").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(entry.body, "updated");
        assert_eq!(fs::read_to_string(&path)?, external);
        fs::remove_file(&path)?;
        assert!(data.save_entry(entry, "unsaved draft").is_err());
        assert!(!path.exists());

        let day_file = directory.join(DAY_FILE);
        data.save_mood(&mut day, Some(2))?;
        fs::write(&day_file, "mood = 1\n")?;
        assert_eq!(
            data.save_mood(&mut day, Some(5)).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(day.mood, Some(2));
        assert_eq!(fs::read_to_string(&day_file)?, "mood = 1\n");
        assert_eq!(fs::read_dir(&directory)?.count(), 1);
        Ok(())
    }
}
