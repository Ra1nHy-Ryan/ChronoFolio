use std::{
    fs, io,
    path::{Path, PathBuf},
};

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, Value, value};
use uuid::Uuid;

use super::{DataDir, check_disk, invalid_data, read_optional, save_checked};

const DEFAULT_ID: &str = "default";
const DEFAULT_NAME: &str = "默认日志本";
const NOTEBOOKS_KEY: &str = "notebooks";
const DEFAULT_TEMPLATE_KEY: &str = "default_template";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notebook {
    pub id: String,
    pub name: String,
    pub archived: bool,
    pub default_template: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Notebooks {
    pub items: Vec<Notebook>,
    disk: Option<String>,
}

impl Default for Notebooks {
    fn default() -> Self {
        Self {
            items: vec![default_notebook()],
            disk: None,
        }
    }
}

impl DataDir {
    pub fn notebooks(&self) -> io::Result<Notebooks> {
        let path = self.notebooks_path();
        self.check_path(&path)?;
        let disk = read_optional(&path)?;
        let document = parse_document(&path, disk.as_deref())?;
        let items = read_notebooks(&path, &document)?;
        Ok(Notebooks { items, disk })
    }

    pub fn create_book(&self, books: &mut Notebooks, name: &str) -> io::Result<String> {
        let name = checked_name(name)?;
        self.update_notebooks(books, |document, items| {
            check_duplicate_name(items, None, name)?;
            let id = Uuid::new_v4().to_string();
            if items.iter().any(|book| book.id == id) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "日志本标识已存在",
                ));
            }
            append_notebook(document, &id, name, None);
            Ok(id)
        })
    }

    pub fn rename_book(&self, books: &mut Notebooks, id: &str, name: &str) -> io::Result<()> {
        let name = checked_name(name)?;
        self.update_notebooks(books, |document, items| {
            let book = find_notebook(items, id)?;
            check_duplicate_name(items, Some(id), name)?;
            if book.name != name {
                if let Some(row) = notebook_row(document, id) {
                    set_field(row, "name", Value::from(name));
                } else {
                    append_notebook(document, id, name, None);
                }
            }
            Ok(())
        })
    }

    pub fn archive_book(&self, books: &mut Notebooks, id: &str, archived: bool) -> io::Result<()> {
        if id == DEFAULT_ID && archived {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "默认日志本不能归档",
            ));
        }
        self.update_notebooks(books, |document, items| {
            let book = find_notebook(items, id)?;
            if book.archived != archived {
                let row = notebook_row(document, id)
                    .ok_or_else(|| io::Error::other("日志本缺少配置记录"))?;
                set_field(row, "archived", Value::from(archived));
            }
            Ok(())
        })
    }

    pub fn set_default_template(
        &self,
        books: &mut Notebooks,
        id: &str,
        name: Option<&str>,
    ) -> io::Result<()> {
        self.update_notebooks(books, |document, items| {
            let book = find_notebook(items, id)?;
            if book.default_template.as_deref() == name {
                return Ok(());
            }
            match (notebook_row(document, id), name) {
                (Some(row), Some(name)) => {
                    set_field(row, DEFAULT_TEMPLATE_KEY, Value::from(name));
                }
                (Some(row), None) => {
                    row.remove(DEFAULT_TEMPLATE_KEY);
                }
                (None, Some(name)) => append_notebook(document, id, &book.name, Some(name)),
                (None, None) => {}
            }
            Ok(())
        })
    }

    fn notebooks_path(&self) -> PathBuf {
        self.path.join(".chronofolio").join("notebooks.toml")
    }

    fn update_notebooks<T>(
        &self,
        books: &mut Notebooks,
        update: impl FnOnce(&mut DocumentMut, &[Notebook]) -> io::Result<T>,
    ) -> io::Result<T> {
        let _write = self.write_guard()?;
        let path = self.notebooks_path();
        self.check_path(&path)?;
        let baseline = books.disk.as_deref();
        check_disk(&path, baseline)?;
        let mut document = parse_document(&path, baseline)?;
        let before = document.to_string();
        let items = read_notebooks(&path, &document)?;
        let result = update(&mut document, &items)?;
        let text = document.to_string();
        if text != before {
            let items = read_notebooks(&path, &document)?;
            fs::create_dir_all(path.parent().expect("notebook config has a parent"))?;
            save_checked(&path, baseline, &text)?;
            books.disk = Some(text);
            books.items = items;
        } else {
            books.items = items;
        }
        Ok(result)
    }
}

fn default_notebook() -> Notebook {
    Notebook {
        id: DEFAULT_ID.to_owned(),
        name: DEFAULT_NAME.to_owned(),
        archived: false,
        default_template: None,
    }
}

fn parse_document(path: &Path, disk: Option<&str>) -> io::Result<DocumentMut> {
    disk.unwrap_or_default()
        .parse()
        .map_err(|error| invalid_data(path, error))
}

