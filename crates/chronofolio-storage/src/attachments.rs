use std::{
    fs, io,
    io::{Read, Seek},
    path::{Component, Path, PathBuf},
};

use chrono::NaiveDate;
use tempfile::Builder;
use uuid::Uuid;

use super::{
    DataDir,
    backups::{copy_hashed, open_regular_file, valid_component},
    invalid_data, is_link,
};

const ASSETS: &str = "assets";

#[derive(Debug, Clone)]
pub struct Attachment {
    pub path: PathBuf,
    pub markdown: String,
    pub image: bool,
}

impl DataDir {
    /// Copies a regular file into the day's portable assets directory before returning its link.
    pub fn import_attachment(&self, date: NaiveDate, source: &Path) -> io::Result<Attachment> {
        let source = checked_source(source)?;
        let original_name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid_data(&source, "缺少有效的附件文件名"))?;
        let extension = source
            .extension()
            .and_then(|extension| extension.to_str())
            .filter(|extension| {
                !extension.is_empty()
                    && extension.len() <= 12
                    && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let mut input = open_regular_file(&source)?;
        let original_metadata = input.metadata()?;

        let assets = self.day_path(date).join(ASSETS);
        self.check_path(&assets)?;
        let name = format!("{}.{extension}", Uuid::new_v4());
        let path = assets.join(&name);

        // Keep incomplete files outside the day directories traversed by exports.
        let mut staged = Builder::new()
            .prefix(".chronofolio-attachment-")
            .suffix(".tmp")
            .tempfile_in(&self.path)?;
        let copied = copy_hashed(&mut input, staged.as_file_mut())?;
        let final_metadata = input.metadata()?;
        if staged.as_file().metadata()?.len() != original_metadata.len()
            || original_metadata.len() != final_metadata.len()
            || original_metadata.modified()? != final_metadata.modified()?
        {
            return Err(invalid_data(&source, "复制时附件源文件已改变"));
        }
        staged.as_file().sync_all()?;
        staged.as_file_mut().rewind()?;
        if copy_hashed(staged.as_file_mut(), &mut io::sink())? != copied {
            return Err(invalid_data(&source, "附件副本校验和不匹配"));
        }
        staged.as_file_mut().rewind()?;
        let image = is_raster_image(&extension, staged.as_file_mut())?;
        let _write = self
            .writes
            .lock()
            .map_err(|_| io::Error::other("data write lock poisoned"))?;
        self.check_path(staged.path())?;
        self.check_path(&assets)?;
        fs::create_dir_all(&assets)?;
        self.check_path(&path)?;
        staged
            .into_temp_path()
            .persist_noclobber(&path)
            .map_err(|error| error.error)?;

        Ok(Attachment {
            path,
            markdown: attachment_markdown(original_name, &name, image),
            image,
        })
    }

    /// Resolves a Markdown destination to a regular file directly inside this day's assets.
    pub fn resolve_attachment(&self, date: NaiveDate, link: &str) -> io::Result<Attachment> {
        let relative = link.strip_prefix("./").unwrap_or(link);
        let name = relative
            .strip_prefix("assets/")
            .and_then(decode_name)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "附件链接必须指向同一天 assets 目录里的文件",
                )
            })?;
        let path = self.day_path(date).join(ASSETS).join(&name);
        self.check_path(&path)?;
        if !fs::symlink_metadata(&path)?.is_file() {
            return Err(invalid_data(&path, "附件必须是普通文件"));
        }
        let mut file = open_regular_file(&path)?;
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("");
        let image = is_raster_image(&extension.to_ascii_lowercase(), &mut file)?;
        Ok(Attachment {
            path,
            markdown: attachment_markdown(&name, &name, image),
            image,
        })
    }
}

