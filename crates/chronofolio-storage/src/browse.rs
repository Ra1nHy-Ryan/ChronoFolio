use std::{fs, io, path::PathBuf};

use chrono::{Datelike, NaiveDate, NaiveTime};

use super::{
    Classification, DAILY_FILE, DAY_FILE, DataDir, Entry, invalid_data, is_link,
    is_standard_filename, managed_directory,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub date: NaiveDate,
    pub time: String,
    pub daily: bool,
    pub name: String,
    pub title: String,
    pub excerpt: String,
    pub classification: Classification,
}

pub(super) struct ManagedFile {
    pub date: NaiveDate,
    pub name: String,
    pub path: PathBuf,
}

impl ManagedFile {
    pub fn parse_entry(&self, text: String) -> io::Result<Entry> {
        Entry::from_file(
            self.date,
            &self.path,
            self.name.clone(),
            self.name == DAILY_FILE,
            text,
        )
    }
}

impl DataDir {
    /// Lists saved entries by descending date and time without changing any files.
    pub fn summaries(&self) -> io::Result<Vec<Summary>> {
        let mut summaries: Vec<_> = self
            .managed_files()?
            .into_iter()
            .filter(|file| file.name != DAY_FILE)
            .filter_map(|file| {
                let text = self.read_managed_file(&file).ok()?;
                let entry = file.parse_entry(text).ok()?;
                Some((summarize(&entry), entry.clock))
            })
            .collect();
        summaries
            .sort_unstable_by(|(a, a_clock), (b, b_clock)| by_recency(a, *a_clock, b, *b_clock));
        Ok(summaries.into_iter().map(|(summary, _)| summary).collect())
    }

    pub(super) fn managed_files(&self) -> io::Result<Vec<ManagedFile>> {
        self.check_path(&self.path)?;
        let Some(years) = managed_directory(&self.path.join("entries"))? else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for year in years {
            let year = year?;
            let Some((year, months)) =
                date_directory(&year, "%Y", |number| NaiveDate::from_ymd_opt(number, 1, 1))?
            else {
                continue;
            };
            for month in months {
                let month = month?;
                let Some((month, days)) = date_directory(&month, "%m", |number: u32| {
                    NaiveDate::from_ymd_opt(year.year(), number, 1)
                })?
                else {
                    continue;
                };
                for day in days {
                    let day = day?;
                    let Some((date, files)) = date_directory(&day, "%d", |number: u32| {
                        NaiveDate::from_ymd_opt(year.year(), month.month(), number)
                    })?
                    else {
                        continue;
                    };
                    append_managed_files(&mut found, date, files)?;
                }
            }
        }
        Ok(found)
    }

    pub(super) fn managed_files_on(&self, dates: &[NaiveDate]) -> io::Result<Vec<ManagedFile>> {
        let mut found = Vec::new();
        for &date in dates {
            let path = self.day_path(date);
            match self.check_path(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::InvalidData => continue,
                Err(error) => return Err(error),
            }
            if let Some(files) = managed_directory(&path)? {
                append_managed_files(&mut found, date, files)?;
            }
        }
        Ok(found)
    }

    pub(super) fn read_managed_file(&self, file: &ManagedFile) -> io::Result<String> {
        self.check_path(&file.path)?;
        let metadata = fs::symlink_metadata(&file.path)?;
        if !metadata.is_file() || is_link(&metadata) {
            return Err(invalid_data(&file.path, "记录必须是普通文件"));
        }
        fs::read_to_string(&file.path)
    }
}

fn append_managed_files(
    found: &mut Vec<ManagedFile>,
    date: NaiveDate,
    files: fs::ReadDir,
) -> io::Result<()> {
    for file in files {
        let file = file?;
        let Ok(name) = file.file_name().into_string() else {
            continue;
        };
        if matches!(name.as_str(), DAILY_FILE | DAY_FILE) || is_standard_filename(&name) {
            found.push(ManagedFile {
                date,
                name,
                path: file.path(),
            });
        }
    }
    Ok(())
}

pub(super) fn by_recency(
    a: &Summary,
    a_clock: NaiveTime,
    b: &Summary,
    b_clock: NaiveTime,
) -> std::cmp::Ordering {
    b.date
        .cmp(&a.date)
        .then_with(|| b_clock.cmp(&a_clock))
        .then_with(|| a.name.cmp(&b.name))
}

