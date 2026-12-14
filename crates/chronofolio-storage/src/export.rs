use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions, ReadDir},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

use chrono::{Datelike, Local, NaiveDate};
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};
use tempfile::Builder;

use super::{
    DAILY_FILE, DAY_FILE, DataDir, Entry, day_document, invalid_data, is_link,
    is_standard_filename, read_mood,
};

const ASSETS: &str = "assets";
const CATALOGS: [&str; 2] = ["notebooks.toml", "properties.toml"];
const HTML_HEAD: &str = r#"<!doctype html>
<html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>日有页 · 日志导出</title>
<style>
:root{color-scheme:light;font:16px/1.65 system-ui,sans-serif;color:#263c32;background:#f2f6ef}
body{max-width:52rem;margin:2rem auto;padding:0 1rem}h1,h2{color:#326448}section{margin:2rem 0}
article,details{background:#fff;padding:1rem 1.4rem;margin:1rem 0;border-radius:.55rem;overflow-wrap:anywhere}
article>:first-child{margin-top:0}article>:last-child{margin-bottom:0}pre{overflow:auto;background:#edf3eb;padding:.7rem}
blockquote{border-inline-start:.25rem solid #b4cab8;margin-inline:0;padding-inline:1rem;color:#43584a}a{color:#276746}
</style><main><h1>日有页 · 日志导出</h1>
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    Html,
}

#[derive(Clone, Debug)]
pub struct Export {
    /// Folder containing the exported journal, or `index.html` and its attachments.
    pub path: PathBuf,
    /// Number of journal entries exported. Day metadata and attachments are excluded.
    pub count: usize,
}

#[derive(Default)]
struct CopiedAssets {
    paths: HashSet<PathBuf>,
    omitted: usize,
}

impl DataDir {
    pub fn export(
        &self,
        format: ExportFormat,
        range: Option<(NaiveDate, NaiveDate)>,
    ) -> io::Result<Export> {
        if range.is_some_and(|(first, last)| first > last) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "导出开始日期晚于结束日期",
            ));
        }
        let _write = self
            .writes
            .lock()
            .map_err(|_| io::Error::other("数据写入锁不可用"))?;
        let days = self.export_days(range)?;
        let exports = self.path.join("exports");
        self.check_path(&exports)?;
        fs::create_dir_all(&exports)?;
        self.check_path(&exports)?;
        let prefix = Local::now().format("export-%Y-%m-%d_%H%M%S-").to_string();
        let reserved = Builder::new().prefix(&prefix).tempdir_in(exports)?;
        let stage = reserved.path().join(".pending");
        self.check_path(&stage)?;
        fs::create_dir(&stage)?;

        let (name, count) = match format {
            ExportFormat::Markdown => ("markdown", self.export_markdown(&stage, &days)?),
            ExportFormat::Html => ("html", self.export_html(&stage, &days)?),
        };
        let path = reserved.path().join(name);
        self.check_path(&stage)?;
        self.check_path(&path)?;
        fs::rename(&stage, &path)?;
        let _ = reserved.keep();
        Ok(Export { path, count })
    }

    fn export_days(&self, range: Option<(NaiveDate, NaiveDate)>) -> io::Result<Vec<NaiveDate>> {
        let entries = self.path.join("entries");
        let Some(years) = self.optional_export_directory(&entries)? else {
            return Ok(Vec::new());
        };
        let mut days = Vec::new();
        for year in years {
            let year = year?;
            let Some(first) =
                date_component(&year, "%Y", |year| NaiveDate::from_ymd_opt(year, 1, 1))
            else {
                continue;
            };
            if range
                .is_some_and(|(start, end)| !(start.year()..=end.year()).contains(&first.year()))
            {
                continue;
            }
            for month in self.export_directory(&year.path())? {
                let month = month?;
                let Some(month_start) = date_component(&month, "%m", |month| {
                    NaiveDate::from_ymd_opt(first.year(), month, 1)
                }) else {
                    continue;
                };
                if range.is_some_and(|(start, end)| {
                    let target = (month_start.year(), month_start.month());
                    !((start.year(), start.month())..=(end.year(), end.month())).contains(&target)
                }) {
                    continue;
                }
                for day in self.export_directory(&month.path())? {
                    let day = day?;
                    let Some(date) = date_component(&day, "%d", |day| month_start.with_day(day))
                    else {
                        continue;
                    };
                    if range.is_none_or(|(start, end)| (start..=end).contains(&date)) {
                        days.push(date);
                    }
                }
            }
        }
        days.sort_unstable();
        Ok(days)
    }

    fn export_directory(&self, path: &Path) -> io::Result<ReadDir> {
        self.check_path(path)?;
        fs::read_dir(path).map_err(|error| invalid_data(path, error))
    }

    fn optional_export_directory(&self, path: &Path) -> io::Result<Option<ReadDir>> {
        self.check_path(path)?;
        if missing(path)? {
            return Ok(None);
        }
        self.export_directory(path).map(Some)
    }

    fn export_files(&self, date: NaiveDate) -> io::Result<Vec<(String, PathBuf)>> {
        let mut files = Vec::new();
        for file in self.export_directory(&self.day_path(date))? {
            let file = file?;
            let Ok(name) = file.file_name().into_string() else {
                continue;
            };
            if name == DAILY_FILE || name == DAY_FILE || is_standard_filename(&name) {
                files.push((name, file.path()));
            }
        }
        files.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
        Ok(files)
    }

    fn export_markdown(&self, stage: &Path, days: &[NaiveDate]) -> io::Result<usize> {
        let mut count = 0;
        for date in days {
            let target = stage.join(date_path(*date));
            self.copy_assets(*date, &target, ExportFormat::Markdown)?;
            for (name, source) in self.export_files(*date)? {
                let text = self.export_text(&source)?;
                self.write_export(&target.join(&name), text.as_bytes())?;
                count += usize::from(name != DAY_FILE);
            }
        }
        for name in CATALOGS {
            let relative = Path::new(".chronofolio").join(name);
            let source = self.path.join(&relative);
            self.check_path(&source)?;
            if !missing(&source)? {
                let text = self.export_text(&source)?;
                self.write_export(&stage.join(relative), text.as_bytes())?;
            }
        }
        Ok(count)
    }

    fn export_html(&self, stage: &Path, days: &[NaiveDate]) -> io::Result<usize> {
        let mut output = BufWriter::new(self.create_export_file(&stage.join("index.html"))?);
        output.write_all(HTML_HEAD.as_bytes())?;
        let mut count = 0;
        let mut has_content = false;
        for date in days {
            let relative = date_path(*date);
            let assets = self.copy_assets(*date, &stage.join(&relative), ExportFormat::Html)?;
            let files = self.export_files(*date)?;
            if files.is_empty() && assets.paths.is_empty() && assets.omitted == 0 {
                continue;
            }
            has_content = true;
            writeln!(output, "<section><h2>{date}</h2>")?;
            for (name, source) in files {
                let text = self.export_text(&source)?;
                if name == DAY_FILE {
                    let day = day_document(&source, Some(&text))?;
                    let mood = read_mood(&source, day.get("mood"))?;
                    let label = mood.map_or_else(
                        || "当天信息".into(),
                        |mood| format!("当天信息 · 心情 {mood}/5"),
                    );
                    writeln!(
                        output,
                        "<details><summary>{label}</summary><pre>{}</pre></details>",
                        escape_text(&text)
                    )?;
                } else {
                    let entry =
                        Entry::from_file(*date, &source, name.clone(), name == DAILY_FILE, text)?;
                    let label = if entry.daily { "主日记" } else { "日志" };
                    let body = safe_markdown(&entry.body, *date, &assets.paths);
                    writeln!(
                        output,
                        "<article><header><strong>{label}</strong> · {}</header>{body}</article>",
                        entry.time
                    )?;
                    count += 1;
                }
            }
            if assets.omitted != 0 {
                writeln!(
                    output,
                    "<p>另有 {} 个附件可在 Markdown 导出中查看。</p>",
                    assets.omitted
                )?;
            }
            output.write_all(b"</section>\n")?;
        }
        if !has_content {
            output.write_all("<p>所选日期没有日志记录。</p>\n".as_bytes())?;
        }
        output.write_all(b"</main></html>\n")?;
        output.flush()?;
        Ok(count)
    }

    fn copy_assets(
        &self,
        date: NaiveDate,
        target: &Path,
        format: ExportFormat,
    ) -> io::Result<CopiedAssets> {
        let root = self.day_path(date).join(ASSETS);
        let Some(assets) = self.optional_export_directory(&root)? else {
            return Ok(CopiedAssets::default());
        };
        let mut stack = vec![(PathBuf::from(ASSETS), assets)];
        let mut copied = CopiedAssets::default();
        while let Some((relative, children)) = stack.pop() {
            for child in children {
                let child = child?;
                let source = child.path();
                self.check_path(&source)?;
                let path = relative.join(child.file_name());
                let metadata =
                    fs::symlink_metadata(&source).map_err(|error| invalid_data(&source, error))?;
                if metadata.is_dir() {
                    stack.push((path, self.export_directory(&source)?));
                } else {
                    let mut input = self.open_export_source(&source)?;
                    if format == ExportFormat::Html && !passive_download(&path) {
                        copied.omitted += 1;
                        continue;
                    }
                    let mut output = self.create_export_file(&target.join(&path))?;
                    io::copy(&mut input, &mut output)
                        .map_err(|error| invalid_data(&source, error))?;
                    copied.paths.insert(path);
                }
            }
        }
        Ok(copied)
    }

    fn export_text(&self, path: &Path) -> io::Result<String> {
        let mut value = String::new();
        self.open_export_source(path)?
            .read_to_string(&mut value)
            .map_err(|error| invalid_data(path, error))?;
        Ok(value)
    }

    fn open_export_source(&self, path: &Path) -> io::Result<File> {
        self.check_path(path)?;
        let metadata = fs::symlink_metadata(path).map_err(|error| invalid_data(path, error))?;
        if !metadata.is_file() || is_link(&metadata) {
            return Err(invalid_data(path, "导出源必须是普通文件"));
        }
        super::backups::open_regular_file(path).map_err(|error| invalid_data(path, error))
    }

    fn create_export_file(&self, path: &Path) -> io::Result<File> {
        self.check_path(path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| invalid_data(parent, error))?;
        }
        self.check_path(path)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|error| invalid_data(path, error))
    }

    fn write_export(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.create_export_file(path)?
            .write_all(bytes)
            .map_err(|error| invalid_data(path, error))
    }
}