fn checked_source(source: &Path) -> io::Result<PathBuf> {
    let invalid = || invalid_data(source, "附件源必须是不含链接的本地普通路径");
    let absolute = if source.is_absolute() {
        source.to_owned()
    } else {
        if source.has_root() || matches!(source.components().next(), Some(Component::Prefix(_))) {
            return Err(invalid());
        }
        std::env::current_dir()?.join(source)
    };
    let mut current = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::ParentDir => return Err(invalid()),
            Component::Prefix(prefix) => {
                use std::path::Prefix;
                if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
                    return Err(invalid());
                }
                current.push(part.as_os_str());
            }
            Component::Normal(name) => {
                if !name.to_str().is_some_and(valid_component) {
                    return Err(invalid());
                }
                current.push(name);
                if is_link(&fs::symlink_metadata(&current)?) {
                    return Err(invalid());
                }
            }
            _ => current.push(part.as_os_str()),
        }
    }
    if !fs::symlink_metadata(&current)?.is_file() {
        return Err(invalid());
    }
    Ok(current)
}

fn decode_name(encoded: &str) -> Option<String> {
    if encoded.contains(['#', '?']) {
        return None;
    }
    let mut remaining = encoded.bytes();
    let mut bytes = Vec::new();
    while let Some(byte) = remaining.next() {
        if byte == b'%' {
            let high = char::from(remaining.next()?).to_digit(16)? as u8;
            let low = char::from(remaining.next()?).to_digit(16)? as u8;
            bytes.push((high << 4) | low);
        } else {
            bytes.push(byte);
        }
    }
    let name = String::from_utf8(bytes).ok()?;
    (valid_component(&name) && !name.contains('%')).then_some(name)
}

fn attachment_markdown(label: &str, filename: &str, image: bool) -> String {
    let mut markdown = String::new();
    if image {
        markdown.push('!');
    }
    markdown.push('[');
    for ch in label.chars() {
        if matches!(
            ch,
            '\\' | '[' | ']' | '!' | '*' | '_' | '~' | '`' | '&' | '<' | '>'
        ) {
            markdown.push('\\');
        }
        markdown.push(ch);
    }
    markdown.push_str("](assets/");
    for byte in filename.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            markdown.push(char::from(byte));
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            markdown.push('%');
            markdown.push(char::from(HEX[usize::from(byte >> 4)]));
            markdown.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    markdown.push(')');
    markdown
}