fn read_notebooks(path: &Path, document: &DocumentMut) -> io::Result<Vec<Notebook>> {
    let mut default = default_notebook();
    let mut saw_default = false;
    let mut items = Vec::new();
    if let Some(item) = document.get(NOTEBOOKS_KEY) {
        let rows = item
            .as_array_of_tables()
            .ok_or_else(|| invalid_data(path, "notebooks must be an array of tables"))?;
        for row in rows {
            let id = row
                .get("id")
                .and_then(Item::as_str)
                .filter(|id| {
                    !id.is_empty()
                        && id
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                })
                .ok_or_else(|| invalid_data(path, "invalid or missing notebook id"))?;
            let name = row
                .get("name")
                .and_then(Item::as_str)
                .and_then(|name| checked_name(name).ok())
                .ok_or_else(|| {
                    invalid_data(path, format!("invalid or missing name for notebook {id}"))
                })?;
            let archived = match row.get("archived") {
                Some(item) => item.as_bool().ok_or_else(|| {
                    invalid_data(
                        path,
                        format!("archived must be a boolean for notebook {id}"),
                    )
                })?,
                None => false,
            };
            let default_template = row
                .get(DEFAULT_TEMPLATE_KEY)
                .map(|item| {
                    item.as_str().map(str::to_owned).ok_or_else(|| {
                        invalid_data(
                            path,
                            format!("default_template must be a string for notebook {id}"),
                        )
                    })
                })
                .transpose()?;
            let book = Notebook {
                id: id.to_owned(),
                name: name.to_owned(),
                archived,
                default_template,
            };
            if id == DEFAULT_ID {
                if saw_default || archived {
                    return Err(invalid_data(path, "invalid or duplicate default notebook"));
                }
                saw_default = true;
                default = book;
            } else {
                if items.iter().any(|other: &Notebook| other.id == id) {
                    return Err(invalid_data(path, format!("duplicate notebook id {id}")));
                }
                items.push(book);
            }
        }
    }
    items.insert(0, default);
    for (index, book) in items.iter().enumerate() {
        if items[..index].iter().any(|other| other.name == book.name) {
            return Err(invalid_data(
                path,
                format!("duplicate notebook name {}", book.name),
            ));
        }
    }
    Ok(items)
}

fn checked_name(name: &str) -> io::Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "请输入有效的日志本名称",
        ));
    }
    Ok(name)
}

fn check_duplicate_name(items: &[Notebook], id: Option<&str>, name: &str) -> io::Result<()> {
    if items
        .iter()
        .any(|book| Some(book.id.as_str()) != id && book.name == name)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "日志本名称已存在",
        ));
    }
    Ok(())
}

fn find_notebook<'a>(items: &'a [Notebook], id: &str) -> io::Result<&'a Notebook> {
    items
        .iter()
        .find(|book| book.id == id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "日志本不存在"))
}

fn notebook_row<'a>(document: &'a mut DocumentMut, id: &str) -> Option<&'a mut Table> {
    document
        .get_mut(NOTEBOOKS_KEY)?
        .as_array_of_tables_mut()?
        .iter_mut()
        .find(|row| row.get("id").and_then(Item::as_str) == Some(id))
}

