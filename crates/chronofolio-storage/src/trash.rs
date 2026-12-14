use std::{
    fs, io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    DAILY_FILE, DataDir, Entry, check_disk, front_matter, invalid_data, is_link,
    is_standard_filename,
};

/// One recoverable copy of a saved entry, including its original date and filename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trashed {
    pub date: NaiveDate,
    pub name: String,
    pub title: String,
    pub removed_at: String,
    folder: String,
    digest: [u8; 32],
}

impl DataDir {
    pub fn trash_entry(&self, entry: &Entry) -> io::Result<Trashed> {
        let name = entry.name();
        let disk = entry
            .disk
            .as_deref()
            .filter(|_| entry_filename(name))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "只能移入回收站已保存的日志")
            })?;
        let _write = self.write_guard()?;
        let source = self.day_path(entry.date()).join(name);
        self.check_path(&source)?;
        check_regular(&source)?;
        check_disk(&source, Some(disk))?;

        let timestamp = Utc::now();
        let folder = format!("{}_{}", timestamp.timestamp_millis(), Uuid::new_v4());
        let directory = self.trash_day(entry.date()).join(&folder);
        let target = directory.join(name);
        self.check_path(&target)?;
        fs::create_dir_all(directory.parent().expect("trash item has a day directory"))?;
        fs::create_dir(&directory)?;

        let moved = self
            .check_path(&source)
            .and_then(|()| check_regular(&source))
            .and_then(|()| check_disk(&source, Some(disk)))
            .and_then(|()| self.check_path(&target))
            .and_then(|()| move_no_replace(&source, &target));
        if moved.is_err() {
            let _ = fs::remove_dir(&directory);
            moved?;
        }
        Ok(trash_item(
            entry.date(),
            name.to_owned(),
            folder,
            timestamp,
            disk.as_bytes(),
        ))
    }

    pub fn list_trash(&self) -> io::Result<Vec<Trashed>> {
        let _write = self.write_guard()?;
        let root = self.trash_root();
        self.check_path(&root)?;
        let mut days = vec![(String::new(), root)];
        // Mirror the three date components under entries/ so originals are recoverable by path.
        for separator in ["", "-", "-"] {
            let mut descendants = Vec::new();
            for (prefix, path) in days {
                for child in self.trash_directories(&path)? {
                    if let Ok(name) = child.file_name().into_string() {
                        descendants.push((format!("{prefix}{separator}{name}"), child.path()));
                    }
                }
            }
            days = descendants;
        }
        let mut items = Vec::new();
        for (date, day) in days {
            let Ok(date) = date.parse::<NaiveDate>() else {
                continue;
            };
            if day != self.trash_day(date) {
                continue;
            }
            for folder in self.trash_directories(&day)? {
                let Ok(folder_name) = folder.file_name().into_string() else {
                    continue;
                };
                let Some(timestamp) = trash_timestamp(&folder_name) else {
                    continue;
                };
                self.check_path(&folder.path())?;
                for file in fs::read_dir(folder.path())? {
                    let file = file?;
                    let Ok(name) = file.file_name().into_string() else {
                        continue;
                    };
                    if !entry_filename(&name) {
                        continue;
                    }
                    let path = file.path();
                    let metadata = fs::symlink_metadata(&path)?;
                    if !metadata.is_file() || is_link(&metadata) {
                        continue;
                    }
                    self.check_path(&path)?;
                    let disk = fs::read(&path)?;
                    items.push(trash_item(
                        date,
                        name,
                        folder_name.clone(),
                        timestamp,
                        &disk,
                    ));
                }
            }
        }
        items.sort_unstable_by(|left, right| {
            right
                .removed_at
                .cmp(&left.removed_at)
                .then_with(|| right.date.cmp(&left.date))
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.folder.cmp(&right.folder))
        });
        Ok(items)
    }

    pub fn restore_entry(&self, item: &Trashed) -> io::Result<()> {
        if !entry_filename(&item.name) || trash_timestamp(&item.folder).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "无效的回收站项目",
            ));
        }
        let _write = self.write_guard()?;
        let folder = self.trash_day(item.date).join(&item.folder);
        let source = folder.join(&item.name);
        let target_directory = self.day_path(item.date);
        let target = target_directory.join(&item.name);
        self.check_path(&source)?;
        check_regular(&source)?;
        self.check_path(&target)?;
        match fs::symlink_metadata(&target) {
            Ok(_) => return Err(occupied(&target)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        fs::create_dir_all(&target_directory)?;
        self.check_path(&source)?;
        self.check_path(&target)?;
        let actual: [u8; 32] = Sha256::digest(fs::read(&source)?).into();
        if actual != item.digest {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "回收站文件已更改，请刷新后重试",
            ));
        }
        move_no_replace(&source, &target).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                occupied(&target)
            } else {
                error
            }
        })?;
        let _ = fs::remove_dir(folder);
        Ok(())
    }

    fn trash_root(&self) -> PathBuf {
        self.path.join(".chronofolio").join("trash")
    }

    fn trash_day(&self, date: NaiveDate) -> PathBuf {
        self.trash_root()
            .join(date.format("%Y").to_string())
            .join(date.format("%m").to_string())
            .join(date.format("%d").to_string())
    }

    fn trash_directories(&self, path: &Path) -> io::Result<Vec<fs::DirEntry>> {
        self.check_path(path)?;
        let contents = match fs::read_dir(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut directories = Vec::new();
        for child in contents {
            let child = child?;
            let metadata = fs::symlink_metadata(child.path())?;
            if metadata.is_dir() && !is_link(&metadata) {
                directories.push(child);
            }
        }
        Ok(directories)
    }
}

