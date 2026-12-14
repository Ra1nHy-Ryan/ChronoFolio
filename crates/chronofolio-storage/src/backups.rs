use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use chrono::{DateTime, Local};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::Builder;
use uuid::Uuid;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{DataDir, is_link};

const BACKUPS: &str = "backups";
const RESTORES: &str = "restores";
const MANIFEST: &str = "manifest.json";
const FORMAT_VERSION: u64 = 1;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;

/// A ZIP archive in this workspace's portable backup directory.
#[derive(Debug, Clone)]
pub struct Backup {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(PartialEq, Eq)]
pub(super) struct FileDigest {
    bytes: u64,
    sha256: String,
}

impl DataDir {
    pub fn list_backups(&self) -> io::Result<Vec<Backup>> {
        let directory = self.path.join(BACKUPS);
        self.check_path(&directory)?;
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut backups = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !is_archive_name(&name) {
                continue;
            }
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            if metadata.is_file() && !is_link(&metadata) {
                backups.push(Backup {
                    name,
                    path,
                    bytes: metadata.len(),
                });
            }
        }
        backups.sort_unstable_by(|left, right| right.name.cmp(&left.name));
        Ok(backups)
    }

    pub fn create_backup(&self) -> io::Result<Backup> {
        let _write = self.writes.lock().map_err(backup_lock_error)?;
        self.create_backup_at(Local::now())
    }

    /// Counts a verified manual or automatic backup from today toward the daily backup.
    /// The caller handles the opt-in setting.
    pub fn create_daily_backup(&self) -> io::Result<Option<Backup>> {
        let _write = self.writes.lock().map_err(backup_lock_error)?;
        let now = Local::now();
        let today = now.format("backup-%Y-%m-%d_").to_string();
        for backup in self.list_backups()? {
            if backup.name.starts_with(&today) {
                match self.verify_backup(&backup) {
                    Ok(()) => return Ok(None),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                        ) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        self.create_backup_at(now).map(Some)
    }

    pub fn verify_backup(&self, backup: &Backup) -> io::Result<()> {
        inspect_archive(&mut self.open_backup(backup)?, None)
    }

    /// Verifies while writing a fresh recovery copy and publishes its `data` folder on success.
    pub fn restore_backup(&self, backup: &Backup) -> io::Result<PathBuf> {
        let _write = self.writes.lock().map_err(backup_lock_error)?;
        let mut archive = self.open_backup(backup)?;
        let directory = self.managed_directory(RESTORES)?;
        let prefix = Local::now().format("restore-%Y-%m-%d_%H%M%S-").to_string();
        let restore = Builder::new().prefix(&prefix).tempdir_in(directory)?;
        let stage = restore.path().join(".pending");
        self.check_path(&stage)?;
        fs::create_dir(&stage)?;
        inspect_archive(&mut archive, Some((self, &stage)))?;

        let destination = restore.path().join("data");
        self.check_path(&stage)?;
        self.check_path(&destination)?;
        fs::rename(&stage, &destination)?;
        Ok(restore.keep().join("data"))
    }

    fn managed_directory(&self, name: &str) -> io::Result<PathBuf> {
        let directory = self.path.join(name);
        self.check_path(&directory)?;
        fs::create_dir_all(&directory)?;
        self.check_path(&directory)?;
        Ok(directory)
    }

    fn open_backup(&self, backup: &Backup) -> io::Result<File> {
        if !is_archive_name(&backup.name) {
            return Err(invalid_archive("无效的备份文件名"));
        }
        let path = self.path.join(BACKUPS).join(&backup.name);
        if path != backup.path {
            return Err(invalid_archive("备份文件必须位于本工作区的 backups 目录"));
        }
        self.check_path(&path)?;
        open_regular_file(&path)
    }

    fn create_backup_at(&self, now: DateTime<Local>) -> io::Result<Backup> {
        let directory = self.managed_directory(BACKUPS)?;
        let name = format!(
            "backup-{}-{}.zip",
            now.format("%Y-%m-%d_%H%M%S"),
            Uuid::new_v4().simple()
        );
        let path = directory.join(&name);
        let mut temp = Builder::new()
            .prefix(".chronofolio-backup-")
            .suffix(".tmp")
            .tempfile_in(directory)?;
        self.write_archive(temp.as_file_mut())?;
        temp.as_file().sync_all()?;
        inspect_archive(temp.as_file_mut(), None)?;
        let bytes = temp.as_file().metadata()?.len();
        self.check_path(&path)?;
        temp.into_temp_path()
            .persist_noclobber(&path)
            .map_err(|error| error.error)?;
        Ok(Backup { name, path, bytes })
    }

    fn write_archive(&self, destination: &mut File) -> io::Result<()> {
        let mut zip = ZipWriter::new(destination);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(true);
        let mut manifest = Vec::new();
        let mut directories = vec![String::new()];
        while let Some(relative_dir) = directories.pop() {
            let directory = self.path.join(&relative_dir);
            self.check_path(&directory)?;
            for entry in fs::read_dir(directory)? {
                let entry = entry?;
                let name = entry.file_name();
                let relative = name.to_str().map(|name| {
                    if relative_dir.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{relative_dir}/{name}")
                    }
                });
                // Staging files may disappear independently of the workspace write lock.
                if relative
                    .as_deref()
                    .is_some_and(|path| excluded(path) || staged_index(path))
                {
                    continue;
                }
                let metadata = fs::symlink_metadata(entry.path())?;
                if is_link(&metadata) || !(metadata.is_file() || metadata.is_dir()) {
                    return Err(invalid_archive(format!(
                        "备份中断，数据包含链接、联接点或非常规文件 {}",
                        relative.as_deref().unwrap_or("（路径无法显示）")
                    )));
                }
                let relative =
                    relative.ok_or_else(|| invalid_archive("数据文件名必须是有效的 Unicode"))?;
                if !valid_relative_path(&relative) {
                    return Err(invalid_archive(format!("数据路径无法安全备份 {relative}")));
                }
                if metadata.is_dir() {
                    directories.push(relative);
                    continue;
                }
                let path = self.path.join(&relative);
                self.check_path(&path)?;
                let mut source = open_regular_file(&path)?;
                let before = source.metadata()?;
                zip.start_file(format!("data/{relative}"), options)?;
                let digest = copy_hashed(&mut source, &mut zip)?;
                let after = source.metadata()?;
                if digest.bytes != before.len()
                    || after.len() != before.len()
                    || after.modified()? != before.modified()?
                {
                    return Err(invalid_archive(format!("备份时源文件已改变 {relative}")));
                }
                manifest.push(json!({
                    "path": relative,
                    "bytes": digest.bytes,
                    "sha256": digest.sha256,
                }));
            }
        }
        zip.start_file(MANIFEST, options)?;
        serde_json::to_writer(
            &mut zip,
            &json!({"version": FORMAT_VERSION, "files": manifest}),
        )?;
        zip.finish()?;
        Ok(())
    }
}

