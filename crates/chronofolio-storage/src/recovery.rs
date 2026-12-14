use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::MutexGuard,
};

use chrono::{DateTime, NaiveDate, NaiveTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Classification, DAILY_FILE, DRAFT_FILE, DataDir, Entry, invalid_data, is_link,
    is_standard_filename, save_checked,
};

const FORMAT_VERSION: u64 = 1;

/// Identifies the exact snapshot last written by a live editor.
#[derive(Clone)]
pub struct Checkpoint {
    id: Uuid,
    revision: String,
}

fn revision(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// A saved draft from a desktop editor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recovery {
    pub id: Uuid,
    pub date: NaiveDate,
    pub name: String,
    pub body: String,
    pub modified: String,
    clock: NaiveTime,
    classification: Classification,
    revision: String,
}

impl DataDir {
    /// Persist the current editor buffer outside the journal entries.
    pub fn checkpoint(
        &self,
        previous: Option<&Checkpoint>,
        entry: &Entry,
        body: &str,
    ) -> io::Result<Checkpoint> {
        let _guard = self.recovery_guard()?;
        let directory = self.recovery_directory()?;
        fs::create_dir_all(&directory)?;
        let mut id = previous.map_or_else(Uuid::new_v4, |item| item.id);
        let mut path = self.checkpoint_path(id)?;
        let mut baseline = read_checkpoint(&path)?;
        if let Some(disk) = &baseline {
            if let Some(last) = previous.filter(|last| last.revision == revision(disk)) {
                let current = parse_checkpoint(&path, id, disk)?;
                if current.date == entry.date
                    && current.name == entry.name()
                    && current.body == body
                    && current.classification == entry.classification
                {
                    return Ok(last.clone());
                }
            } else {
                // Preserve externally altered bytes and continue under a fresh identity.
                id = Uuid::new_v4();
                path = self.checkpoint_path(id)?;
                baseline = None;
            }
        }
        let text = serde_json::to_string(&json!({
            "version": FORMAT_VERSION,
            "id": id.to_string(),
            "date": entry.date.to_string(),
            "time": entry.clock.format("%H:%M:%S").to_string(),
            "name": entry.name(),
            "body": body,
            "modified": Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            "notebook": entry.classification.notebook,
            "tags": entry.classification.tags,
            "favorite": entry.classification.favorite,
        }))
        .map_err(io::Error::other)?;
        save_checked(&path, baseline.as_deref(), &text)?;
        Ok(Checkpoint {
            id,
            revision: revision(&text),
        })
    }