fn append_notebook(document: &mut DocumentMut, id: &str, name: &str, template: Option<&str>) {
    if document.get(NOTEBOOKS_KEY).is_none() {
        document[NOTEBOOKS_KEY] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    let mut row = Table::new();
    row["id"] = value(id);
    row["name"] = value(name);
    row["archived"] = value(false);
    if let Some(template) = template {
        row[DEFAULT_TEMPLATE_KEY] = value(template);
    }
    document[NOTEBOOKS_KEY]
        .as_array_of_tables_mut()
        .expect("validated notebook table array")
        .push(row);
}

fn set_field(row: &mut Table, field: &str, mut replacement: Value) {
    if let Some(existing) = row.get(field).and_then(Item::as_value) {
        *replacement.decor_mut() = existing.decor().clone();
    }
    row[field] = Item::Value(replacement);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_p2_entry_keeps_identity_across_rename_and_archive() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let exe = root.path().join("ChronoFolio.exe");
        let data = DataDir::for_exe(&exe)?;
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let dir = data.day_path(date);
        fs::create_dir_all(&dir)?;
        let path = dir.join("daily.md");
        let body = "# 日记\n\n正文与 #标签 📝";
        fs::write(
            &path,
            format!("---\nid: p2\ntime: \"10:15:00\"\nnotebook: \"default\"\n---\n{body}"),
        )?;
        let mut entry = data.load_day(date)?.entries.remove(0);
        assert_eq!(entry.classification, crate::Classification::default());
        let mut books = data.notebooks()?;
        let id = data.create_book(&mut books, "学习")?;
        let classification = crate::Classification {
            notebook: id.clone(),
            favorite: true,
            tags: vec!["读书".into(), "Rust".into()],
        };
        data.classify(&mut entry, classification.clone())?;
        let before = fs::read(&path)?;
        data.rename_book(&mut books, &id, "笔记")?;
        data.archive_book(&mut books, &id, true)?;
        drop(data);
        let data = DataDir::for_exe(&exe)?;
        assert_eq!(fs::read(&path)?, before);
        assert_eq!(data.summaries()?[0].classification, classification);
        let mut entry = data.load_day(date)?.entries.remove(0);
        assert_eq!(entry.body, body);
        data.classify(&mut entry, crate::Classification::default())?;
        let restored = data.load_day(date)?.entries.remove(0);
        assert_eq!(restored.classification, crate::Classification::default());
        assert_eq!(restored.body, body);
        Ok(())
    }

    #[test]
    fn notebooks_roundtrip_with_implicit_default_and_stable_ids() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let executable = root.path().join("ChronoFolio.exe");
        let data = DataDir::for_exe(&executable)?;
        let mut books = data.notebooks()?;
        assert_eq!(books.items, vec![default_notebook()]);
        assert!(!data.notebooks_path().parent().unwrap().exists());
        assert!(data.archive_book(&mut books, DEFAULT_ID, true).is_err());
        data.archive_book(&mut books, DEFAULT_ID, false)?;
        assert!(!data.notebooks_path().exists());

        let id = data.create_book(&mut books, " 工作 ")?;
        assert!(Uuid::parse_str(&id).is_ok());
        assert!(data.create_book(&mut books, "工作").is_err());
        assert!(data.rename_book(&mut books, DEFAULT_ID, "工作").is_err());
        data.rename_book(&mut books, DEFAULT_ID, "日常")?;
        data.rename_book(&mut books, &id, "项目")?;
        data.archive_book(&mut books, &id, true)?;
        drop(data);

        let reopened = DataDir::for_exe(&executable)?;
        books = reopened.notebooks()?;
        assert_eq!(books.items[0].id, DEFAULT_ID);
        assert_eq!(books.items[0].name, "日常");
        assert_eq!(books.items[1].id, id);
        assert_eq!(books.items[1].name, "项目");
        assert!(books.items[1].archived);
        reopened.archive_book(&mut books, &id, false)?;
        assert!(!reopened.notebooks()?.items[1].archived);
        Ok(())
    }

    #[test]
    fn notebook_default_templates_roundtrip_and_survive_rename_and_archive() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let executable = root.path().join("ChronoFolio.exe");
        let data = DataDir::for_exe(&executable)?;
        let path = data.notebooks_path();
        let mut books = data.notebooks()?;
        assert_eq!(books.items[0].default_template, None);
        data.set_default_template(&mut books, DEFAULT_ID, None)?;
        assert!(!path.exists());

        data.set_default_template(&mut books, DEFAULT_ID, Some("日常"))?;
        let id = data.create_book(&mut books, "工作")?;
        assert_eq!(books.items[1].default_template, None);
        data.set_default_template(&mut books, &id, Some(" work.review "))?;
        data.rename_book(&mut books, &id, "项目")?;
        data.archive_book(&mut books, &id, true)?;
        drop(data);

        let data = DataDir::for_exe(&executable)?;
        let mut books = data.notebooks()?;
        assert_eq!(books.items[0].name, DEFAULT_NAME);
        assert_eq!(books.items[0].default_template.as_deref(), Some("日常"));
        assert_eq!(books.items[1].id, id);
        assert_eq!(books.items[1].name, "项目");
        assert!(books.items[1].archived);
        assert_eq!(
            books.items[1].default_template.as_deref(),
            Some(" work.review ")
        );
        data.set_default_template(&mut books, DEFAULT_ID, None)?;
        data.set_default_template(&mut books, &id, None)?;
        assert!(!fs::read_to_string(path)?.contains(DEFAULT_TEMPLATE_KEY));
        assert!(
            data.notebooks()?
                .items
                .iter()
                .all(|book| book.default_template.is_none())
        );
        assert_eq!(
            data.set_default_template(&mut books, "missing", Some("daily"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        Ok(())
    }

    #[test]
    fn notebook_updates_preserve_unknown_config_and_reject_stale_snapshots() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let path = data.notebooks_path();
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(
            &path,
            "version = 3 # future\n\n[[notebooks]]\nid = 'work'\nname = 'Work' # label\ncolor = 'green'\n",
        )?;
        let mut books = data.notebooks()?;
        data.rename_book(&mut books, "work", "工作")?;
        let mut stale = data.notebooks()?;
        data.set_default_template(&mut books, "work", Some("weekly"))?;
        assert_eq!(
            data.set_default_template(&mut stale, "work", Some("daily"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(stale.items[1].default_template, None);
        assert_eq!(
            data.notebooks()?.items[1].default_template.as_deref(),
            Some("weekly")
        );
        let saved = fs::read_to_string(&path)?;
        assert!(saved.contains("version = 3 # future"));
        assert!(saved.contains("name = \"工作\" # label"));
        assert!(saved.contains("color = 'green'"));
        Ok(())
    }
}