fn date_directory<T: std::str::FromStr>(
    item: &fs::DirEntry,
    format: &str,
    make_date: impl FnOnce(T) -> Option<NaiveDate>,
) -> io::Result<Option<(NaiveDate, fs::ReadDir)>> {
    let name = item.file_name();
    let Some(name) = name.to_str() else {
        return Ok(None);
    };
    let Some(date) = name.parse().ok().and_then(make_date) else {
        return Ok(None);
    };
    if date.format(format).to_string() != name {
        return Ok(None);
    }
    Ok(managed_directory(&item.path())?.map(|contents| (date, contents)))
}

pub(super) fn summarize(entry: &Entry) -> Summary {
    let mut lines = entry
        .body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let title = lines.next().unwrap_or_default();
    let content = title.trim_start_matches('#');
    let heading_level = title.len() - content.len();
    let title = if (1..=6).contains(&heading_level)
        && (content.is_empty() || content.starts_with([' ', '\t']))
    {
        let without_closing = content.trim_end_matches('#');
        if without_closing.ends_with([' ', '\t']) {
            without_closing.trim()
        } else {
            content.trim()
        }
    } else {
        title
    };
    Summary {
        date: entry.date,
        time: entry.time.clone(),
        daily: entry.daily,
        name: entry.filename.clone(),
        title: title.chars().take(80).collect(),
        excerpt: lines.next().unwrap_or_default().chars().take(160).collect(),
        classification: entry.classification.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DAY_FILE, Entry};

    #[test]
    fn summaries_use_managed_paths_and_sort_by_full_entry_time() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let entries = data.path.join("entries");
        assert!(data.summaries()?.is_empty());
        assert!(!entries.exists());

        let older = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let mut old_entry = Entry::new(older, false);
        data.save_entry(&mut old_entry, "#标签")?;
        data.save_draft("Draft only")?;

        let date = NaiveDate::from_ymd_opt(2027, 1, 2).unwrap();
        let path = data.day_path(date);
        fs::create_dir_all(&path)?;
        fs::write(path.join(DAY_FILE), "mood = 3")?;
        let standard = "230000-00000000-0000-0000-0000-000000000000.md";
        fs::write(
            path.join(standard),
            format!(
                "---\r\ntime: '10:30:07' # local\r\n---\r\n\r\n{}\r\n\r\n{}",
                "叶".repeat(81),
                "草".repeat(161)
            ),
        )?;
        fs::write(
            path.join(DAILY_FILE),
            "---\ntime: 10:30:08\n---\n\n## 日记 ###\n\n正文\n第二行",
        )?;
        fs::write(
            path.join("100000-00000000-0000-0000-0000-000000000000.md"),
            "damaged",
        )?;
        fs::write(path.join("notes.md"), "---\ntime: 10:00\n---\nunmanaged")?;
        for bad_path in ["2027/02/30", "2027/1/02", "2027/01/2", "2027/13/01"] {
            let bad = entries.join(bad_path);
            fs::create_dir_all(&bad)?;
            fs::write(bad.join(DAILY_FILE), "---\ntime: 10:00\n---\nunmanaged")?;
        }

        let summaries = data.summaries()?;
        assert_eq!(summaries.len(), 3);
        assert_eq!(
            summaries[0],
            Summary {
                date,
                time: "10:30".into(),
                daily: true,
                name: DAILY_FILE.into(),
                title: "日记".into(),
                excerpt: "正文".into(),
                classification: Classification::default(),
            }
        );
        assert_eq!(summaries[1].name, standard);
        assert_eq!(summaries[1].time, "10:30");
        assert_eq!(summaries[1].title, "叶".repeat(80));
        assert_eq!(summaries[1].excerpt, "草".repeat(160));
        assert_eq!(summaries[2].date, older);
        assert_eq!(summaries[2].name, old_entry.name());
        assert_eq!(summaries[2].title, "#标签");
        assert!(summaries[2].excerpt.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn summaries_skip_linked_directories_and_entries() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = NaiveDate::from_ymd_opt(2027, 1, 2).unwrap();
        let outside = root.path().join("outside");
        fs::create_dir(&outside)?;
        fs::write(outside.join(DAILY_FILE), "---\ntime: 10:00\n---\noutside")?;
        let managed = data.day_path(date);
        fs::create_dir_all(managed.parent().unwrap())?;
        symlink(&outside, &managed)?;
        assert!(data.summaries()?.is_empty());

        fs::remove_file(&managed)?;
        fs::create_dir(&managed)?;
        symlink(outside.join(DAILY_FILE), managed.join(DAILY_FILE))?;
        assert!(data.summaries()?.is_empty());
        Ok(())
    }
}