    /// Retire only the bytes written by this editor. Windows readers can hold a
    /// file without delete sharing. A durable digest then permits a later cleanup
    /// without offering a saved or intentionally discarded draft for recovery.
    pub fn clear_checkpoint(&self, saved: Checkpoint) -> io::Result<()> {
        let _guard = self.recovery_guard()?;
        let path = self.checkpoint_path(saved.id)?;
        match read_checkpoint(&path) {
            Ok(None) => return Ok(()),
            Ok(Some(text)) if revision(&text) != saved.revision => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "恢复快照已在外部改变，保留现有文件",
                ));
            }
            Ok(Some(_)) if fs::remove_file(&path).is_ok() => return Ok(()),
            _ => {}
        }
        let marker = path.with_extension("closed");
        self.check_path(&marker)?;
        save_checked(&marker, None, &saved.revision)
    }

    fn cleanup_closed(&self, path: &Path, item: &Recovery, warnings: &mut Vec<String>) -> bool {
        let marker = path.with_extension("closed");
        let digest = self
            .check_path(&marker)
            .and_then(|_| read_checkpoint(&marker));
        match digest {
            Ok(None) => return false,
            Ok(Some(value)) if value == item.revision => {}
            _ => {
                warnings.push(format!("恢复快照的清理标记不匹配，已保留 {}", item.name));
                return false;
            }
        }
        if self
            .remove_matching(path, item)
            .and_then(|_| fs::remove_file(marker))
            .is_err()
        {
            warnings.push("已关闭的草稿仍被占用，请释放占用后重新启动。".into());
        }
        true
    }

    /// List valid checkpoints, newest first.
    pub fn list_recovery(&self) -> io::Result<Vec<Recovery>> {
        self.list_recovery_with_warnings().map(|(items, _)| items)
    }

    /// List valid checkpoints and collect diagnostics for unreadable checkpoint files.
    pub fn list_recovery_with_warnings(&self) -> io::Result<(Vec<Recovery>, Vec<String>)> {
        let _guard = self.recovery_guard()?;
        let directory = self.recovery_directory()?;
        let files = match fs::read_dir(&directory) {
            Ok(files) => files,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((Vec::new(), Vec::new()));
            }
            Err(error) => return Err(error),
        };
        let mut items = Vec::new();
        let mut warnings = Vec::new();
        for file in files {
            let file = file?;
            let name = file.file_name();
            let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            let path = file.path();
            let result = Uuid::parse_str(stem)
                .ok()
                .filter(|id| id.to_string() == stem)
                .ok_or_else(|| invalid_data(&path, "恢复快照文件名无效"))
                .and_then(|id| {
                    self.check_path(&path)?;
                    read_checkpoint(&path)?
                        .map(|disk| parse_checkpoint(&path, id, &disk))
                        .transpose()
                });
            match result {
                Ok(Some(item)) => {
                    if !self.cleanup_closed(&path, &item, &mut warnings) {
                        items.push(item);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    warnings.push(format!("无法读取恢复快照 {}：{error}", path.display()))
                }
            }
        }
        items.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.id.cmp(&b.id)));
        warnings.sort_unstable();
        Ok((items, warnings))
    }

    /// Recover an unchanged checkpoint as a new independent entry on its original date.
    pub fn recover_copy(&self, item: &Recovery) -> io::Result<Entry> {
        let _guard = self.recovery_guard()?;
        let path = self.checkpoint_path(item.id)?;
        let checkpoint = self.matching_checkpoint(&path, item)?;
        // Reuse the checkpoint's independent UUID and saved wall clock. Retrying
        // after an interruption between publication and cleanup must be idempotent.
        let mut entry = Entry::with_id(checkpoint.date, checkpoint.clock, false, checkpoint.id);
        entry.classification = checkpoint.classification;
        if let Err(error) = self.save_entry(&mut entry, &checkpoint.body) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
            let saved = self.day_path(entry.date).join(entry.name());
            self.check_path(&saved)?;
            let header =
                super::metadata::rewrite(&saved, &entry.new_header(), &entry.classification)?;
            let disk = fs::read_to_string(&saved)?;
            if disk != format!("{header}{}", checkpoint.body) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "恢复副本所在的文件已改变，已保留现有文件与快照，请先核对。",
                ));
            }
            entry = Entry::from_file(entry.date, &saved, entry.filename, false, disk)?;
        }
        self.remove_matching(&path, item).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "已保存恢复副本 {}，无法清理快照，解除占用后可重试。{error}",
                    entry.name()
                ),
            )
        })?;
        Ok(entry)
    }

    /// Delete the exact checkpoint selected from the recovery list.
    pub fn discard_recovery(&self, item: &Recovery) -> io::Result<()> {
        let _guard = self.recovery_guard()?;
        let path = self.checkpoint_path(item.id)?;
        self.remove_matching(&path, item)
    }

    fn recovery_guard(&self) -> io::Result<MutexGuard<'_, ()>> {
        self.recovery_lock
            .lock()
            .map_err(|_| io::Error::other("恢复快照锁不可用"))
    }

    fn recovery_directory(&self) -> io::Result<PathBuf> {
        let path = self.path.join(".chronofolio").join("recovery");
        self.check_path(&path)?;
        Ok(path)
    }

    fn checkpoint_path(&self, id: Uuid) -> io::Result<PathBuf> {
        let path = self.recovery_directory()?.join(format!("{id}.json"));
        self.check_path(&path)?;
        Ok(path)
    }

    fn matching_checkpoint(&self, path: &Path, expected: &Recovery) -> io::Result<Recovery> {
        self.check_path(path)?;
        let disk = read_checkpoint(path)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "恢复快照已不存在"))?;
        let current = parse_checkpoint(path, expected.id, &disk)?;
        if current.revision == expected.revision {
            Ok(current)
        } else {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "恢复快照已改变，请刷新列表",
            ))
        }
    }

    fn remove_matching(&self, path: &Path, expected: &Recovery) -> io::Result<()> {
        self.matching_checkpoint(path, expected)?;
        fs::remove_file(path)
    }
}

