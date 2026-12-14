use std::{io, path::Path};

use yaml_edit::{
    Mapping, MappingEntry, ScalarValue, Sequence, SyntaxKind, YamlFile, YamlNode, lex,
};

use super::{front_matter, invalid_data};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classification {
    pub notebook: String,
    pub tags: Vec<String>,
    pub favorite: bool,
}

impl Default for Classification {
    fn default() -> Self {
        Self {
            notebook: "default".to_owned(),
            tags: Vec::new(),
            favorite: false,
        }
    }
}

fn parse(path: &Path, source: &str) -> io::Result<(YamlFile, Mapping)> {
    let file: YamlFile = source.parse().map_err(|error| invalid_data(path, error))?;
    let mapping = file
        .document()
        .and_then(|doc| doc.as_mapping())
        .filter(|_| file.documents().count() == 1)
        .ok_or_else(|| invalid_data(path, "front matter must be a single YAML mapping"))?;
    Ok((file, mapping))
}

fn field(path: &Path, mapping: &Mapping, name: &str) -> io::Result<Option<YamlNode>> {
    let mut fields = mapping.find_all_entries_by_key(name);
    let first = fields.next();
    if fields.next().is_some() {
        return Err(invalid_data(path, format!("duplicate {name} field")));
    }
    first
        .map(|entry| {
            entry
                .value_node()
                .ok_or_else(|| invalid_data(path, format!("missing {name} value")))
        })
        .transpose()
}

fn read_mapping(path: &Path, mapping: &Mapping) -> io::Result<Classification> {
    let mut result = Classification::default();
    if let Some(node) = field(path, mapping, "notebook")? {
        result.notebook = string(path, &node, "notebook")?;
    }
    if let Some(node) = field(path, mapping, "tags")? {
        let tags = node
            .as_sequence()
            .ok_or_else(|| invalid_data(path, "tags must be a YAML sequence"))?;
        result.tags = (0..tags.len())
            .map(|index| {
                let tag = tags
                    .get(index)
                    .ok_or_else(|| invalid_data(path, "missing tag value"))?;
                string(path, &tag, "tag")
            })
            .collect::<io::Result<_>>()?;
    }
    if let Some(node) = field(path, mapping, "favorite")? {
        result.favorite = node
            .to_bool()
            .ok_or_else(|| invalid_data(path, "favorite must be a YAML boolean"))?;
    }
    Ok(result)
}

fn string(path: &Path, node: &YamlNode, name: &str) -> io::Result<String> {
    node.as_scalar()
        .filter(|scalar| !scalar.is_null())
        .map(|scalar| scalar.as_string())
        .ok_or_else(|| invalid_data(path, format!("{name} must be a YAML string")))
}

pub(super) fn read(path: &Path, source: &str) -> io::Result<Classification> {
    let (_, mapping) = parse(path, source)?;
    read_mapping(path, &mapping)
}

pub(super) fn read_property(path: &Path, source: &str, id: &str) -> io::Result<Option<YamlNode>> {
    let (_, mapping) = parse(path, source)?;
    match properties(path, &mapping)? {
        Some(properties) => field(path, &properties, id),
        None => Ok(None),
    }
}