fn backup_lock_error<T>(_: std::sync::PoisonError<T>) -> io::Error {
    io::Error::other("data write lock poisoned")
}

fn invalid_archive(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(super) fn open_regular_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        // A replacement can publish a new file, but the opened version cannot
        // be edited in place while we stream it to the archive or a staged copy.
        const SHARE_READ_DELETE: u32 = 0x0001 | 0x0004;
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(SHARE_READ_DELETE);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(invalid_archive(format!("需要普通文件 {}", path.display())));
    }
    Ok(file)
}

fn is_archive_name(name: &str) -> bool {
    valid_component(name)
        && name
            .rsplit_once('.')
            .is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case("zip"))
}

fn valid_relative_path(path: &str) -> bool {
    path.split('/').all(valid_component)
}

pub(super) fn valid_component(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name.encode_utf16().count() > 255
        || name
            .chars()
            .any(|ch| ch <= '\u{1f}' || r#"<>:"/\|?*"#.contains(ch))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn excluded(relative: &str) -> bool {
    fn infrastructure(name: &str) -> bool {
        matches!(
            name,
            BACKUPS
                | RESTORES
                | "exports"
                | "cache"
                | "caches"
                | "index.sqlite"
                | "index.sqlite-wal"
                | "index.sqlite-shm"
                | "index.sqlite-journal"
        )
    }

    let normalized = relative.to_ascii_lowercase();
    let mut parts = normalized.split('/');
    let head = parts.next().unwrap_or("");
    head == "session.lock"
        || infrastructure(head)
        || (head == ".chronofolio" && parts.next().is_some_and(infrastructure))
        || normalized
            .split('/')
            .any(|part| part.starts_with(".chronofolio-") && part.ends_with(".tmp"))
}

fn staged_index(relative: &str) -> bool {
    let Some((parent, name)) = relative.split_once('/') else {
        return false;
    };
    if !parent.eq_ignore_ascii_case(".chronofolio") || name.contains('/') {
        return false;
    }
    let name = name.to_ascii_lowercase();
    name.strip_prefix(".index-")
        .and_then(|name| name.rsplit_once(".sqlite"))
        .is_some_and(|(stem, suffix)| {
            !stem.is_empty() && matches!(suffix, "" | "-wal" | "-shm" | "-journal")
        })
}

pub(super) fn copy_hashed(
    source: &mut impl Read,
    destination: &mut impl Write,
) -> io::Result<FileDigest> {
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buffer = [0; 32 * 1024];
    loop {
        let count = match source.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            return Ok(FileDigest {
                bytes,
                sha256: format!("{:x}", hash.finalize()),
            });
        }
        let chunk = &buffer[..count];
        destination.write_all(chunk)?;
        hash.update(chunk);
        bytes += count as u64;
    }
}

