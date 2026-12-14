use std::{fs, io, path::PathBuf};

use super::{DataDir, is_link, managed_directory, save_checked};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub body: String,
    path: PathBuf,
    disk: String,
}

impl Template {
    fn from_disk(path: PathBuf, name: String, disk: String) -> Self {
        let body = disk.strip_prefix('\u{feff}').unwrap_or(&disk).to_owned();
        Self {
            name,
            body,
            path,
            disk,
        }
    }
}

impl DataDir {
    /// Reads the UTF-8 Markdown templates by filename stem, in name order.
    /// Skips linked and unreadable files. A missing directory yields an empty list.
    pub fn templates(&self) -> io::Result<Vec<Template>> {
        self.check_path(&self.path)?;
        let Some(files) = managed_directory(&self.path.join("templates"))? else {
            return Ok(Vec::new());
        };
        let mut templates: Vec<_> = files.flatten().filter_map(read_template).collect();
        templates.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        Ok(templates)
    }

    /// Creates a template or saves an edit against the original on-disk contents.
    pub fn save_template(
        &self,
        original: Option<&Template>,
        name: &str,
        body: &str,
    ) -> io::Result<Template> {
        if !valid_template_name(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "模板名称必须是有效的 Windows 文件名。",
            ));
        }

        let directory = self.path.join("templates");
        let path = directory.join(format!("{name}.md"));
        if original.is_some_and(|template| template.path != path) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "编辑模板时必须使用原来的名称和数据目录。",
            ));
        }

        let _write = self.write_guard()?;
        self.check_path(&self.path)?;
        if original.is_none() {
            match fs::create_dir(&directory) {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error),
            }
        }
        let metadata = fs::symlink_metadata(&directory)?;
        if !metadata.is_dir() || is_link(&metadata) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "模板目录必须是普通目录。",
            ));
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata) if original.is_none() || !metadata.is_file() || is_link(&metadata) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("模板文件已存在或已改变。{}", path.display()),
                ));
            }
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }

        let baseline = original.map(|template| template.disk.as_str());
        let disk = if baseline.is_some_and(|text| text.starts_with('\u{feff}')) {
            format!("\u{feff}{body}")
        } else {
            body.to_owned()
        };
        save_checked(&path, baseline, &disk)?;
        Ok(Template::from_disk(path, name.to_owned(), disk))
    }
}