pub(super) fn rewrite_property(
    path: &Path,
    header: &str,
    id: &str,
    replacement: Option<ScalarValue>,
) -> io::Result<String> {
    let (_, source, _) =
        front_matter(header).ok_or_else(|| invalid_data(path, "missing YAML front matter"))?;
    let (file, mapping) = parse(path, source)?;
    let custom = properties(path, &mapping)?;
    let other_top_level = other_entries(&mapping, source, "properties");
    let other_properties = custom
        .as_ref()
        .map_or_else(Vec::new, |custom| other_entries(custom, source, id));
    if let Some(custom) = custom {
        let parent = mapping
            .find_entry_by_key("properties")
            .expect("validated properties");
        let start = parent.byte_range().start as usize;
        let value_start = parent
            .value_node()
            .expect("validated mapping")
            .byte_range()
            .start as usize;
        let target = custom.find_entry_by_key(id);
        if has_anchor(&source[start..value_start])
            || target
                .as_ref()
                .is_some_and(|entry| has_anchor(entry_source(entry, source)))
        {
            return Err(invalid_data(
                path,
                "cannot rewrite an anchored property value",
            ));
        }
        if let Some(target) = target
            && target.value_node().is_some_and(|node| !node.is_scalar())
        {
            return Err(invalid_data(path, "property value must be a YAML scalar"));
        }
        if let Some(value) = replacement {
            custom.set(id, value);
        } else if custom.len() == 1 && !custom.is_flow_style() {
            mapping.set("properties", Mapping::new_flow());
        } else {
            custom.remove(id);
        }
    } else if let Some(value) = replacement {
        let custom = Mapping::new();
        custom.set(id, value);
        mapping.set("properties", custom);
    } else {
        return Ok(header.to_owned());
    }

    let (opening, mut updated) = rewritten_source(header, source, &file);
    let newline = if header.starts_with("---\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    restore_property_comments(source, &mut updated, newline);
    let (_, check) = parse(path, &updated)?;
    if other_entries(&check, &updated, "properties") != other_top_level
        || properties(path, &check)?
            .as_ref()
            .map_or_else(Vec::new, |custom| other_entries(custom, &updated, id))
            != other_properties
    {
        return Err(invalid_data(
            path,
            "property update would change other YAML fields",
        ));
    }
    Ok(format!(
        "{}{updated}{}",
        &header[..opening],
        &header[opening + source.len()..]
    ))
}

fn properties(path: &Path, mapping: &Mapping) -> io::Result<Option<Mapping>> {
    field(path, mapping, "properties")?
        .map(|node| {
            node.as_mapping()
                .cloned()
                .ok_or_else(|| invalid_data(path, "properties must be a YAML mapping"))
        })
        .transpose()
}

fn has_anchor(source: &str) -> bool {
    lex(source)
        .iter()
        .any(|(kind, _)| *kind == SyntaxKind::ANCHOR)
}

fn restore_property_comments(original: &str, updated: &mut String, newline: &str) {
    let comments = |source: &str| {
        lex(source)
            .into_iter()
            .filter(|(kind, _)| *kind == SyntaxKind::COMMENT)
            .map(|(_, comment)| comment.to_owned())
            .collect::<Vec<_>>()
    };
    let mut retained = comments(updated);
    for comment in comments(original) {
        if let Some(index) = retained.iter().position(|existing| existing == &comment) {
            retained.swap_remove(index);
        } else {
            // Comments on the removed key become standalone front-matter comments.
            updated.push_str(&comment);
            updated.push_str(newline);
        }
    }
}

fn other_entries<'a>(
    mapping: &Mapping,
    source: &'a str,
    key: &str,
) -> Vec<(Option<&'a str>, Option<&'a str>)> {
    let node_text = |node: YamlNode| {
        let range = node.byte_range();
        &source[range.start as usize..range.end as usize]
    };
    mapping
        .entries()
        .filter(|entry| !entry.key_matches(key))
        .map(|entry| {
            (
                entry.key_node().map(node_text),
                entry.value_node().map(node_text),
            )
        })
        .collect()
}

fn rewritten_source(header: &str, source: &str, file: &YamlFile) -> (usize, String) {
    let opening = header.find('\n').unwrap() + 1;
    let newline = if header.starts_with("---\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut updated = file.to_string();
    if newline == "\r\n"
        && source
            .split_inclusive('\n')
            .all(|line| line.ends_with("\r\n"))
    {
        updated = updated.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if !updated.ends_with('\n') {
        updated.push_str(newline);
    }
    (opening, updated)
}

pub(super) fn rewrite(path: &Path, header: &str, value: &Classification) -> io::Result<String> {
    let (_, source, _) =
        front_matter(header).ok_or_else(|| invalid_data(path, "missing YAML front matter"))?;
    let (file, mapping) = parse(path, source)?;
    let old = read_mapping(path, &mapping)?;
    if old == *value {
        return Ok(header.to_owned());
    }
    let unknown = unknown_fields(&mapping, source);
    for (name, changed) in [
        ("notebook", old.notebook != value.notebook),
        ("tags", old.tags != value.tags),
        ("favorite", old.favorite != value.favorite),
    ] {
        if changed
            && let Some(entry) = mapping.find_entry_by_key(name)
            && has_anchor(entry_source(&entry, source))
        {
            return Err(invalid_data(
                path,
                format!("cannot rewrite an anchored {name} value"),
            ));
        }
    }
    if old.notebook != value.notebook {
        mapping.set("notebook", value.notebook.as_str());
    }
    if old.tags != value.tags {
        let tags = Sequence::new_flow();
        for tag in &value.tags {
            tags.push(tag.as_str());
        }
        mapping.set("tags", tags);
    }
    if old.favorite != value.favorite {
        mapping.set("favorite", value.favorite);
    }
    let (opening, updated) = rewritten_source(header, source, &file);
    let (_, check) = parse(path, &updated)?;
    if read_mapping(path, &check)? != *value || unknown_fields(&check, &updated) != unknown {
        return Err(invalid_data(
            path,
            "classification update would change other YAML fields",
        ));
    }
    Ok(format!(
        "{}{updated}{}",
        &header[..opening],
        &header[opening + source.len()..]
    ))
}

fn entry_source<'a>(entry: &MappingEntry, source: &'a str) -> &'a str {
    let range = entry.byte_range();
    &source[range.start as usize..range.end as usize]
}