fn entry_filename(name: &str) -> bool {
    name == DAILY_FILE || is_standard_filename(name)
}

fn trash_timestamp(folder: &str) -> Option<DateTime<Utc>> {
    let (millis, id) = folder.split_once('_')?;
    let uuid = Uuid::parse_str(id).ok()?;
    if uuid.to_string() != id {
        return None;
    }
    let millis = millis.parse::<i64>().ok()?;
    DateTime::from_timestamp_millis(millis)
}

fn trash_item(
    date: NaiveDate,
    name: String,
    folder: String,
    timestamp: DateTime<Utc>,
    disk: &[u8],
) -> Trashed {
    let body = std::str::from_utf8(disk)
        .ok()
        .and_then(front_matter)
        .map_or("", |(_, _, body)| body);
    Trashed {
        date,
        name,
        title: chronofolio_core::draft_title(body)
            .chars()
            .take(80)
            .collect(),
        removed_at: timestamp.to_rfc3339_opts(SecondsFormat::Millis, true),
        folder,
        digest: Sha256::digest(disk).into(),
    }
}

fn check_regular(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(invalid_data(path, "日志必须是普通文件"));
    }
    Ok(())
}

fn occupied(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("原位置已有文件，回收站副本仍保留。{}", path.display()),
    )
}