fn is_raster_image(extension: &str, file: &mut impl Read) -> io::Result<bool> {
    if !matches!(
        extension,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico"
    ) {
        return Ok(false);
    }
    let mut header = Vec::with_capacity(12);
    file.take(12).read_to_end(&mut header)?;
    let matches = match extension {
        "png" => header.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => header.starts_with(b"\xff\xd8\xff"),
        "gif" => header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a"),
        "webp" => header.starts_with(b"RIFF") && header.get(8..12) == Some(b"WEBP"),
        "bmp" => header.starts_with(b"BM"),
        "tif" | "tiff" => header.starts_with(b"II\x2a\x00") || header.starts_with(b"MM\x00\x2a"),
        "ico" => header.starts_with(b"\x00\x00\x01\x00"),
        _ => false,
    };
    Ok(matches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulldown_cmark::{Event, Parser, Tag};

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    #[test]
    fn imports_unique_verified_files_with_the_original_markdown_label() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let source = root.path().join("图 [一]_&copy;.PNG");
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend((0..=255).cycle().take(100_000));
        fs::write(&source, &bytes)?;

        let first = data.import_attachment(date(14), &source)?;
        let second = data.import_attachment(date(14), &source)?;
        assert_eq!(
            first.path.parent(),
            Some(data.day_path(date(14)).join(ASSETS).as_path())
        );
        assert_ne!(first.path, second.path);
        assert_eq!(first.path.extension().unwrap(), "png");
        assert!(Uuid::parse_str(first.path.file_stem().unwrap().to_str().unwrap()).is_ok());
        assert_eq!(fs::read(&first.path)?, bytes);
        assert_eq!(fs::read(&second.path)?, bytes);
        assert_eq!(fs::read(source)?, bytes);
        assert!(first.image);

        let mut label = String::new();
        let mut destination = None;
        for event in Parser::new(&first.markdown) {
            match event {
                Event::Start(Tag::Image { dest_url, .. }) => destination = Some(dest_url),
                Event::Text(text) => label.push_str(&text),
                _ => {}
            }
        }
        assert_eq!(label, "图 [一]_&copy;.PNG");
        let destination = destination.unwrap();
        assert_eq!(
            data.resolve_attachment(date(14), &destination)?.path,
            first.path
        );
        assert_eq!(
            data.resolve_attachment(date(13), &destination)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        Ok(())
    }

    #[test]
    fn imports_nonimages_as_links_and_keeps_existing_content() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let source = root.path().join("source");
        let assets = data.day_path(date(14)).join(ASSETS);
        fs::create_dir_all(&assets)?;
        let existing = assets.join("kept.txt");
        fs::write(&existing, b"existing")?;
        for name in [
            "without-extension",
            "vector.svg",
            "fake.png",
            "long.abcdefghijklmnop",
        ] {
            let path = source.join(name);
            fs::create_dir_all(&source)?;
            fs::write(&path, b"<svg>not a raster image</svg>")?;
            let imported = data.import_attachment(date(14), &path)?;
            assert!(!imported.image);
            assert!(imported.markdown.starts_with('['));
            assert_eq!(fs::read(imported.path)?, b"<svg>not a raster image</svg>");
        }
        assert_eq!(fs::read(existing)?, b"existing");
        assert!(data.import_attachment(date(10), &source).is_err());
        let stream = source.join("vector.svg:alternate");
        let traversal = source.join("..").join("sibling.txt");
        for invalid in [stream, traversal] {
            assert_eq!(
                data.import_attachment(date(10), &invalid)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
        assert!(!data.day_path(date(10)).exists());
        Ok(())
    }

    #[test]
    fn resolves_handwritten_links_and_rejects_unsafe_destinations() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let assets = data.day_path(date(14)).join(ASSETS);
        fs::create_dir_all(&assets)?;
        fs::create_dir(assets.join("folder"))?;
        let handwritten = assets.join("手 记#.txt");
        fs::write(&handwritten, b"file contents")?;
        let safe = data.resolve_attachment(date(14), "./assets/%E6%89%8B%20%E8%AE%B0%23.txt")?;
        assert_eq!(safe.path, handwritten);
        assert_eq!(
            safe.markdown,
            "[手 记#.txt](assets/%E6%89%8B%20%E8%AE%B0%23.txt)"
        );
        for link in [
            "http://localhost/assets/file.png",
            "file:///assets/file.png",
            "//server/assets/file.png",
            "C:/assets/file.png",
            "../assets/file.png",
            "/assets/file.png",
            "assets/../daily.md",
            "assets/%2e%2e%2fescape.txt",
            "assets/%252e%252e%252fescape.txt",
            "assets/folder/file.txt",
            "assets/folder%5Cfile.txt",
            "assets/folder",
            "assets/foreign.txt:stream",
            "assets/foreign.txt%3Astream",
            "assets/file.txt.",
            "assets/NUL.txt",
            "assets/COM%C2%B9.txt",
            "assets/file.ext?query",
            "assets/手 记#.txt",
            "assets/%ff.txt",
            "assets/%xx.txt",
        ] {
            assert!(data.resolve_attachment(date(14), link).is_err(), "{link}");
        }
        Ok(())
    }

    #[test]
    fn blocked_assets_preserve_existing_regular_file() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let source = root.path().join("source.txt");
        fs::write(&source, b"source")?;
        let day = data.day_path(date(14));
        fs::create_dir_all(&day)?;
        fs::write(day.join(ASSETS), b"keep")?;
        assert!(data.import_attachment(date(14), &source).is_err());
        assert_eq!(fs::read(day.join(ASSETS))?, b"keep");
        assert_eq!(fs::read(&source)?, b"source");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_linked_sources_and_destinations() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let outside = root.path().join("outside");
        fs::create_dir(&outside)?;
        fs::write(outside.join("plain.txt"), b"outside")?;
        let link = root.path().join("linked");
        symlink(&outside, &link)?;
        assert!(
            data.import_attachment(date(14), &link.join("plain.txt"))
                .is_err()
        );
        let day = data.day_path(date(14));
        fs::create_dir_all(&day)?;
        symlink(&outside, day.join(ASSETS))?;
        assert!(
            data.import_attachment(date(14), &outside.join("plain.txt"))
                .is_err()
        );
        assert!(
            data.resolve_attachment(date(14), "assets/plain.txt")
                .is_err()
        );
        assert_eq!(fs::read(outside.join("plain.txt"))?, b"outside");
        Ok(())
    }
}