fn unknown_fields<'a>(mapping: &Mapping, source: &'a str) -> Vec<&'a str> {
    mapping
        .entries()
        .filter(|entry| {
            !["notebook", "tags", "favorite"]
                .iter()
                .any(|key| entry.key_matches(*key))
        })
        .map(|entry| entry_source(&entry, source))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DAILY_FILE, DataDir, Entry};
    use chrono::NaiveDate;
    use std::fs;

    #[test]
    fn classification_reads_flow_and_block_lists() -> io::Result<()> {
        let expected = Classification {
            notebook: "dev".to_owned(),
            tags: vec!["Rust".to_owned(), "界面, 笔记".to_owned()],
            favorite: true,
        };
        let path = Path::new("entry.md");
        for tags in [
            "tags: [Rust, '界面, 笔记']",
            "tags:\n  - Rust\n  - '界面, 笔记'",
        ] {
            let text = format!(
                "'notebook': dev\n{tags}\nfavorite: true\nproperties:\n  notebook: other\n"
            );
            assert_eq!(read(path, &text)?, expected);
        }
        assert!(read(path, "notebook: dev\n'notebook': duplicate\n").is_err());
        assert!(read(path, "tags: [valid, {unexpected: value}]\n").is_err());
        Ok(())
    }

    #[test]
    fn staged_classification_persists_on_first_save() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let mut entry = Entry::new(date, false);
        let value = Classification {
            notebook: "dev".to_owned(),
            tags: vec!["Rust".to_owned(), "界面: 笔记, #1".to_owned()],
            favorite: true,
        };
        data.classify(&mut entry, value.clone())?;
        assert!(!data.day_path(date).exists());
        assert!(!entry.is_saved());
        data.save_entry(&mut entry, "text")?;
        assert_eq!(data.load_day(date)?.entries[0].classification, value);
        assert_eq!(data.summaries()?[0].classification, value);
        Ok(())
    }

    #[test]
    fn saved_classification_preserves_body_and_conflicts() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        let date = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let dir = data.day_path(date);
        fs::create_dir_all(&dir)?;
        let path = dir.join(DAILY_FILE);
        let unknown = "properties: # custom\r\n  note: |-\r\n    Keep this\r\n  tags: [nested]\r\n";
        let body = "# 原文 📝\r\n\r\n---\r\n末行";
        fs::write(
            &path,
            format!(
                "---\r\n# Header comment\r\ntime: '10:00'\r\ntags:\r\n  - old\r\n{unknown}---\r\n{body}"
            ),
        )?;
        let mut entry = data.load_day(date)?.entries.remove(0);
        entry.body = "unsaved draft".to_owned();
        let value = Classification {
            notebook: "development".to_owned(),
            favorite: true,
            ..Classification::default()
        };
        data.classify(&mut entry, value.clone())?;
        let saved = fs::read_to_string(&path)?;
        assert!(saved.starts_with("---\r\n# Header comment\r\ntime: '10:00'\r\n"));
        assert!(saved.contains(unknown));
        assert!(saved.ends_with(body));
        assert!(!saved.replace("\r\n", "").contains('\n'));
        assert_eq!(entry.body, "unsaved draft");
        assert_eq!(data.load_day(date)?.entries[0].classification, value);

        let external = format!("{saved} external edit");
        fs::write(&path, &external)?;
        assert_eq!(
            data.classify(&mut entry, Classification::default())
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(entry.classification, value);
        assert_eq!(fs::read_to_string(&path)?, external);
        Ok(())
    }
}