fn valid_template_name(name: &str) -> bool {
    if name.is_empty()
        || name.encode_utf16().count() > 252 // Leave room for .md in the Windows filename.
        || name.ends_with(['.', ' '])
        || name.contains(|c| c <= '\u{001f}' || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }

    let device = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn read_template(file: fs::DirEntry) -> Option<Template> {
    let path = file.path();
    if path.extension()? != "md" {
        return None;
    }
    let name = path.file_stem()?.to_str()?.to_owned();
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || is_link(&metadata) {
        return None;
    }
    let disk = fs::read_to_string(&path).ok()?;
    Some(Template::from_disk(path, name, disk))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_front_matter_stays_in_body_after_reopen() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let exe = root.path().join("ChronoFolio.exe");
        let data = DataDir::for_exe(&exe)?;
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        let mut entry = crate::Entry::new(date, false);
        let name = entry.name().to_owned();
        let templates = data.path.join("templates");
        fs::create_dir(&templates)?;
        let body = "---\nid: forged\nkind: daily\nnotebook: other\npath: ../daily.md\n---\n正文";
        fs::write(templates.join("sample.md"), body)?;
        data.save_entry(&mut entry, &data.templates()?[0].body)?;
        fs::write(templates.join("sample.md"), "更新")?;
        drop(data);

        let day = DataDir::for_exe(&exe)?.load_day(date)?;
        assert_eq!(day.entries.len(), 1);
        let saved = &day.entries[0];
        assert_eq!(saved.name(), name);
        assert!(!saved.daily);
        assert_eq!(saved.classification.notebook, "default");
        assert_eq!(saved.body, body);
        assert!(!saved.header.contains("forged"));
        Ok(())
    }

    #[test]
    fn templates_read_sorted_markdown_bodies_and_skip_unreadable_files() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let templates = data.path.join("templates");
        assert!(data.templates()?.is_empty());
        assert!(!templates.exists());

        fs::create_dir(&templates)?;
        let body = "---\r\nid: custom\r\n---\r\n\r\n# {{date}} 复盘\r\n";
        fs::write(templates.join("复盘.md"), body)?;
        fs::write(templates.join("agenda.v2.md"), "\u{feff}{{time}}")?;
        fs::write(templates.join("invalid.md"), [0xff])?;
        fs::write(templates.join("notes.txt"), "not Markdown")?;
        let nested = templates.join("nested.md");
        fs::create_dir(&nested)?;
        fs::write(nested.join("hidden.md"), "nested template")?;
        let listed = data.templates()?;
        let names_and_bodies: Vec<_> = listed
            .iter()
            .map(|template| (template.name.as_str(), template.body.as_str()))
            .collect();
        assert_eq!(
            names_and_bodies,
            [("agenda.v2", "{{time}}"), ("复盘", body)]
        );
        Ok(())
    }

    #[test]
    fn save_template_creates_once_and_returns_the_next_edit_baseline() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let directory = data.path.join("templates");
        let path = directory.join("复盘.v2.md");
        let created = data.save_template(None, "复盘.v2", "正文\r\n{{date}}")?;
        assert_eq!(fs::read_to_string(&path)?, "正文\r\n{{date}}");
        assert_eq!(data.templates()?, std::slice::from_ref(&created));
        assert_eq!(
            data.save_template(None, "复盘.v2", "duplicate")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path)?, created.body);

        let updated = data.save_template(Some(&created), &created.name, "updated\n")?;
        assert_eq!(fs::read_to_string(&path)?, "updated\n");
        assert_eq!(
            data.save_template(Some(&created), &created.name, "stale")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path)?, updated.body);
        let empty = data.save_template(Some(&updated), &updated.name, "")?;
        assert_eq!(data.templates()?, [empty]);
        assert_eq!(fs::read(path)?, b"");
        assert_eq!(fs::read_dir(directory)?.count(), 1);
        Ok(())
    }

    #[test]
    fn save_template_preserves_bom_and_detects_external_bom_removal() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let directory = data.path.join("templates");
        fs::create_dir(&directory)?;
        let path = directory.join("legacy.md");
        fs::write(&path, "\u{feff}old\r\n")?;
        let original = data.templates()?.remove(0);
        assert_eq!(original.body, "old\r\n");
        let updated = data.save_template(Some(&original), &original.name, "new\r\n")?;
        assert_eq!(fs::read_to_string(&path)?, "\u{feff}new\r\n");
        assert_eq!(updated.body, "new\r\n");

        fs::write(&path, &updated.body)?;
        assert_eq!(
            data.save_template(Some(&updated), &updated.name, "stale")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path)?, updated.body);
        fs::remove_file(&path)?;
        assert!(
            data.save_template(Some(&updated), &updated.name, "stale")
                .is_err()
        );
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn save_template_rejects_unsafe_names_and_renames() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        for name in [
            "",
            ".",
            "..",
            "folder/file",
            "..\\outside",
            "abs:stream",
            "*",
            "?",
            "<",
            ">",
            "\"",
            "|",
            "trailing ",
            "trailing.",
            "control\n",
            "\0",
            "NuL",
            "PRN.log",
            "cOn .log",
            "AUX",
            "COM1",
            "lpt9.extra",
            "COM²",
            "CONIN$",
            "CONOUT$",
            &"a".repeat(253),
        ] {
            assert_eq!(
                data.save_template(None, name, "invalid")
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput,
                "{name:?}"
            );
        }
        assert!(!data.path.join("templates").exists());

        let mut original = data.save_template(None, "sample", "old")?;
        original.name = "renamed".into();
        assert_eq!(
            data.save_template(Some(&original), &original.name, "renamed")
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(data.templates()?[0].name, "sample");
        Ok(())
    }

    #[test]
    fn save_template_rejects_non_regular_paths() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let directory = data.path.join("templates");
        fs::write(&directory, "keep")?;
        assert!(data.save_template(None, "sample", "blocked").is_err());
        assert_eq!(fs::read_to_string(&directory)?, "keep");
        fs::remove_file(&directory)?;

        let original = data.save_template(None, "sample", "original")?;
        let path = directory.join("sample.md");
        fs::remove_file(&path)?;
        fs::create_dir(&path)?;
        assert!(
            data.save_template(Some(&original), &original.name, "blocked")
                .is_err()
        );
        assert!(data.save_template(None, &original.name, "blocked").is_err());
        assert!(path.is_dir());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn templates_skip_linked_directory_and_files() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let outside = root.path().join("outside");
        fs::create_dir(&outside)?;
        let outside_file = outside.join("outside.md");
        fs::write(&outside_file, "outside template")?;
        let templates = data.path.join("templates");
        symlink(&outside, &templates)?;
        assert!(data.templates()?.is_empty());
        assert!(data.save_template(None, "new", "blocked").is_err());
        assert!(!outside.join("new.md").exists());

        fs::remove_file(&templates)?;
        let original = data.save_template(None, "linked", "outside template")?;
        let path = templates.join("linked.md");
        fs::remove_file(&path)?;
        symlink(&outside_file, &path)?;
        assert!(data.templates()?.is_empty());
        assert!(data.save_template(None, &original.name, "blocked").is_err());
        assert!(
            data.save_template(Some(&original), &original.name, "blocked")
                .is_err()
        );
        assert_eq!(fs::read_to_string(outside_file)?, "outside template");
        Ok(())
    }
}