fn date_path(date: NaiveDate) -> PathBuf {
    PathBuf::from("entries")
        .join(date.format("%Y").to_string())
        .join(date.format("%m").to_string())
        .join(date.format("%d").to_string())
}

fn date_component<T: std::str::FromStr>(
    item: &fs::DirEntry,
    format: &str,
    parse: impl FnOnce(T) -> Option<NaiveDate>,
) -> Option<NaiveDate> {
    let name = item.file_name();
    let name = name.to_str()?;
    let date = name.parse().ok().and_then(parse)?;
    (date.format(format).to_string() == name).then_some(date)
}

fn missing(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(invalid_data(path, error)),
    }
}

fn safe_markdown(source: &str, date: NaiveDate, assets: &HashSet<PathBuf>) -> String {
    let mut rendered = String::new();
    let mut links = Vec::new();
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let events = Parser::new_ext(source, options).filter_map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Some(Event::Text(raw)),
        Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
            let destination = if links.contains(&true) {
                None
            } else {
                asset_url(&dest_url, date, assets)
            };
            links.push(destination.is_some());
            // An image is also presented as a local download. No Markdown event may
            // cause automatic network requests or open an active attachment in place.
            destination
                .map(|url| Event::InlineHtml(CowStr::from(format!("<a href=\"{url}\" download>"))))
        }
        Event::End(TagEnd::Link | TagEnd::Image) => links
            .pop()
            .unwrap_or(false)
            .then_some(Event::InlineHtml(CowStr::Borrowed("</a>"))),
        event => Some(event),
    });
    html::push_html(&mut rendered, events);
    rendered
}