fn inspect_archive(file: &mut File, restore: Option<(&DataDir, &Path)>) -> io::Result<()> {
    let mut central = file.try_clone()?;
    let mut zip = ZipArchive::new(file)?;
    check_central_directory(&mut central, zip.central_directory_start(), zip.len())?;
    let files = read_manifest(&mut zip)?;
    if zip.len() != files.len() + 1 {
        return Err(invalid_archive("备份内容与清单中的文件数量不同"));
    }
    let directories = checked_directories(&files)?;
    if let Some((data, root)) = restore {
        for relative in directories {
            let directory = root.join(relative);
            data.check_path(&directory)?;
            fs::create_dir(directory)?;
        }
    }

    for (relative, expected) in files {
        let mut entry = zip.by_name(&format!("data/{relative}"))?;
        if !entry_is_regular(&entry) || entry.size() != expected.bytes {
            return Err(invalid_archive(format!(
                "备份文件类型或大小不匹配 {relative}"
            )));
        }
        let mut bounded = (&mut entry).take(expected.bytes.saturating_add(1));
        // Archives created before the staging exclusion can contain an interrupted index rebuild.
        // Verify those bytes for archive integrity, but do not install that disposable data.
        let actual = if let Some((data, root)) = restore.filter(|_| !staged_index(&relative)) {
            let path = root.join(&relative);
            data.check_path(&path)?;
            let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
            let digest = copy_hashed(&mut bounded, &mut output)?;
            output.sync_all()?;
            digest
        } else {
            copy_hashed(&mut bounded, &mut io::sink())?
        };
        if actual != expected {
            return Err(invalid_archive(format!("备份校验和不匹配 {relative}")));
        }
    }
    Ok(())
}

fn entry_is_regular<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> bool {
    entry.name_raw() == entry.name().as_bytes()
        && entry.is_file()
        && !entry.encrypted()
        && entry
            .unix_mode()
            .is_none_or(|mode| matches!(mode & 0o170000, 0 | 0o100000))
}

fn read_manifest<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
) -> io::Result<BTreeMap<String, FileDigest>> {
    let mut manifest = zip.by_name(MANIFEST)?;
    if !entry_is_regular(&manifest) || manifest.size() > MAX_MANIFEST_BYTES {
        return Err(invalid_archive("无效的备份清单"));
    }
    let mut encoded = Vec::new();
    (&mut manifest)
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut encoded)?;
    if encoded.len() as u64 != manifest.size() {
        return Err(invalid_archive("备份清单大小不匹配"));
    }
    let document: Value = serde_json::from_slice(&encoded)
        .map_err(|error| invalid_archive(format!("无效的备份清单 {error}")))?;
    if document["version"].as_u64() != Some(FORMAT_VERSION) {
        return Err(invalid_archive("不支持的备份格式"));
    }
    let entries = document["files"]
        .as_array()
        .ok_or_else(|| invalid_archive("备份清单缺少文件列表"))?;
    let mut files = BTreeMap::new();
    for entry in entries {
        let relative = entry["path"]
            .as_str()
            .filter(|name| valid_relative_path(name) && !excluded(name))
            .ok_or_else(|| invalid_archive("备份清单包含不安全的路径"))?;
        let bytes = entry["bytes"]
            .as_u64()
            .ok_or_else(|| invalid_archive("无效的文件大小"))?;
        let sha256 = entry["sha256"]
            .as_str()
            .filter(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
            .ok_or_else(|| invalid_archive("无效的 SHA-256 校验和"))?;
        if files
            .insert(
                relative.to_owned(),
                FileDigest {
                    bytes,
                    sha256: sha256.to_owned(),
                },
            )
            .is_some()
        {
            return Err(invalid_archive(format!("备份清单包含重复路径 {relative}")));
        }
    }
    Ok(files)
}

