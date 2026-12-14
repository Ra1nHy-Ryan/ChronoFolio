use std::{fs, io, path::Path, path::PathBuf};

use chrono::{Datelike, NaiveDate};
use chronofolio_core::search::{fold, source_range};
use chronofolio_core::tasks::{self, Task};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, Transaction, params};
use sha2::{Digest, Sha256};
use tempfile::Builder;

use super::{
    Classification, DAY_FILE, DataDir, Entry, Summary,
    browse::{ManagedFile, by_recency, summarize},
    day_document, invalid_data, read_mood,
};

const INDEX_NAME: &str = "index.sqlite";
const APPLICATION_ID: i32 = 0x43464f4c;
// Version 3 switches the searchable projection to Unicode full case folding.
const SCHEMA_VERSION: i32 = 3;
const SCHEMA: &str = "
CREATE TABLE entries (
    date INTEGER NOT NULL, name TEXT NOT NULL, clock TEXT NOT NULL,
    daily INTEGER NOT NULL, title TEXT NOT NULL, excerpt TEXT NOT NULL,
    notebook TEXT NOT NULL, tags TEXT NOT NULL, favorite INTEGER NOT NULL,
    body TEXT NOT NULL, folded_body TEXT NOT NULL, digest BLOB NOT NULL,
    PRIMARY KEY (date, name)
);
CREATE INDEX entries_by_recency ON entries(date DESC, clock DESC, name);
CREATE TABLE tasks (
    date INTEGER NOT NULL, name TEXT NOT NULL, offset INTEGER NOT NULL,
    line INTEGER NOT NULL, label TEXT NOT NULL, done INTEGER NOT NULL, revision BLOB NOT NULL,
    PRIMARY KEY (date, name, offset),
    FOREIGN KEY (date, name) REFERENCES entries(date, name) ON DELETE CASCADE
);
CREATE TABLE days (
    date INTEGER PRIMARY KEY, mood INTEGER, properties TEXT, digest BLOB NOT NULL
);
CREATE TABLE warnings (date INTEGER NOT NULL, message TEXT NOT NULL);
CREATE INDEX warnings_by_date ON warnings(date);
";
const SUMMARY_FIELDS: &str =
    "date, name, substr(clock, 1, 5), daily, title, excerpt, notebook, tags, favorite";

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IndexSnapshot {
    pub summaries: Vec<Summary>,
    pub tasks: Vec<IndexedTask>,
    pub days: Vec<IndexedDay>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexedTask {
    pub date: NaiveDate,
    pub name: String,
    pub task: Task,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexedDay {
    pub date: NaiveDate,
    pub mood: Option<u8>,
    /// TOML source for the properties table, when present.
    pub properties: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SearchResults {
    pub matches: Vec<SearchMatch>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchMatch {
    pub summary: Summary,
    pub snippet: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexProgress {
    pub completed: usize,
    pub total: usize,
}

impl DataDir {
    /// Refresh the projection from source files. Read directly from source if SQLite is unavailable.
    pub fn refresh_index(&self) -> io::Result<IndexSnapshot> {
        self.refresh_index_with_progress(false, |_| true)
            .or_else(|error| self.raw_index_snapshot(index_warning(&error)))
    }

    /// Refresh selected dates, rebuilding the whole projection if the index is missing or damaged.
    pub fn refresh_index_dates(&self, dates: &[NaiveDate]) -> io::Result<IndexSnapshot> {
        if dates.is_empty() {
            return self.index_snapshot();
        }
        let mut dates = dates.to_vec();
        dates.sort_unstable();
        dates.dedup();
        self.refresh_index_selection(false, Some(&dates), |_| true)
            .or_else(|error| self.raw_index_snapshot(index_warning(&error)))
    }

    /// Build and atomically replace the disposable index.
    pub fn rebuild_index(&self) -> io::Result<IndexSnapshot> {
        self.refresh_index_with_progress(true, |_| true)
    }

    /// Refresh or rebuild, reporting managed files visited. Returning false cancels before commit.
    pub fn refresh_index_with_progress(
        &self,
        rebuild: bool,
        progress: impl FnMut(IndexProgress) -> bool,
    ) -> io::Result<IndexSnapshot> {
        self.refresh_index_selection(rebuild, None, progress)
    }

    fn refresh_index_selection(
        &self,
        rebuild: bool,
        dates: Option<&[NaiveDate]>,
        mut progress: impl FnMut(IndexProgress) -> bool,
    ) -> io::Result<IndexSnapshot> {
        let _guard = self.index_guard()?;
        let path = self.index_path(true)?;

        if !rebuild {
            match open_index(&path, OpenFlags::SQLITE_OPEN_READ_WRITE) {
                Ok(mut connection) => {
                    let files = match dates {
                        Some(dates) => self.managed_files_on(dates)?,
                        None => self.managed_files()?,
                    };
                    match self.update_index(&mut connection, &files, dates, &mut progress) {
                        Ok(snapshot) => return Ok(snapshot),
                        Err(error) if is_corrupt(&error) => {}
                        Err(error) => return Err(error),
                    }
                }
                Err(error) if can_rebuild(&error) => {}
                Err(error) => return Err(error),
            }
        }

        let files = self.managed_files()?;
        let directory = path.parent().expect("index has a managed parent");
        let staged = Builder::new()
            .prefix(".index-")
            .suffix(".sqlite")
            .tempfile_in(directory)?
            .into_temp_path();
        let snapshot = {
            let mut connection = db(Connection::open(&staged))?;
            db(connection.execute_batch(SCHEMA))?;
            db(connection.pragma_update(None, "application_id", APPLICATION_ID))?;
            db(connection.pragma_update(None, "user_version", SCHEMA_VERSION))?;
            self.update_index(&mut connection, &files, None, &mut progress)?
        };
        report_progress(&mut progress, files.len(), files.len())?;
        let _publish = self
            .index_publish
            .write()
            .map_err(|_| io::Error::other("索引发布锁不可用"))?;
        self.index_path(false)?;
        self.check_index_sidecars_before_replace(&path)?;
        staged.persist(&path).map_err(|error| error.error)?;
        Ok(snapshot)
    }

    /// Return the latest projection, using source files when the projection is unavailable.
    pub fn index_snapshot(&self) -> io::Result<IndexSnapshot> {
        self.read_index(read_snapshot)
            .or_else(|error| self.raw_index_snapshot(index_warning(&error)))
    }

    /// Match a literal substring of the full Markdown body, ignoring letter case.
    pub fn search_index(&self, query: &str) -> io::Result<SearchResults> {
        let query = fold(query);
        self.read_index(|connection| search(connection, &query))
            .or_else(|error| self.raw_search(&query, index_warning(&error)))
    }

    fn index_guard(&self) -> io::Result<std::sync::MutexGuard<'_, ()>> {
        self.index_lock
            .lock()
            .map_err(|_| io::Error::other("索引锁不可用"))
    }

    fn read_index<T>(&self, query: impl FnOnce(&Connection) -> io::Result<T>) -> io::Result<T> {
        let _publish = self
            .index_publish
            .read()
            .map_err(|_| io::Error::other("索引发布锁不可用"))?;
        let path = self.index_path(false)?;
        let mut connection = open_index(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let transaction = db(connection.transaction())?;
        let result = query(&transaction)?;
        db(transaction.commit())?;
        Ok(result)
    }

    fn index_path(&self, create: bool) -> io::Result<PathBuf> {
        let directory = self.path.join(".chronofolio");
        let path = directory.join(INDEX_NAME);
        self.check_path(&path)?;
        for name in [
            "index.sqlite-journal",
            "index.sqlite-wal",
            "index.sqlite-shm",
        ] {
            self.check_path(&directory.join(name))?;
        }
        if create {
            fs::create_dir_all(&directory)?;
            self.check_path(&path)?;
        }
        Ok(path)
    }

    fn check_index_sidecars_before_replace(&self, path: &Path) -> io::Result<()> {
        let directory = path.parent().expect("index has a managed parent");
        for name in [
            "index.sqlite-journal",
            "index.sqlite-wal",
            "index.sqlite-shm",
        ] {
            let sidecar = directory.join(name);
            match fs::symlink_metadata(&sidecar) {
                Ok(_) => return Err(invalid_data(&sidecar, "仍有 SQLite 辅助文件，无法替换索引")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn update_index(
        &self,
        connection: &mut Connection,
        files: &[ManagedFile],
        dates: Option<&[NaiveDate]>,
        progress: &mut impl FnMut(IndexProgress) -> bool,
    ) -> io::Result<IndexSnapshot> {
        report_progress(progress, 0, files.len())?;
        db(connection.pragma_update(None, "foreign_keys", true))?;
        let transaction = db(connection.transaction())?;
        db(transaction.execute_batch(
            "CREATE TEMP TABLE seen (date INTEGER, name TEXT, PRIMARY KEY (date, name));",
        ))?;
        clear_warnings(&transaction, dates)?;
        for (index, file) in files.iter().enumerate() {
            self.project_file(&transaction, file)?;
            if index + 1 < files.len() {
                report_progress(progress, index + 1, files.len())?;
            }
        }
        remove_missing_files(&transaction, dates)?;
        let snapshot = read_snapshot(&transaction)?;
        report_progress(progress, files.len(), files.len())?;
        db(transaction.commit())?;
        Ok(snapshot)
    }

    fn project_file(&self, transaction: &Transaction<'_>, file: &ManagedFile) -> io::Result<()> {
        let date = file.date.num_days_from_ce();
        let text = match self.read_managed_file(file) {
            Ok(text) => text,
            Err(error) => return record_file_error(transaction, file, &error),
        };
        let digest = Sha256::digest(text.as_bytes());
        let digest: &[u8] = digest.as_ref();
        let existing: Option<Vec<u8>> = if file.name == DAY_FILE {
            db(
                db(transaction.prepare_cached("SELECT digest FROM days WHERE date = ?1"))?
                    .query_row([date], |row| row.get(0))
                    .optional(),
            )?
        } else {
            db(db(transaction
                .prepare_cached("SELECT digest FROM entries WHERE date = ?1 AND name = ?2"))?
            .query_row(params![date, file.name], |row| row.get(0))
            .optional())?
        };
        if existing.as_deref() != Some(digest) {
            match parse_record(file, text) {
                Ok(SourceRecord::Entry(entry)) => insert_entry(transaction, &entry, digest)?,
                Ok(SourceRecord::Day(day)) => {
                    let mut statement = db(transaction.prepare_cached(
                        "INSERT OR REPLACE INTO days (date, mood, properties, digest)
                         VALUES (?1, ?2, ?3, ?4)",
                    ))?;
                    db(statement.execute(params![date, day.mood, day.properties, digest]))?;
                }
                Err(error) => return record_file_error(transaction, file, &error),
            }
        }
        let mut seen = db(transaction.prepare_cached("INSERT INTO seen VALUES (?1, ?2)"))?;
        db(seen.execute(params![date, file.name]))?;
        Ok(())
    }

    fn raw_index_snapshot(&self, warning: String) -> io::Result<IndexSnapshot> {
        let mut result = IndexSnapshot {
            warnings: vec![warning],
            ..IndexSnapshot::default()
        };
        let mut entries = Vec::new();
        self.read_source_records(&mut result.warnings, |record| match record {
            SourceRecord::Entry(entry) => {
                entries.push((summarize(&entry), entry.clock, tasks::extract(&entry.body)))
            }
            SourceRecord::Day(day) => result.days.push(day),
        })?;
        entries.sort_unstable_by(|(a, a_clock, _), (b, b_clock, _)| {
            by_recency(a, *a_clock, b, *b_clock)
        });
        result
            .days
            .sort_unstable_by_key(|day| std::cmp::Reverse(day.date));
        for (summary, _, tasks) in entries {
            result
                .tasks
                .extend(tasks.into_iter().map(|task| IndexedTask {
                    date: summary.date,
                    name: summary.name.clone(),
                    task,
                }));
            result.summaries.push(summary);
        }
        Ok(result)
    }

    fn raw_search(&self, query: &str, warning: String) -> io::Result<SearchResults> {
        let mut warnings = vec![warning];
        let mut matches = Vec::new();
        self.read_source_records(&mut warnings, |record| {
            if let SourceRecord::Entry(entry) = record
                && let Some(snippet) = snippet(&entry.body, query)
            {
                matches.push((
                    SearchMatch {
                        summary: summarize(&entry),
                        snippet,
                    },
                    entry.clock,
                ));
            }
        })?;
        matches.sort_unstable_by(|(a, a_clock), (b, b_clock)| {
            by_recency(&a.summary, *a_clock, &b.summary, *b_clock)
        });
        Ok(SearchResults {
            matches: matches.into_iter().map(|(found, _)| found).collect(),
            warnings,
        })
    }

    fn read_source_records(
        &self,
        warnings: &mut Vec<String>,
        mut visit: impl FnMut(SourceRecord),
    ) -> io::Result<()> {
        for file in self.managed_files()? {
            match self
                .read_managed_file(&file)
                .and_then(|text| parse_record(&file, text))
            {
                Ok(record) => visit(record),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => warnings.push(file_warning(&file, &error)),
            }
        }
        warnings.sort_unstable();
        Ok(())
    }
}

enum SourceRecord {
    Entry(Entry),
    Day(IndexedDay),
}

fn parse_record(file: &ManagedFile, text: String) -> io::Result<SourceRecord> {
    if file.name != DAY_FILE {
        return file.parse_entry(text).map(SourceRecord::Entry);
    }
    let doc = day_document(&file.path, Some(&text))?;
    let mood = read_mood(&file.path, doc.get("mood"))?;
    let properties = super::property_table(&doc).map(ToString::to_string);
    Ok(SourceRecord::Day(IndexedDay {
        date: file.date,
        mood,
        properties,
    }))
}

fn open_index(path: &Path, flags: OpenFlags) -> io::Result<Connection> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || super::is_link(&metadata) {
        return Err(invalid_data(path, "索引必须是普通文件"));
    }
    let connection = db(Connection::open_with_flags(path, flags))?;
    let application: i32 =
        db(connection.pragma_query_value(None, "application_id", |row| row.get(0)))?;
    let version: i32 = db(connection.pragma_query_value(None, "user_version", |row| row.get(0)))?;
    if application != APPLICATION_ID || version != SCHEMA_VERSION {
        return Err(invalid_data(path, "索引版本不兼容"));
    }
    Ok(connection)
}

fn db<T>(result: rusqlite::Result<T>) -> io::Result<T> {
    result.map_err(io::Error::other)
}

fn is_corrupt(error: &io::Error) -> bool {
    matches!(
        error
            .get_ref()
            .and_then(|source| source.downcast_ref::<rusqlite::Error>())
            .and_then(rusqlite::Error::sqlite_error_code),
        Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
    )
}

fn can_rebuild(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
    ) || is_corrupt(error)
}

fn index_warning(error: &io::Error) -> String {
    format!("索引不可用，已读取原始文件。{error}")
}

fn file_warning(file: &ManagedFile, error: &io::Error) -> String {
    format!("{}: {error}", file.path.display())
}

fn clear_warnings(transaction: &Transaction<'_>, dates: Option<&[NaiveDate]>) -> io::Result<()> {
    if let Some(dates) = dates {
        let mut clear = db(transaction.prepare("DELETE FROM warnings WHERE date = ?1"))?;
        for date in dates {
            db(clear.execute([date.num_days_from_ce()]))?;
        }
    } else {
        db(transaction.execute("DELETE FROM warnings", []))?;
    }
    Ok(())
}

fn remove_missing_files(
    transaction: &Transaction<'_>,
    dates: Option<&[NaiveDate]>,
) -> io::Result<()> {
    if let Some(dates) = dates {
        let mut entries = db(transaction.prepare(
            "DELETE FROM entries WHERE date = ?1
             AND NOT EXISTS (SELECT 1 FROM seen WHERE date = ?1 AND name = entries.name)",
        ))?;
        let mut days = db(transaction.prepare(
            "DELETE FROM days WHERE date = ?1
             AND NOT EXISTS (SELECT 1 FROM seen WHERE date = ?1 AND name = ?2)",
        ))?;
        for date in dates {
            let date = date.num_days_from_ce();
            db(entries.execute([date]))?;
            db(days.execute(params![date, DAY_FILE]))?;
        }
    } else {
        db(transaction.execute(
            "DELETE FROM entries WHERE (date, name) NOT IN (SELECT date, name FROM seen)",
            [],
        ))?;
        db(transaction.execute(
            "DELETE FROM days WHERE date NOT IN (SELECT date FROM seen WHERE name = ?1)",
            [DAY_FILE],
        ))?;
    }
    Ok(())
}

fn record_file_error(
    transaction: &Transaction<'_>,
    file: &ManagedFile,
    error: &io::Error,
) -> io::Result<()> {
    if error.kind() != io::ErrorKind::NotFound {
        let mut warnings = db(transaction.prepare_cached("INSERT INTO warnings VALUES (?1, ?2)"))?;
        db(warnings.execute(params![
            file.date.num_days_from_ce(),
            file_warning(file, error)
        ]))?;
    }
    Ok(())
}

fn report_progress(
    progress: &mut impl FnMut(IndexProgress) -> bool,
    completed: usize,
    total: usize,
) -> io::Result<()> {
    if progress(IndexProgress { completed, total }) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::Interrupted, "已取消索引更新"))
    }
}

fn insert_entry(transaction: &Transaction<'_>, entry: &Entry, digest: &[u8]) -> io::Result<()> {
    let summary = summarize(entry);
    let date = entry.date.num_days_from_ce();
    let clock = entry.clock.format("%H:%M:%S").to_string();
    let tags = serde_json::to_string(&summary.classification.tags).map_err(io::Error::other)?;
    let folded = fold(&entry.body);
    let mut entries = db(transaction.prepare_cached(
        "INSERT OR REPLACE INTO entries
           (date, name, clock, daily, title, excerpt, notebook, tags, favorite, body, folded_body, digest)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    ))?;
    db(entries.execute(params![
        date,
        summary.name,
        clock,
        summary.daily,
        summary.title,
        summary.excerpt,
        summary.classification.notebook,
        tags,
        summary.classification.favorite,
        entry.body,
        folded,
        digest,
    ]))?;
    let mut task_rows = db(transaction.prepare_cached(
        "INSERT INTO tasks (date, name, offset, line, label, done, revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    ))?;
    for task in tasks::extract(&entry.body) {
        db(task_rows.execute(params![
            date,
            summary.name,
            task.offset,
            task.line,
            task.label,
            task.done,
            &task.revision[..],
        ]))?;
    }
    Ok(())
}

fn read_snapshot(connection: &Connection) -> io::Result<IndexSnapshot> {
    let summaries = query_rows(
        connection,
        &format!("SELECT {SUMMARY_FIELDS} FROM entries ORDER BY date DESC, clock DESC, name"),
        [],
        summary_row,
    )?;
    let tasks = query_rows(
        connection,
        "SELECT tasks.date, tasks.name, tasks.offset, tasks.line, tasks.label, tasks.done, tasks.revision
         FROM tasks JOIN entries USING (date, name)
         ORDER BY entries.date DESC, entries.clock DESC, entries.name, tasks.offset",
        [],
        |row| {
            Ok(IndexedTask {
                date: row_date(row)?,
                name: row.get(1)?,
                task: Task {
                    offset: row.get(2)?,
                    line: row.get(3)?,
                    label: row.get(4)?,
                    done: row.get(5)?,
                    revision: row.get(6)?,
                },
            })
        },
    )?;
    let days = query_rows(
        connection,
        "SELECT date, mood, properties FROM days ORDER BY date DESC",
        [],
        |row| {
            Ok(IndexedDay {
                date: row_date(row)?,
                mood: row.get(1)?,
                properties: row.get(2)?,
            })
        },
    )?;
    Ok(IndexSnapshot {
        summaries,
        tasks,
        days,
        warnings: index_warnings(connection)?,
    })
}

fn search(connection: &Connection, query: &str) -> io::Result<SearchResults> {
    let matches = query_rows(
        connection,
        &format!(
            "SELECT {SUMMARY_FIELDS}, body,
                    instr(CAST(folded_body AS BLOB), CAST(?1 AS BLOB)) AS position
             FROM entries WHERE position > 0
             ORDER BY date DESC, clock DESC, name",
        ),
        [query],
        |row| {
            let body: String = row.get(9)?;
            let position: usize = row.get(10)?;
            let snippet = snippet_at(&body, position - 1, query.len());
            Ok(SearchMatch {
                summary: summary_row(row)?,
                snippet,
            })
        },
    )?;
    Ok(SearchResults {
        matches,
        warnings: index_warnings(connection)?,
    })
}

fn summary_row(row: &Row<'_>) -> rusqlite::Result<Summary> {
    let tags: String = row.get(7)?;
    let tags = serde_json::from_str(&tags).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(Summary {
        date: row_date(row)?,
        name: row.get(1)?,
        time: row.get(2)?,
        daily: row.get(3)?,
        title: row.get(4)?,
        excerpt: row.get(5)?,
        classification: Classification {
            notebook: row.get(6)?,
            tags,
            favorite: row.get(8)?,
        },
    })
}

fn row_date(row: &Row<'_>) -> rusqlite::Result<NaiveDate> {
    let day = row.get(0)?;
    NaiveDate::from_num_days_from_ce_opt(day)
        .ok_or_else(|| rusqlite::Error::IntegralValueOutOfRange(0, i64::from(day)))
}

fn index_warnings(connection: &Connection) -> io::Result<Vec<String>> {
    query_rows(
        connection,
        "SELECT message FROM warnings ORDER BY message",
        [],
        |row| row.get(0),
    )
}

fn query_rows<T>(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> io::Result<Vec<T>> {
    let mut statement = db(connection.prepare(sql))?;
    db(db(statement.query_map(params, map))?.collect())
}

fn snippet(body: &str, folded_query: &str) -> Option<String> {
    let folded = fold(body);
    let match_start = folded.find(folded_query)?;
    Some(snippet_at(body, match_start, folded_query.len()))
}

fn snippet_at(body: &str, match_start: usize, match_len: usize) -> String {
    let hit = source_range(body, match_start, match_len);
    // Keep the hit visible in a narrow result card, including when the context is CJK.
    let start = body[..hit.start]
        .char_indices()
        .rev()
        .nth(5)
        .map_or(0, |(offset, _)| offset);
    let end = body[hit.end..]
        .char_indices()
        .nth(36)
        .map_or(body.len(), |(offset, _)| hit.end + offset);
    let excerpt = body[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let left = if start == 0 { "" } else { "…" };
    let right = if end == body.len() { "" } else { "…" };
    format!("{left}{excerpt}{right}")
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    use super::*;
    use crate::DAILY_FILE;

    fn fixture() -> io::Result<(tempfile::TempDir, DataDir)> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        Ok((root, data))
    }

    #[test]
    fn folded_index_and_raw_fallback_have_the_same_unicode_highlights() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let mut entry = Entry::new("2026-12-14".parse().unwrap(), true);
        let body = format!("{} 湖岸 ΟΣΑ Straße 🍃", "İ星".repeat(500));
        data.save_entry(&mut entry, &body)?;
        for indexed in [false, true] {
            if indexed {
                data.refresh_index()?;
            }
            for query in ["ος", "ΟΣ", "STRASSE", "ss"] {
                let results = data.search_index(query)?;
                assert_eq!(results.matches.len(), 1);
                assert!(fold(&results.matches[0].snippet).contains(&fold(query)));
            }
        }
        Ok(())
    }

    #[test]
    fn projects_full_bodies_tasks_and_standalone_day_properties() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let older = "2026-12-12".parse().unwrap();
        let later = "2026-12-14".parse().unwrap();
        let daily = data.day_path(older);
        fs::create_dir_all(&daily)?;
        fs::write(
            daily.join(DAY_FILE),
            "mood = 4\n[properties]\nsleep = 7.5\nexercise = false\n",
        )?;
        let later_path = data.day_path(later);
        fs::create_dir_all(&later_path)?;
        fs::write(later_path.join(DAY_FILE), "[properties]\nexercise = true\n")?;

        let mut early = Entry::quick("2026-12-13T08:05:37".parse().unwrap());
        data.classify(
            &mut early,
            Classification {
                notebook: "research".into(),
                tags: vec!["甲".into(), "Café".into()],
                favorite: true,
            },
        )?;
        data.save_entry(
            &mut early,
            &format!("# 试验\n\n摘要\n\n{}\n🌿 中文关键词 | ÉTUDE | 100%_ | ' OR 1=1 --\n\n- [ ] 取样\r\n\n```md\n- [ ] 示例\n```\n", "铺垫".repeat(180)),
        )?;
        let mut late = Entry::quick("2026-12-13T08:05:51".parse().unwrap());
        data.save_entry(&mut late, "最近\n\n- [X] 中文结果\n")?;
        let invalid = data.day_path(date).join(DAILY_FILE);
        fs::write(&invalid, "不是前置数据")?;
        let unrelated = data.day_path(date).join("draft.md");
        fs::write(&unrelated, "略过 XYZ")?;

        let snapshot = data.refresh_index()?;
        assert_eq!(
            snapshot
                .summaries
                .iter()
                .map(|summary| summary.name.as_str())
                .collect::<Vec<_>>(),
            [late.name(), early.name()]
        );
        assert_eq!(snapshot.summaries[1].classification, early.classification);
        assert_eq!(snapshot.tasks.len(), 2);
        assert_eq!(snapshot.tasks[0].task.label, "中文结果");
        assert!(snapshot.tasks[0].task.done);
        let task = &snapshot.tasks[1].task;
        assert_eq!(task.label, "取样");
        assert_eq!(&early.body[task.offset..task.offset + 3], "[ ]");
        assert_eq!(snapshot.days.len(), 2);
        assert_eq!(snapshot.days[0].date, later);
        assert_eq!(snapshot.days[0].mood, None);
        assert_eq!(snapshot.days[1].mood, Some(4));
        assert!(
            snapshot.days[1]
                .properties
                .as_deref()
                .unwrap()
                .contains("sleep = 7.5")
        );
        assert_eq!(snapshot.warnings.len(), 1);
        assert!(snapshot.warnings[0].contains("daily.md"));
        assert_eq!(data.index_snapshot()?, snapshot);
        assert_eq!(data.refresh_index()?, snapshot);

        for query in ["中", "中文"] {
            let hits = data.search_index(query)?.matches;
            assert_eq!(hits.len(), 2);
            assert_eq!(hits[0].summary.name, late.name());
            assert!(hits[1].snippet.contains("中文关键词"));
        }
        for query in ["关键词", "étude", "%_", "' OR 1=1 --"] {
            let hits = data.search_index(query)?.matches;
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].summary.name, early.name());
            assert!(fold(&hits[0].snippet).contains(&fold(query)));
        }
        assert!(data.search_index("XYZ")?.matches.is_empty());
        Ok(())
    }

    #[test]
    fn refresh_replaces_edited_tasks_and_removes_deleted_sources() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let mut daily = Entry::new(date, true);
        data.save_entry(&mut daily, "# 标题\n- [ ] alpha\n- [ ] beta\n")?;
        let mut day = data.load_day(date)?;
        data.save_mood(&mut day, Some(2))?;
        let original = data.refresh_index()?;
        assert_eq!(original.tasks.len(), 2);
        assert_eq!(original.days[0].mood, Some(2));

        data.save_entry(&mut daily, "# 标题\n- [x] alpha\n")?;
        let edited = data.refresh_index()?;
        assert_eq!(edited.tasks.len(), 1);
        assert!(edited.tasks[0].task.done);
        assert_ne!(
            edited.tasks[0].task.revision,
            original.tasks[0].task.revision
        );
        assert!(data.search_index("beta")?.matches.is_empty());

        let path = data.day_path(date);
        fs::remove_file(path.join(DAILY_FILE))?;
        fs::remove_file(path.join(DAY_FILE))?;
        assert_eq!(data.refresh_index()?, IndexSnapshot::default());
        Ok(())
    }

    #[test]
    fn date_refresh_updates_only_selected_days_and_their_warnings() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let first: NaiveDate = "2026-12-13".parse().unwrap();
        let second: NaiveDate = "2026-12-14".parse().unwrap();
        let mut entry = Entry::new(second, true);
        data.save_entry(&mut Entry::new(first, true), "- [ ] first")?;
        data.save_entry(&mut entry, "- [ ] second")?;
        let first_path = data.day_path(first);
        let second_path = data.day_path(second);
        let broken = first_path.join("100000-00000000-0000-0000-0000-000000000000.md");
        fs::write(&broken, "invalid Markdown file")?;
        fs::write(first_path.join(DAY_FILE), "mood = 3")?;
        fs::write(second_path.join(DAY_FILE), "mood = [")?;

        let initial = data.refresh_index_dates(&[first])?;
        assert_eq!(initial.summaries.len(), 2);
        assert_eq!(initial.days.len(), 1);
        assert_eq!(initial.warnings.len(), 2);
        data.save_entry(&mut entry, "- [x] updated")?;
        fs::write(second_path.join(DAY_FILE), "mood = 4")?;
        fs::remove_file(first_path.join(DAILY_FILE))?;
        fs::remove_file(first_path.join(DAY_FILE))?;
        fs::remove_file(broken)?;
        fs::remove_dir(first_path)?;

        let partial = data.refresh_index_dates(&[first, first])?;
        assert_eq!(partial.summaries.len(), 1);
        assert_eq!(partial.tasks.len(), 1);
        assert_eq!(partial.tasks[0].task.label, "second");
        assert!(partial.days.is_empty());
        assert_eq!(partial.warnings.len(), 1);
        assert!(partial.warnings[0].contains(DAY_FILE));
        assert_eq!(data.refresh_index_dates(&[])?, partial);
        assert!(data.search_index("updated")?.matches.is_empty());

        let final_state = data.refresh_index_dates(&[second])?;
        assert_eq!(final_state.tasks[0].task.label, "updated");
        assert!(final_state.tasks[0].task.done);
        assert_eq!(final_state.days[0].mood, Some(4));
        assert!(final_state.warnings.is_empty());
        assert_eq!(data.search_index("updated")?.matches.len(), 1);
        Ok(())
    }

    #[test]
    fn recovers_missing_corrupt_and_incompatible_indexes_with_source_fallback() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        data.save_entry(&mut Entry::new(date, true), "# 中文\n\n- [ ] 咖啡 Café")?;
        let source = data.day_path(date).join(DAILY_FILE);
        let before = fs::read(&source)?;
        let path = data.index_path(false)?;

        assert!(!path.exists());
        let missing = data.index_snapshot()?;
        assert_eq!(missing.tasks.len(), 1);
        assert_eq!(missing.warnings.len(), 1);
        let missing_hits = data.search_index("CAFÉ")?;
        assert_eq!(missing_hits.matches.len(), 1);
        assert_eq!(missing_hits.warnings.len(), 1);
        assert!(!path.exists());

        let saved = data.refresh_index()?;
        assert_eq!(saved.tasks, missing.tasks);
        assert!(saved.warnings.is_empty());
        assert_eq!(data.search_index("CAFÉ")?.matches, missing_hits.matches);
        fs::write(&path, "this is not a database")?;
        assert_eq!(data.index_snapshot()?.warnings.len(), 1);
        assert_eq!(data.refresh_index_dates(&[date])?, saved);

        let connection = db(Connection::open(&path))?;
        db(connection.pragma_update(None, "user_version", SCHEMA_VERSION + 1))?;
        drop(connection);
        assert_eq!(data.search_index("CAFÉ")?.matches, missing_hits.matches);
        assert_eq!(data.rebuild_index()?, saved);
        assert_eq!(fs::read(source)?, before);
        Ok(())
    }

    #[test]
    fn cancellation_preserves_previous_index_for_refresh_and_rebuild() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let mut entry = Entry::new(date, true);
        data.save_entry(&mut entry, "old version")?;
        let previous = data.refresh_index()?;
        let path = data.index_path(false)?;
        let disk = fs::read(&path)?;
        data.save_entry(&mut entry, "new version")?;
        for rebuild in [false, true] {
            let mut last = 0;
            let error = data
                .refresh_index_with_progress(rebuild, |progress| {
                    assert!(progress.completed >= last);
                    last = progress.completed;
                    progress.completed < progress.total
                })
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Interrupted);
            assert_eq!(data.index_snapshot()?, previous);
            assert_eq!(fs::read(&path)?, disk);
            assert_eq!(fs::read_dir(path.parent().unwrap())?.count(), 1);
        }
        assert_eq!(data.refresh_index()?.summaries[0].title, "new version");
        Ok(())
    }

    #[test]
    fn overlapping_refreshes_publish_in_scan_order_while_source_can_save() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let mut entry = Entry::new(date, true);
        data.save_entry(&mut entry, "- [ ] initial")?;
        data.refresh_index()?;
        std::thread::scope(|scope| -> io::Result<()> {
            let (ready_tx, ready_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            let data = &data;
            let first = scope.spawn(move || {
                data.refresh_index_with_progress(false, |progress| {
                    progress.completed < progress.total
                        || (ready_tx.send(()).is_ok()
                            && release_rx.recv_timeout(Duration::from_secs(5)).is_ok())
                })
            });
            ready_rx
                .recv_timeout(Duration::from_secs(5))
                .map_err(io::Error::other)?;
            let (read_tx, read_rx) = mpsc::channel();
            scope.spawn(move || {
                let _ = read_tx.send(data.index_snapshot());
            });
            let committed = read_rx
                .recv_timeout(Duration::from_secs(3))
                .map_err(io::Error::other)??;
            assert_eq!(committed.tasks[0].task.label, "initial");
            let second = scope.spawn(|| data.refresh_index());
            data.save_entry(&mut entry, "- [x] updated")?;
            release_tx.send(()).map_err(io::Error::other)?;
            assert_eq!(first.join().unwrap()?.tasks[0].task.label, "initial");
            assert_eq!(second.join().unwrap()?.tasks[0].task.label, "updated");
            Ok(())
        })?;
        assert!(data.index_snapshot()?.tasks[0].task.done);
        Ok(())
    }

    #[test]
    #[ignore = "manual index benchmark"]
    fn index_benchmark() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let first_date: NaiveDate = "2025-01-01".parse().unwrap();
        let body = format!(
            "---\ntime: 10:00\n---\n# 日记\n{}\n- [ ] 候选任务\n",
            "记录节奏文字体积。".repeat(250)
        );
        for index in 0..500 {
            let date = first_date
                .checked_add_days(chrono::Days::new(index))
                .unwrap();
            let path = data.day_path(date);
            fs::create_dir_all(&path)?;
            fs::write(path.join(DAILY_FILE), &body)?;
        }
        let start = Instant::now();
        assert_eq!(data.rebuild_index()?.tasks.len(), 500);
        let rebuild = start.elapsed();
        let start = Instant::now();
        assert_eq!(data.refresh_index()?.summaries.len(), 500);
        let unchanged = start.elapsed();
        let updated = body.replace("候选任务", "完成任务");
        fs::write(data.day_path(first_date).join(DAILY_FILE), updated)?;
        let start = Instant::now();
        assert_eq!(data.refresh_index_dates(&[first_date])?.tasks.len(), 500);
        let single_date = start.elapsed();
        let start = Instant::now();
        assert_eq!(data.search_index("候")?.matches.len(), 499);
        let common_search = start.elapsed();
        let start = Instant::now();
        assert_eq!(data.search_index("完成")?.matches.len(), 1);
        eprintln!(
            "500 entries × {} bytes, rebuild {rebuild:?}, unchanged refresh {unchanged:?}, updated date {single_date:?}, 499-result search {common_search:?}, 1-result search {:?}",
            body.len(),
            start.elapsed()
        );
        Ok(())
    }
}