fn escape_text(source: &str) -> String {
    let mut escaped = String::new();
    html::push_html(
        &mut escaped,
        [Event::Text(CowStr::Borrowed(source))].into_iter(),
    );
    escaped
}

fn asset_url(destination: &str, date: NaiveDate, assets: &HashSet<PathBuf>) -> Option<String> {
    let relative = destination.strip_prefix("./").unwrap_or(destination);
    let names = relative.strip_prefix("assets/")?.split('/');
    let mut path = PathBuf::from(ASSETS);
    let mut url = date.format("entries/%Y/%m/%d/assets").to_string();
    for segment in names {
        let name = decode_component(segment)?;
        path.push(&name);
        url.push('/');
        encode_component(&mut url, &name);
    }
    assets.contains(&path).then_some(url)
}

fn passive_download(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "avif"
            | "bmp"
            | "txt"
            | "md"
            | "csv"
            | "mp3"
            | "wav"
            | "ogg"
            | "mp4"
            | "webm"
    )
}

fn decode_component(segment: &str) -> Option<String> {
    let mut encoded = segment.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = encoded.next() {
        if byte == b'%' {
            let hi = char::from(encoded.next()?).to_digit(16)? as u8;
            let lo = char::from(encoded.next()?).to_digit(16)? as u8;
            decoded.push((hi << 4) | lo);
        } else {
            decoded.push(byte);
        }
    }
    let name = String::from_utf8(decoded).ok()?;
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '/' | '\\' | ':' | '%' | '<' | '>' | '"' | '|' | '?' | '*'
                )
        })
    {
        return None;
    }
    Some(name)
}