fn read_checkpoint(path: &Path) -> io::Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {
            fs::read_to_string(path).map(Some)
        }
        Ok(_) => Err(invalid_data(path, "恢复快照必须是普通文件")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn parse_checkpoint(path: &Path, id: Uuid, disk: &str) -> io::Result<Recovery> {
    let document: Value = serde_json::from_str(disk).map_err(|error| invalid_data(path, error))?;
    if document["version"].as_u64() != Some(FORMAT_VERSION) {
        return Err(invalid_data(path, "恢复快照版本不兼容"));
    }
    if document["id"]
        .as_str()
        .and_then(|value| Uuid::parse_str(value).ok())
        != Some(id)
    {
        return Err(invalid_data(path, "恢复快照 ID 与文件名不符"));
    }
    let required_text = |key: &str| {
        document[key]
            .as_str()
            .ok_or_else(|| invalid_data(path, format!("无效的恢复快照字段 {key}")))
    };
    let date = required_text("date")?
        .parse::<NaiveDate>()
        .map_err(|error| invalid_data(path, error))?;
    let name = required_text("name")?;
    if !matches!(name, DAILY_FILE | DRAFT_FILE) && !is_standard_filename(name) {
        return Err(invalid_data(path, "恢复快照的来源文件名无效"));
    }
    let timestamp = DateTime::parse_from_rfc3339(required_text("modified")?)
        .map_err(|error| invalid_data(path, error))?
        .with_timezone(&Utc);
    let modified = timestamp.to_rfc3339_opts(SecondsFormat::Millis, true);
    let clock = match document.get("time") {
        Some(_) => NaiveTime::parse_from_str(required_text("time")?, "%H:%M:%S")
            .map_err(|error| invalid_data(path, error))?,
        // Snapshots written before the wall-clock field used only a UTC timestamp.
        None => timestamp.time(),
    };
    let tags = serde_json::from_value(document["tags"].clone())
        .map_err(|error| invalid_data(path, error))?;
    let favorite = document["favorite"]
        .as_bool()
        .ok_or_else(|| invalid_data(path, "无效的恢复快照字段 favorite"))?;
    Ok(Recovery {
        id,
        date,
        name: name.to_owned(),
        body: required_text("body")?.to_owned(),
        modified,
        clock,
        classification: Classification {
            notebook: required_text("notebook")?.to_owned(),
            tags,
            favorite,
        },
        revision: revision(disk),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> io::Result<(tempfile::TempDir, DataDir)> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        Ok((root, data))
    }

    #[test]
    fn checkpoints_survive_restart_and_recover_a_separate_entry() -> io::Result<()> {
        let (root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let mut entry = Entry::new(date, true);
        let classification = Classification {
            notebook: "research".into(),
            tags: vec!["实验".into()],
            favorite: true,
        };
        data.classify(&mut entry, classification.clone())?;
        data.save_entry(&mut entry, "original")?;
        let body = "\u{feff}实验 🍃\r\n- [ ] 步骤\r\n";
        let receipt = data.checkpoint(None, &entry, body)?;
        let first = data.list_recovery()?.pop().unwrap();
        let receipt = data.checkpoint(Some(&receipt), &entry, body)?;
        assert_eq!(
            data.list_recovery()?.as_slice(),
            std::slice::from_ref(&first)
        );
        drop(data);

        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let recovery = data.list_recovery()?.pop().unwrap();
        assert_eq!(recovery, first);
        assert_eq!(recovery.body, body);
        let copy = data.recover_copy(&recovery)?;
        assert_eq!(copy.date(), date);
        assert!(!copy.daily);
        assert_eq!(copy.body, body);
        assert_eq!(copy.classification, classification);
        assert_ne!(copy.name(), entry.name());
        assert!(data.list_recovery()?.is_empty());
        assert_eq!(data.load_day(date)?.entries[0].body, "original");
        data.clear_checkpoint(receipt)?;
        Ok(())
    }

    #[test]
    fn interrupted_recovery_reuses_the_exact_copy_and_protects_later_edits() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let mut entry = Entry::new(date, true);
        entry.classification.tags = vec!["保留".into()];
        let receipt = data.checkpoint(None, &entry, "待恢复\r\n")?;
        let path = data.checkpoint_path(receipt.id)?;
        let text = fs::read(&path)?;
        let item = data.list_recovery()?.pop().unwrap();
        let first = data.recover_copy(&item)?;
        // Same on-disk state as interruption before removing the checkpoint.
        fs::write(&path, &text)?;
        let mut second = data.recover_copy(&item)?;
        assert_eq!(first.name(), second.name());
        assert_eq!(second.body, "待恢复\r\n");
        assert_eq!(data.load_day(date)?.entries.len(), 1);
        assert!(data.list_recovery()?.is_empty());
        data.save_entry(&mut second, "新修改")?;
        fs::write(&path, &text)?;
        assert_eq!(
            data.recover_copy(&item).err().unwrap().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(data.load_day(date)?.entries[0].body, "新修改");
        assert_eq!(fs::read(path)?, text);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn retry_after_a_locked_checkpoint_does_not_duplicate_the_copy() -> io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let receipt = data.checkpoint(None, &Entry::new(date, false), "未保存的字")?;
        let item = data.list_recovery()?.pop().unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(data.checkpoint_path(receipt.id)?)?;
        assert!(data.recover_copy(&item).is_err());
        let first = data.load_day(date)?.entries.remove(0);
        drop(locked);
        let retry = data.recover_copy(&item)?;
        assert_eq!(retry.name(), first.name());
        assert_eq!(data.load_day(date)?.entries.len(), 1);
        assert!(data.list_recovery()?.is_empty());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn saved_or_discarded_drafts_locked_by_readers_are_retired_across_restarts() -> io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let (root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        for sharing in [1, 0] {
            let receipt = data.checkpoint(None, &Entry::new(date, true), "已处理")?;
            let path = data.checkpoint_path(receipt.id)?;
            let locked = fs::OpenOptions::new()
                .read(true)
                .share_mode(sharing)
                .open(&path)?;
            data.clear_checkpoint(receipt)?;
            assert!(path.with_extension("closed").is_file());
            assert!(data.list_recovery()?.is_empty());
            drop(locked);
        }
        drop(data);
        let reopened = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        assert!(reopened.list_recovery()?.is_empty());
        assert_eq!(fs::read_dir(reopened.recovery_directory()?)?.count(), 0);
        Ok(())
    }

    #[test]
    fn stale_editor_and_cleanup_markers_cannot_remove_changed_snapshots() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let entry = Entry::new("2026-12-13".parse().unwrap(), true);
        let first = data.checkpoint(None, &entry, "old")?;
        let path = data.checkpoint_path(first.id)?;
        let current = data.checkpoint(Some(&first), &entry, "new")?;
        assert_eq!(first.id, current.id);
        fs::write(path.with_extension("closed"), &first.revision)?;
        let fresh = data.checkpoint(Some(&first), &entry, "other editor")?;
        assert_ne!(fresh.id, first.id);
        assert!(data.clear_checkpoint(first).is_err());
        let (items, warnings) = data.list_recovery_with_warnings()?;
        assert_eq!(items.len(), 2);
        assert_eq!(warnings.len(), 1);
        assert!(items.iter().any(|item| item.body == "new"));
        assert!(items.iter().any(|item| item.body == "other editor"));
        assert!(path.exists());
        Ok(())
    }

    #[test]
    fn stale_selection_retains_the_new_checkpoint_and_empty_draft() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let entry = Entry::new(date, false);
        let receipt = data.checkpoint(None, &entry, "修改前")?;
        let first = data.list_recovery()?.pop().unwrap();
        data.checkpoint(Some(&receipt), &entry, "")?;
        assert!(data.recover_copy(&first).is_err());
        assert_eq!(
            data.discard_recovery(&first).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(!data.day_path(date).exists());
        let current = data.list_recovery()?.pop().unwrap();
        assert!(current.body.is_empty());
        let copy = data.recover_copy(&current)?;
        assert!(copy.body.is_empty());
        assert!(data.list_recovery()?.is_empty());
        Ok(())
    }

    #[test]
    fn failed_copy_and_invalid_recovery_files_are_preserved() -> io::Result<()> {
        let (_root, data) = fixture()?;
        let date = "2026-12-13".parse().unwrap();
        let entry = Entry::new(date, false);
        data.checkpoint(None, &entry, "recover me")?;
        let malformed = data.checkpoint_path(Uuid::new_v4())?;
        fs::write(&malformed, "invalid")?;
        let (items, warnings) = data.list_recovery_with_warnings()?;
        assert_eq!(items.len(), 1);
        assert_eq!(warnings.len(), 1);

        let entries = data.path.join("entries");
        fs::write(&entries, "blocks target directory creation")?;
        assert!(data.recover_copy(&items[0]).is_err());
        assert_eq!(data.list_recovery()?, items);
        assert_eq!(fs::read_to_string(&malformed)?, "invalid");
        data.discard_recovery(&items[0])?;
        assert!(data.list_recovery()?.is_empty());
        assert_eq!(fs::read_to_string(malformed)?, "invalid");
        Ok(())
    }
}