#[cfg(windows)]
fn move_no_replace(source: &Path, target: &Path) -> io::Result<()> {
    use std::{
        os::windows::ffi::OsStrExt,
        path::{Component, Prefix},
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(old: *const u16, new: *const u16, flags: u32) -> i32;
    }

    let wide = |path: &Path| -> io::Result<Vec<u16>> {
        let path = std::path::absolute(path)?;
        let units = path.as_os_str().encode_wide();
        // Use extended Windows paths without resolving reparse points.
        let mut result: Vec<_> = match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(_) => r"\\?\".encode_utf16().chain(units).collect(),
                Prefix::UNC(_, _) => r"\\?\UNC\".encode_utf16().chain(units.skip(2)).collect(),
                _ => units.collect(),
            },
            _ => units.collect(),
        };
        result.push(0);
        Ok(result)
    };
    let source = wide(source)?;
    let target = wide(target)?;
    // SAFETY: Both vectors hold NUL-terminated Windows paths for the duration of the call.
    // Zero flags keep the move on the same volume and fail if the target already exists.
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DAY_FILE;

    fn fixture() -> io::Result<(tempfile::TempDir, DataDir, NaiveDate)> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        Ok((root, data, "2026-12-14".parse().unwrap()))
    }

    #[test]
    fn trash_and_restore_preserve_original_bytes_and_day_assets() -> io::Result<()> {
        let (root, data, date) = fixture()?;
        let day = data.day_path(date);
        fs::create_dir_all(day.join("assets"))?;
        let live = day.join(DAILY_FILE);
        let original =
            "---\r\ntime: '09:15'\r\n# 旧元数据\r\nnote: true\r\n---\r\n# 原日记\r\n正文 📝";
        fs::write(&live, original)?;
        fs::write(day.join(DAY_FILE), "mood = 4\n")?;
        fs::write(day.join("assets/chart.dat"), [12, 0, 128])?;
        let mut entry = data.load_day(date)?.entries.remove(0);
        entry.body = "仅在内存中的草稿".to_owned();
        let item = data.trash_entry(&entry)?;
        assert_eq!(item.date, date);
        assert_eq!(item.name, DAILY_FILE);
        assert_eq!(item.title, "原日记");
        assert_eq!(fs::read(day.join(DAY_FILE))?, b"mood = 4\n");
        assert_eq!(fs::read(day.join("assets/chart.dat"))?, [12, 0, 128]);
        assert!(!live.exists());
        let stored = data.trash_day(date).join(&item.folder).join(&item.name);
        assert_eq!(fs::read(&stored)?, original.as_bytes());
        drop(data);

        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        assert_eq!(data.list_trash()?, vec![item.clone()]);
        data.restore_entry(&item)?;
        assert_eq!(fs::read(&live)?, original.as_bytes());
        assert!(!stored.exists());
        assert!(data.list_trash()?.is_empty());
        Ok(())
    }

    #[test]
    fn trash_rejects_unsaved_legacy_and_externally_changed_entries() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut entry = Entry::new(date, false);
        assert_eq!(
            data.trash_entry(&entry).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        data.save_draft("legacy")?;
        assert_eq!(
            data.trash_entry(&data.legacy()?.unwrap())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        data.save_entry(&mut entry, "saved")?;
        let path = data.day_path(date).join(entry.name());
        let current = fs::read_to_string(&path)? + "\n手工补记";
        fs::write(&path, &current)?;
        assert_eq!(
            data.trash_entry(&entry).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path)?, current);
        assert!(!data.trash_root().exists());
        Ok(())
    }

    #[test]
    fn restore_preserves_colliding_and_changed_trash_copies() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let path = data.day_path(date).join(DAILY_FILE);
        let mut first = Entry::new(date, true);
        data.save_entry(&mut first, "first")?;
        let first = data.trash_entry(&first)?;
        let first_path = data.trash_day(date).join(&first.folder).join(DAILY_FILE);
        let mut next = Entry::new(date, true);
        data.save_entry(&mut next, "next")?;
        let current = fs::read(&path)?;
        assert_eq!(
            data.restore_entry(&first).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&path)?, current);
        let next = data.trash_entry(&next)?;
        assert_ne!(first.folder, next.folder);
        assert_eq!(data.list_trash()?.len(), 2);

        let mut external = fs::read(&first_path)?;
        external.extend([0xff, 0x80]);
        fs::write(&first_path, &external)?;
        assert_eq!(
            data.restore_entry(&first).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(!path.exists());
        let reloaded = data
            .list_trash()?
            .into_iter()
            .find(|item| item.folder == first.folder)
            .unwrap();
        data.restore_entry(&reloaded)?;
        assert_eq!(fs::read(&path)?, external);
        assert_eq!(data.list_trash()?, vec![next]);
        Ok(())
    }

    #[test]
    fn move_keeps_both_files_when_destination_exists() -> io::Result<()> {
        let (root, _data, _date) = fixture()?;
        let from = root.path().join("from");
        let to = root.path().join("to");
        fs::write(&from, b"source")?;
        fs::write(&to, b"destination")?;
        assert_eq!(
            move_no_replace(&from, &to).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&from)?, b"source");
        assert_eq!(fs::read(&to)?, b"destination");
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn linked_live_path_is_rejected_for_both_directions() -> io::Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as symlink_file;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file;

        let (root, data, date) = fixture()?;
        let mut entry = Entry::new(date, true);
        data.save_entry(&mut entry, "original")?;
        let item = data.trash_entry(&entry)?;
        let outside = root.path().join("outside.md");
        fs::write(&outside, b"outside")?;
        let live = data.day_path(date).join(DAILY_FILE);
        if let Err(error) = symlink_file(&outside, &live) {
            #[cfg(windows)]
            if error.raw_os_error() == Some(1314) || error.kind() == io::ErrorKind::PermissionDenied
            {
                eprintln!("Windows did not grant permission to create a test symlink");
                return Ok(());
            }
            return Err(error);
        }
        assert_eq!(
            data.restore_entry(&item).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            data.trash_entry(&entry).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(outside)?, b"outside");
        assert_eq!(data.list_trash()?, vec![item]);
        Ok(())
    }
}

#[cfg(not(windows))]
fn move_no_replace(source: &Path, target: &Path) -> io::Result<()> {
    let mut move_from = tempfile::TempPath::try_from_path(source)?;
    move_from.disable_cleanup(true);
    move_from
        .persist_noclobber(target)
        .map_err(|error| error.error)?;
    match fs::symlink_metadata(source) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::other("移动未完成，两个位置均保留文件")),
    }
}