fn encode_component(url: &mut String, name: &str) {
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            url.push(char::from(byte));
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            url.push('%');
            url.push(char::from(HEX[usize::from(byte >> 4)]));
            url.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn write(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, contents)
    }

    #[test]
    fn markdown_includes_both_range_ends_metadata_assets_and_catalogs() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let exact = "\u{feff}---\r\ntime: '13:30'\r\nextra: true\r\n---\r\n# 内容\r\n";
        for day in 1..=4 {
            write(&data.day_path(date(day)).join(DAILY_FILE), exact)?;
        }
        write(&data.day_path(date(3)).join(DAY_FILE), "mood = 4\n")?;
        let asset = Path::new("assets").join("手记").join("草稿.txt");
        write(&data.day_path(date(3)).join(&asset), b"attachment")?;
        write(
            &data.path.join(".chronofolio").join("notebooks.toml"),
            "# catalog\n",
        )?;
        let export = data.export(ExportFormat::Markdown, Some((date(2), date(3))))?;
        let repeated = data.export(ExportFormat::Markdown, Some((date(2), date(3))))?;
        assert_eq!(export.count, 2);
        assert_ne!(export.path, repeated.path);
        for date in [date(2), date(3)] {
            assert_eq!(
                fs::read(export.path.join(date_path(date)).join(DAILY_FILE))?,
                exact.as_bytes()
            );
        }
        assert!(
            export
                .path
                .join(date_path(date(3)))
                .join(DAY_FILE)
                .is_file()
        );
        assert!(export.path.join(date_path(date(3))).join(asset).is_file());
        assert!(
            export
                .path
                .join(".chronofolio")
                .join("notebooks.toml")
                .is_file()
        );
        assert!(!export.path.join(date_path(date(1))).exists());
        assert!(!export.path.join(date_path(date(4))).exists());
        assert_eq!(
            data.export(ExportFormat::Markdown, Some((date(3), date(2))))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        Ok(())
    }

    #[test]
    fn html_escapes_raw_tags_and_only_links_validated_local_downloads() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let day = data.day_path(date(1));
        let source = concat!(
            "---\ntime: '12:15'\n---\n# 正文\n\n",
            "<script>alert(1)</script>\n\n",
            "![远程](https://example.test/p.png) [脚本](javascript:alert%281%29)\n\n",
            "[越界](assets/%2e%2e/secret.txt) [活动附件](assets/active.html)\n\n",
            "![配图](./assets/%E5%9B%BE%20%E7%89%87.png) [缺失](assets/missing.png)\n",
        );
        write(&day.join(DAILY_FILE), source)?;
        write(&day.join(ASSETS).join("图 片.png"), b"test file")?;
        write(&day.join(ASSETS).join("active.html"), b"<script>")?;
        write(&data.day_path(date(2)).join(DAY_FILE), "mood = 5\n")?;
        let export = data.export(ExportFormat::Html, None)?;
        let rendered = fs::read_to_string(export.path.join("index.html"))?;
        assert_eq!(export.count, 1);
        assert!(rendered.contains("<h1>正文</h1>"));
        assert!(rendered.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(rendered.contains("当天信息 · 心情 5/5"));
        assert!(
            rendered
                .contains("href=\"entries/2026/12/01/assets/%E5%9B%BE%20%E7%89%87.png\" download")
        );
        assert_eq!(rendered.matches("href=").count(), 1);
        assert!(!rendered.contains("<img"));
        assert!(!rendered.contains("<script"));
        assert!(rendered.contains("另有 1 个附件可在 Markdown 导出中查看。"));
        assert!(
            !export
                .path
                .join(date_path(date(1)))
                .join(ASSETS)
                .join("active.html")
                .exists()
        );
        assert!(
            export
                .path
                .join(date_path(date(1)))
                .join(ASSETS)
                .join("图 片.png")
                .is_file()
        );
        Ok(())
    }

    #[test]
    fn malformed_source_fails_without_publishing_a_partial_export() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        write(
            &data.day_path(date(1)).join(DAILY_FILE),
            "---\ntime: 12:00\n---\n有效",
        )?;
        write(&data.day_path(date(2)).join(DAILY_FILE), [0xff])?;
        for format in [ExportFormat::Markdown, ExportFormat::Html] {
            let error = data.export(format, None).unwrap_err();
            assert!(error.to_string().contains(DAILY_FILE));
            assert_eq!(fs::read_dir(data.path.join("exports"))?.count(), 0);
        }
        assert_eq!(
            data.export(ExportFormat::Markdown, Some((date(1), date(1))))?
                .count,
            1
        );
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn linked_assets_and_selected_days_fail_the_export() -> io::Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
        #[cfg(windows)]
        use std::os::windows::fs::{symlink_dir, symlink_file};

        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let outside = root.path().join("outside");
        write(&outside.join(DAILY_FILE), "---\ntime: 12:00\n---\n外部")?;
        let linked = data.day_path(date(2));
        fs::create_dir_all(linked.parent().unwrap())?;
        let link = symlink_dir(&outside, &linked);
        #[cfg(windows)]
        if link
            .as_ref()
            .is_err_and(|error| error.raw_os_error() == Some(1314))
        {
            eprintln!(
                "Windows symlink creation privilege is unavailable; skipping the link fixture."
            );
            return Ok(());
        }
        link?;
        assert!(
            data.export(ExportFormat::Markdown, Some((date(2), date(2))))
                .is_err()
        );
        let assets = data.day_path(date(1)).join(ASSETS);
        fs::create_dir_all(&assets)?;
        symlink_file(outside.join(DAILY_FILE), assets.join("linked.md"))?;
        assert!(
            data.export(ExportFormat::Html, Some((date(1), date(1))))
                .is_err()
        );
        assert_eq!(fs::read_dir(data.path.join("exports"))?.count(), 0);
        Ok(())
    }
}