fn checked_directories(files: &BTreeMap<String, FileDigest>) -> io::Result<BTreeSet<&str>> {
    let mut paths = HashMap::new();
    let mut directories = BTreeSet::new();
    for relative in files.keys() {
        for end in relative
            .match_indices('/')
            .map(|(end, _)| end)
            .chain([relative.len()])
        {
            let name = &relative[..end];
            let is_directory = end != relative.len();
            if let Some(previous) = paths.insert(name.to_uppercase(), (name, is_directory))
                && !(is_directory && previous == (name, true))
            {
                return Err(invalid_archive(format!("备份中存在冲突路径 {name}")));
            }
            if is_directory {
                directories.insert(name);
            }
        }
    }
    Ok(directories)
}

fn check_central_directory(file: &mut File, start: u64, unique_entries: usize) -> io::Result<()> {
    // zip indexes entries by name and hides exact duplicates. Check that the physical central
    // directory ends after the same number of entries. The fixed ZIP header is 46 bytes.
    file.seek(SeekFrom::Start(start))?;
    for _ in 0..unique_entries {
        let mut header = [0; 46];
        file.read_exact(&mut header)?;
        if header[..4] != *b"PK\x01\x02" || header[39] & 0x04 != 0 {
            return Err(invalid_archive("备份 ZIP 目录无效或包含重解析属性"));
        }
        let trailing = [28, 30, 32].into_iter().fold(0_i64, |sum, offset| {
            sum + i64::from(u16::from_le_bytes([header[offset], header[offset + 1]]))
        });
        file.seek(SeekFrom::Current(trailing))?;
    }
    let mut end = [0; 4];
    file.read_exact(&mut end)?;
    if !matches!(&end, b"PK\x05\x06" | b"PK\x06\x06") {
        return Err(invalid_archive("备份 ZIP 目录包含重复路径或额外记录"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn backup_requires_a_stable_source_and_retry_recovers_complete_bytes() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let draft = data.path.join("draft.md");
        let mut write = File::create(&draft)?;
        write.write_all(&[b'a'; 65536])?;
        assert!(data.create_backup().is_err());
        assert!(data.list_backups()?.is_empty());
        write.write_all("最后一页".as_bytes())?;
        drop(write);
        let read = open_regular_file(&draft)?;
        assert!(OpenOptions::new().write(true).open(&draft).is_err());
        drop(read);
        let backup = data.create_backup()?;
        let restored = data.restore_backup(&backup)?;
        assert_eq!(fs::read(restored.join("draft.md"))?, fs::read(draft)?);
        Ok(())
    }

    #[test]
    fn backup_restores_portable_data_byte_for_byte_in_a_separate_folder() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let included: &[(&str, &[u8])] = &[
            (
                "entries/2026/12/14/daily.md",
                b"---\r\ntime: '09:12'\r\n---\r\nline\r\n",
            ),
            ("entries/2026/12/14/assets/附件.bin", &[0, 7, 128, 255]),
            ("templates/Daily.md", b"# {{date}}"),
            (".chronofolio/settings.toml", b"daily_backup = true\n"),
            (".chronofolio/properties.toml", b"# property definitions"),
            (".chronofolio/recovery/conflict.md", b"preserved draft"),
            ("trash/14/archived.md", b"trashed content"),
            ("draft.md", b""),
        ];
        let excluded = [
            "session.lock",
            ".chronofolio-attachment-staged.tmp",
            ".chronofolio/index.sqlite",
            ".chronofolio/index.sqlite-shm",
            ".chronofolio/index.sqlite-wal",
            ".chronofolio/index.sqlite-journal",
            ".chronofolio/.index-staged.sqlite",
            ".chronofolio/.index-staged.sqlite-shm",
            ".chronofolio/.index-staged.sqlite-wal",
            ".chronofolio/.index-staged.sqlite-journal",
            ".chronofolio/cache/artifact",
            "backups/another.bin",
            "exports/already-exported.md",
            "restores/previous/data/archive.md",
            "templates/.chronofolio-abandoned.tmp",
            "entries/2026/12/14/assets/.chronofolio-attachment-staged.tmp",
        ];
        for &(path, contents) in included {
            write_fixture(&data.path.join(path), contents)?;
        }
        // DataDir creates and holds this file. Leave its own contents in place.
        for path in excluded.into_iter().filter(|path| *path != "session.lock") {
            write_fixture(&data.path.join(path), b"infrastructure")?;
        }

        let ordinary_temp = root.path().join("ordinary.tmp");
        let attachment_bytes = b"user data with a .tmp extension\x00\xff";
        fs::write(&ordinary_temp, attachment_bytes)?;
        let attachment = data.import_attachment("2026-12-14".parse().unwrap(), &ordinary_temp)?;
        let attachment_path = attachment.path.strip_prefix(&data.path).unwrap();

        let backup = data.create_backup()?;
        assert_eq!(
            backup.path.parent(),
            Some(data.path.join(BACKUPS).as_path())
        );
        assert_eq!(data.list_backups()?.len(), 1);
        assert!(backup.bytes > 0);
        data.verify_backup(&backup)?;
        let zip = ZipArchive::new(File::open(&backup.path)?)?;
        for name in excluded {
            assert!(
                zip.index_for_name(&format!("data/{name}")).is_none(),
                "archived excluded file {name}"
            );
        }
        drop(zip);
        let daily = data.path.join(included[0].0);
        fs::write(&daily, b"new live contents")?;

        let first = data.restore_backup(&backup)?;
        let second = data.restore_backup(&backup)?;
        assert_ne!(first, second);
        assert!(first.starts_with(data.path.join(RESTORES)));
        assert_eq!(first.file_name().unwrap(), "data");
        for &(name, contents) in included {
            assert_eq!(fs::read(first.join(name))?, contents);
            assert_eq!(fs::read(second.join(name))?, contents);
        }
        for name in excluded {
            assert!(!first.join(name).exists(), "restored excluded file {name}");
        }
        assert_eq!(fs::read(first.join(attachment_path))?, attachment_bytes);
        assert_eq!(fs::read(second.join(attachment_path))?, attachment_bytes);
        assert_eq!(fs::read(daily)?, b"new live contents");
        Ok(())
    }

    #[test]
    fn verifies_old_archives_with_staged_indexes_and_restores_only_workspace_files()
    -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let files = [
            (
                ".chronofolio/.index-old.sqlite-wal",
                b"cached bytes".as_slice(),
            ),
            ("entries/2026/12/14/daily.md", b"journal bytes".as_slice()),
        ];
        let archive = fixture_archive(&data, |zip| {
            let mut records = Vec::new();
            for (name, bytes) in files {
                add_fixture(zip, &format!("data/{name}"), bytes)?;
                records.push(manifest_record(name, bytes));
            }
            Ok(records)
        })?;
        data.verify_backup(&archive)?;
        let restored = data.restore_backup(&archive)?;
        assert!(!restored.join(files[0].0).exists());
        assert_eq!(fs::read(restored.join(files[1].0))?, files[1].1);
        Ok(())
    }

    #[test]
    fn daily_backup_reuses_a_verified_archive_and_replaces_no_files() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        assert!(data.list_backups()?.is_empty());
        let first = data.create_daily_backup()?.unwrap();
        assert!(data.create_daily_backup()?.is_none());
        fs::write(&first.path, b"invalid ZIP")?;
        let second = data.create_daily_backup()?.unwrap();
        assert_ne!(first.path, second.path);
        assert_eq!(data.list_backups()?.len(), 2);
        assert!(data.create_daily_backup()?.is_none());
        assert_eq!(fs::read(first.path)?, b"invalid ZIP");
        Ok(())
    }

    #[test]
    fn rejects_unsafe_and_conflicting_manifest_paths() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        for paths in [
            vec!["../escape.md"],
            vec!["/escape.md"],
            vec!["C:/escape.md"],
            vec![r"folder\escape.md"],
            vec!["entry.md:stream"],
            vec!["folder./entry.md"],
            vec!["folder /entry.md"],
            vec!["AUX.txt"],
            vec!["nested/COM¹.md"],
            vec!["nested//entry.md"],
            vec!["X.md", "x.md"],
            vec!["Team/a.md", "team/b.md"],
            vec!["record.md", "record.md/nested.md"],
            vec!["record.md", "record.md"],
        ] {
            let backup = fixture_archive(&data, |zip| {
                for (index, _) in paths.iter().enumerate() {
                    add_fixture(zip, &format!("data/placeholder-{index}"), b"test")?;
                }
                Ok(paths
                    .iter()
                    .map(|path| manifest_record(path, b"test"))
                    .collect())
            })?;
            assert!(data.verify_backup(&backup).is_err(), "{paths:?}");
            assert!(data.restore_backup(&backup).is_err(), "{paths:?}");
        }
        assert_eq!(fs::read_dir(data.path.join(RESTORES))?.count(), 0);
        assert!(!root.path().join("escape.md").exists());
        assert!(!data.path.join("escape.md").exists());
        Ok(())
    }

    #[test]
    fn rejects_unlisted_zip_entries_links_and_duplicate_zip_names() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let unlisted = fixture_archive(&data, |zip| {
            add_fixture(zip, "data/traversal/../../escape.md", b"content")?;
            Ok(Vec::new())
        })?;
        assert!(data.restore_backup(&unlisted).is_err());

        let link = fixture_archive(&data, |zip| {
            zip.add_symlink("data/link.md", "../outside", SimpleFileOptions::default())?;
            Ok(vec![manifest_record("link.md", b"../outside")])
        })?;
        assert!(data.restore_backup(&link).is_err());

        let duplicate = fixture_archive(&data, |zip| {
            add_fixture(zip, "data/unique.md", b"same bytes")?;
            add_fixture(zip, "data/mutate.md", b"same bytes")?;
            Ok(vec![manifest_record("unique.md", b"same bytes")])
        })?;
        let mut bytes = fs::read(&duplicate.path)?;
        let raw_name = b"data/mutate.md";
        let offsets: Vec<_> = bytes
            .windows(raw_name.len())
            .enumerate()
            .filter_map(|(offset, bytes)| (bytes == raw_name).then_some(offset))
            .collect();
        assert_eq!(offsets.len(), 2);
        for offset in offsets {
            bytes[offset..offset + raw_name.len()].copy_from_slice(b"data/unique.md");
        }
        fs::write(&duplicate.path, bytes)?;
        let error = data.restore_backup(&duplicate).unwrap_err();
        assert!(error.to_string().contains("重复路径"), "{error}");
        assert_eq!(fs::read_dir(data.path.join(RESTORES))?.count(), 0);
        Ok(())
    }

    #[test]
    fn checksum_failure_removes_partial_recovery_and_preserves_live_data() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        write_fixture(&data.path.join("a.md"), b"live")?;
        let backup = fixture_archive(&data, |zip| {
            add_fixture(zip, "data/a.md", b"first file")?;
            add_fixture(zip, "data/z.md", b"corrupt")?;
            Ok(vec![
                manifest_record("a.md", b"first file"),
                manifest_record("z.md", b"correct"),
            ])
        })?;
        let error = data.restore_backup(&backup).unwrap_err();
        assert!(error.to_string().contains("校验和不匹配"), "{error}");
        assert_eq!(fs::read_dir(data.path.join(RESTORES))?.count(), 0);
        assert_eq!(fs::read(data.path.join("a.md"))?, b"live");
        assert!(!data.path.join("z.md").exists());
        Ok(())
    }

    #[test]
    fn blocked_backup_directory_preserves_existing_file() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let blocked = data.path.join(BACKUPS);
        fs::write(&blocked, b"existing file")?;
        assert!(data.create_backup().is_err());
        assert_eq!(fs::read(blocked)?, b"existing file");
        Ok(())
    }

    fn write_fixture(path: &Path, data: &[u8]) -> io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)
    }

    fn manifest_record(path: &str, bytes: &[u8]) -> Value {
        json!({"path": path, "bytes": bytes.len(), "sha256": format!("{:x}", Sha256::digest(bytes))})
    }

    fn add_fixture(zip: &mut ZipWriter<File>, path: &str, bytes: &[u8]) -> io::Result<()> {
        zip.start_file(path, SimpleFileOptions::default())?;
        zip.write_all(bytes)
    }

    fn fixture_archive(
        data: &DataDir,
        contents: impl FnOnce(&mut ZipWriter<File>) -> io::Result<Vec<Value>>,
    ) -> io::Result<Backup> {
        let name = format!("fixture-{}.zip", Uuid::new_v4());
        let path = data.managed_directory(BACKUPS)?.join(&name);
        let mut zip = ZipWriter::new(File::create(&path)?);
        let records = contents(&mut zip)?;
        let manifest = serde_json::to_vec(&json!({"version": FORMAT_VERSION, "files": records}))?;
        add_fixture(&mut zip, MANIFEST, &manifest)?;
        let bytes = zip.finish()?.metadata()?.len();
        Ok(Backup { name, path, bytes })
    }
}
