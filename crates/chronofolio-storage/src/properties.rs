use std::{
    fs, io,
    path::{Path, PathBuf},
};

use chrono::NaiveDate;
use toml_edit::{Array, ArrayOfTables, Decor, DocumentMut, Item, Table, TableLike, Value, value};
use uuid::Uuid;
use yaml_edit::{ScalarType, ScalarValue, YamlNode};

use super::{
    DAY_FILE, DRAFT_FILE, DataDir, Day, Entry, check_disk, day_document, front_matter,
    invalid_data, metadata, read_optional, save_checked,
};

const FIELDS: &str = "fields";
const VALUES: &str = "properties";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyScope {
    Day,
    Entry,
}

impl PropertyScope {
    fn key(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Entry => "entry",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyKind {
    Text,
    Number,
    Date,
    Bool,
    Choice,
}

impl PropertyKind {
    fn key(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Date => "date",
            Self::Bool => "bool",
            Self::Choice => "choice",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyField {
    pub id: String,
    pub name: String,
    pub scope: PropertyScope,
    pub kind: PropertyKind,
    pub options: Vec<String>,
    pub disabled: bool,
}

impl PropertyField {
    pub fn normalize_value(&self, input: &str) -> io::Result<String> {
        Ok(value_text(self, &parse_value(self, input)?).expect("validated property value"))
    }
}

#[derive(Clone, Debug, Default)]
pub struct PropertyFields {
    pub items: Vec<PropertyField>,
    disk: Option<String>,
}

impl DataDir {
    pub fn property_fields(&self) -> io::Result<PropertyFields> {
        let path = self.property_fields_path();
        self.check_path(&path)?;
        let disk = read_optional(&path)?;
        let document = day_document(&path, disk.as_deref())?;
        Ok(PropertyFields {
            items: read_fields(&path, &document)?,
            disk,
        })
    }

    pub fn create_property_field(
        &self,
        fields: &mut PropertyFields,
        name: &str,
        scope: PropertyScope,
        kind: PropertyKind,
        options: &[String],
    ) -> io::Result<String> {
        let name = field_label(name).ok_or_else(|| input_error("请输入有效的属性名称"))?;
        let options = field_options(kind, options.iter().map(String::as_str))
            .ok_or_else(|| input_error("单选属性需要非空且不重复的选项，其他类型无需选项"))?;
        self.update_property_fields(fields, |document, items| {
            check_field_name(items, None, scope, name)?;
            let id = Uuid::new_v4().to_string();
            let mut row = Table::new();
            row["id"] = value(id.as_str());
            row["name"] = value(name);
            row["scope"] = value(scope.key());
            row["kind"] = value(kind.key());
            if !options.is_empty() {
                row["options"] = value(options.iter().map(String::as_str).collect::<Array>());
            }
            if document.get(FIELDS).is_none() {
                document[FIELDS] = Item::ArrayOfTables(ArrayOfTables::new());
            }
            document[FIELDS]
                .as_array_of_tables_mut()
                .expect("validated property field array")
                .push(row);
            Ok(id)
        })
    }

    pub fn rename_property_field(
        &self,
        fields: &mut PropertyFields,
        id: &str,
        name: &str,
    ) -> io::Result<()> {
        self.edit_property_field(fields, id, Some(name), None)
    }

    pub fn set_property_field_disabled(
        &self,
        fields: &mut PropertyFields,
        id: &str,
        disabled: bool,
    ) -> io::Result<()> {
        self.edit_property_field(fields, id, None, Some(disabled))
    }

    pub fn update_property_field(
        &self,
        fields: &mut PropertyFields,
        id: &str,
        name: &str,
        disabled: bool,
    ) -> io::Result<()> {
        self.edit_property_field(fields, id, Some(name), Some(disabled))
    }

    fn edit_property_field(
        &self,
        fields: &mut PropertyFields,
        id: &str,
        name: Option<&str>,
        disabled: Option<bool>,
    ) -> io::Result<()> {
        let name = name
            .map(|name| field_label(name).ok_or_else(|| input_error("请输入有效的属性名称")))
            .transpose()?;
        self.update_property_fields(fields, |document, items| {
            let field = find_field(items, id)?;
            let row = field_row(document, id);
            if let Some(name) = name.filter(|name| *name != field.name) {
                check_field_name(items, Some(id), field.scope, name)?;
                set_table_value(row, "name", Value::from(name));
            }
            if let Some(disabled) = disabled.filter(|disabled| *disabled != field.disabled) {
                set_table_value(row, "disabled", Value::from(disabled));
            }
            Ok(())
        })
    }

    pub fn day_property(&self, day: &Day, field: &PropertyField) -> io::Result<Option<String>> {
        check_scope(field, PropertyScope::Day)?;
        let path = self.day_path(day.date).join(DAY_FILE);
        self.check_path(&path)?;
        let document = read_day_document(&path, day)?;
        day_value(&path, &document, field)
    }

    /// Updates day metadata without creating a Markdown entry. `None` clears the field.
    pub fn set_day_property(
        &self,
        day: &mut Day,
        field: &PropertyField,
        input: Option<&str>,
    ) -> io::Result<()> {
        let _write = self.write_guard()?;
        let field = self.property_for_write(field, PropertyScope::Day)?;
        let value = input.map(|input| parse_value(&field, input)).transpose()?;
        let directory = self.day_path(day.date);
        let path = directory.join(DAY_FILE);
        self.check_path(&path)?;
        let mut document = read_day_document(&path, day)?;
        let disk = day.disk.as_deref();
        let before = document.to_string();
        match value {
            Some(value) => {
                if document.get(VALUES).is_none() {
                    document[VALUES] = Item::Table(Table::new());
                }
                let table = document[VALUES]
                    .as_table_like_mut()
                    .ok_or_else(|| invalid_data(&path, "properties must be a TOML table"))?;
                if table.get(&field.id).is_some_and(structured_value) {
                    return Err(invalid_data(&path, "property value must be a scalar"));
                }
                if table
                    .get(&field.id)
                    .and_then(Item::as_value)
                    .and_then(|old| value_text(&field, old))
                    == value_text(&field, &value)
                {
                    return check_disk(&path, disk);
                }
                set_table_value(table, &field.id, value);
            }
            None => clear_day_value(&path, &mut document, &field.id)?,
        }
        let text = document.to_string();
        if text == before {
            return check_disk(&path, disk);
        }
        let text = with_toml_line_endings(text, disk);
        fs::create_dir_all(directory)?;
        save_checked(&path, disk, &text)?;
        day.disk = Some(text);
        Ok(())
    }

    pub fn entry_property(
        &self,
        entry: &Entry,
        field: &PropertyField,
    ) -> io::Result<Option<String>> {
        check_scope(field, PropertyScope::Entry)?;
        if !entry.is_saved() || entry.filename == DRAFT_FILE {
            return Ok(None);
        }
        let path = self.day_path(entry.date).join(&entry.filename);
        self.check_path(&path)?;
        let (_, source, _) = front_matter(&entry.header)
            .ok_or_else(|| invalid_data(&path, "missing YAML front matter"))?;
        metadata::read_property(&path, source, &field.id)?
            .map(|node| yaml_value(&path, &node, field))
            .transpose()
    }

    /// Updates the YAML header of a saved entry, preserving its body and the edit buffer.
    pub fn set_entry_property(
        &self,
        entry: &mut Entry,
        field: &PropertyField,
        input: Option<&str>,
    ) -> io::Result<()> {
        let disk = entry
            .disk
            .as_deref()
            .filter(|_| entry.filename != DRAFT_FILE)
            .ok_or_else(|| input_error("请先保存日志，再填写单篇属性"))?;
        let _write = self.write_guard()?;
        let field = self.property_for_write(field, PropertyScope::Entry)?;
        let value = input.map(|input| parse_value(&field, input)).transpose()?;
        let path = self.day_path(entry.date).join(&entry.filename);
        self.check_path(&path)?;
        let (_, source, body) =
            front_matter(disk).ok_or_else(|| invalid_data(&path, "missing YAML front matter"))?;
        let old = metadata::read_property(&path, source, &field.id)?;
        let expected = value.as_ref().and_then(|value| value_text(&field, value));
        if match (&old, &expected) {
            (None, None) => true,
            (Some(old), Some(expected)) => {
                yaml_value(&path, old, &field).as_ref().ok() == Some(expected)
            }
            _ => false,
        } {
            return check_disk(&path, Some(disk));
        }
        let replacement = value.map(to_yaml);
        let header = metadata::rewrite_property(&path, &entry.header, &field.id, replacement)?;
        let (_, updated, _) = front_matter(&header)
            .ok_or_else(|| invalid_data(&path, "missing updated YAML front matter"))?;
        let actual = metadata::read_property(&path, updated, &field.id)?
            .map(|node| yaml_value(&path, &node, &field))
            .transpose()?;
        if actual != expected {
            return Err(invalid_data(
                &path,
                "property did not round-trip through YAML",
            ));
        }
        let text = format!("{header}{body}");
        save_checked(&path, Some(disk), &text)?;
        entry.header = header;
        entry.disk = Some(text);
        Ok(())
    }

    fn property_fields_path(&self) -> PathBuf {
        self.path.join(".chronofolio").join("properties.toml")
    }

    fn update_property_fields<T>(
        &self,
        fields: &mut PropertyFields,
        update: impl FnOnce(&mut DocumentMut, &[PropertyField]) -> io::Result<T>,
    ) -> io::Result<T> {
        let _write = self.write_guard()?;
        let path = self.property_fields_path();
        self.check_path(&path)?;
        let disk = fields.disk.as_deref();
        check_disk(&path, disk)?;
        let mut document = day_document(&path, disk)?;
        let before = document.to_string();
        let items = read_fields(&path, &document)?;
        let result = update(&mut document, &items)?;
        let text = document.to_string();
        if text != before {
            let items = read_fields(&path, &document)?;
            let text = with_toml_line_endings(text, disk);
            fs::create_dir_all(path.parent().expect("property config has a parent"))?;
            save_checked(&path, disk, &text)?;
            fields.disk = Some(text);
            fields.items = items;
        } else {
            fields.items = items;
        }
        Ok(result)
    }

    fn property_for_write(
        &self,
        field: &PropertyField,
        scope: PropertyScope,
    ) -> io::Result<PropertyField> {
        check_scope(field, scope)?;
        let fields = self.property_fields()?;
        let current = find_field(&fields.items, &field.id)?;
        check_scope(current, scope)?;
        if current.disabled {
            return Err(input_error("此属性已停用"));
        }
        if current.kind != field.kind || current.options != field.options {
            return Err(input_error("属性定义已更改，请重新打开属性面板"));
        }
        Ok(current.clone())
    }
}

fn read_fields(path: &Path, document: &DocumentMut) -> io::Result<Vec<PropertyField>> {
    let Some(fields) = document.get(FIELDS) else {
        return Ok(Vec::new());
    };
    let rows = fields
        .as_array_of_tables()
        .ok_or_else(|| invalid_data(path, "fields must be an array of tables"))?;
    let mut items = Vec::<PropertyField>::new();
    for row in rows.iter() {
        let string = |key| row.get(key).and_then(Item::as_str);
        let id = string("id")
            .filter(|id| Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == *id))
            .ok_or_else(|| invalid_data(path, "missing or invalid property UUID"))?;
        let problem = |key| invalid_data(path, format!("invalid {key} for property {id}"));
        let name = string("name")
            .and_then(field_label)
            .ok_or_else(|| problem("name"))?;
        let scope = [PropertyScope::Day, PropertyScope::Entry]
            .into_iter()
            .find(|scope| Some(scope.key()) == string("scope"))
            .ok_or_else(|| problem("scope"))?;
        let kind = [
            PropertyKind::Text,
            PropertyKind::Number,
            PropertyKind::Date,
            PropertyKind::Bool,
            PropertyKind::Choice,
        ]
        .into_iter()
        .find(|kind| Some(kind.key()) == string("kind"))
        .ok_or_else(|| problem("kind"))?;
        let options = match row.get("options") {
            Some(item) => item
                .as_array()
                .ok_or_else(|| problem("options"))?
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| problem("options"))?,
            None => Vec::new(),
        };
        let options = field_options(kind, options).ok_or_else(|| problem("options"))?;
        let disabled = match row.get("disabled") {
            Some(item) => item.as_bool().ok_or_else(|| problem("disabled"))?,
            None => false,
        };
        if items.iter().any(|field| field.id == id) {
            return Err(invalid_data(path, format!("duplicate property UUID {id}")));
        }
        check_field_name(&items, None, scope, name)
            .map_err(|_| invalid_data(path, format!("duplicate property name {name}")))?;
        items.push(PropertyField {
            id: id.to_owned(),
            name: name.to_owned(),
            scope,
            kind,
            options,
            disabled,
        });
    }
    Ok(items)
}

fn field_label(label: &str) -> Option<&str> {
    let label = label.trim();
    (!label.is_empty() && !label.chars().any(char::is_control)).then_some(label)
}

fn field_options<'a>(
    kind: PropertyKind,
    options: impl IntoIterator<Item = &'a str>,
) -> Option<Vec<String>> {
    let mut checked = Vec::new();
    for option in options {
        let option = field_label(option)?;
        if checked.iter().any(|existing| existing == option) {
            return None;
        }
        checked.push(option.to_owned());
    }
    (checked.is_empty() == (kind != PropertyKind::Choice)).then_some(checked)
}

fn check_field_name(
    fields: &[PropertyField],
    id: Option<&str>,
    scope: PropertyScope,
    name: &str,
) -> io::Result<()> {
    if fields
        .iter()
        .any(|field| field.scope == scope && field.name == name && Some(field.id.as_str()) != id)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "同一范围内已存在此属性名称",
        ));
    }
    Ok(())
}

fn find_field<'a>(fields: &'a [PropertyField], id: &str) -> io::Result<&'a PropertyField> {
    fields
        .iter()
        .find(|field| field.id == id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "属性不存在"))
}

fn field_row<'a>(document: &'a mut DocumentMut, id: &str) -> &'a mut Table {
    document[FIELDS]
        .as_array_of_tables_mut()
        .and_then(|rows| {
            rows.iter_mut()
                .find(|row| row.get("id").and_then(Item::as_str) == Some(id))
        })
        .expect("validated property field row")
}

fn check_scope(field: &PropertyField, scope: PropertyScope) -> io::Result<()> {
    if field.scope != scope {
        return Err(input_error("属性适用范围不符"));
    }
    Ok(())
}

fn read_day_document(path: &Path, day: &Day) -> io::Result<DocumentMut> {
    if day.unreadable.iter().any(|file| file == DAY_FILE) {
        return Err(invalid_data(path, "unable to read day metadata"));
    }
    day_document(path, day.disk.as_deref())
}

fn clear_day_value(path: &Path, doc: &mut DocumentMut, id: &str) -> io::Result<()> {
    let Some(item) = doc.get_mut(VALUES) else {
        return Ok(());
    };
    let table = item
        .as_table_like_mut()
        .ok_or_else(|| invalid_data(path, "properties must be a TOML table"))?;
    let Some((key, value)) = table.get_key_value(id) else {
        return Ok(());
    };
    if structured_value(value) {
        return Err(invalid_data(path, "property value must be a scalar"));
    }
    let mut comments = decor_comments(key.leaf_decor());
    comments.extend(decor_comments(
        value.as_value().expect("scalar property").decor(),
    ));
    table.remove(id);
    if item
        .as_table()
        .is_some_and(|table| table.is_empty() && decor_comments(table.decor()).is_empty())
    {
        doc.remove(VALUES);
    }
    if !comments.is_empty() {
        let trailing = doc.trailing().as_str().unwrap_or_default();
        doc.set_trailing(format!("{trailing}{}", comments.concat()));
    }
    Ok(())
}

fn structured_value(item: &Item) -> bool {
    !item.is_value() || item.is_array() || item.is_inline_table()
}

fn decor_comments(decor: &Decor) -> Vec<String> {
    [decor.prefix(), decor.suffix()]
        .into_iter()
        .flatten()
        .filter_map(|part| part.as_str())
        .flat_map(str::lines)
        .map(str::trim_start)
        .filter(|line| line.starts_with('#'))
        .map(|line| format!("{line}\n"))
        .collect()
}

fn day_value(path: &Path, doc: &DocumentMut, field: &PropertyField) -> io::Result<Option<String>> {
    let Some(table) = doc.get(VALUES) else {
        return Ok(None);
    };
    let table = table
        .as_table_like()
        .ok_or_else(|| invalid_data(path, "properties must be a TOML table"))?;
    table
        .get(&field.id)
        .map(|item| {
            item.as_value()
                .and_then(|value| value_text(field, value))
                .ok_or_else(|| invalid_property(path, field))
        })
        .transpose()
}

fn set_table_value(table: &mut dyn TableLike, key: &str, mut value: Value) {
    if let Some(item) = table.get_mut(key) {
        if let Some(old) = item.as_value() {
            *value.decor_mut() = old.decor().clone();
        }
        *item = Item::Value(value);
    } else {
        table.insert(key, Item::Value(value));
    }
}

fn with_toml_line_endings(text: String, baseline: Option<&str>) -> String {
    if baseline.is_some_and(|source| {
        source.contains("\r\n")
            && source
                .split_inclusive('\n')
                .all(|line| !line.ends_with('\n') || line.ends_with("\r\n"))
    }) {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text
    }
}

fn parse_value(field: &PropertyField, input: &str) -> io::Result<Value> {
    let input = match field.kind {
        PropertyKind::Text | PropertyKind::Choice => input,
        _ => input.trim(),
    };
    match field.kind {
        PropertyKind::Text => return Ok(Value::from(input)),
        PropertyKind::Choice if field.options.iter().any(|option| option == input) => {
            return Ok(Value::from(input));
        }
        PropertyKind::Choice => {}
        PropertyKind::Date if valid_date(input) => {
            return Ok(Value::from(
                input
                    .parse::<toml_edit::Datetime>()
                    .expect("validated ISO date"),
            ));
        }
        PropertyKind::Date => {}
        PropertyKind::Bool => {
            if let Ok(value) = input.parse::<bool>() {
                return Ok(Value::from(value));
            }
        }
        PropertyKind::Number => {
            if let Ok(integer) = input.parse::<i64>() {
                return Ok(Value::from(integer));
            }
            if let Ok(float) = input.parse::<f64>()
                && float.is_finite()
            {
                return Ok(Value::from(float));
            }
        }
    }
    let message = match field.kind {
        PropertyKind::Text => unreachable!(),
        PropertyKind::Choice => "请选择属性定义中的选项",
        PropertyKind::Date => "请输入 YYYY-MM-DD 格式的有效日期",
        PropertyKind::Bool => "请输入 true 或 false",
        PropertyKind::Number => "请输入有限数字",
    };
    Err(input_error(message))
}

fn value_text(field: &PropertyField, value: &Value) -> Option<String> {
    match field.kind {
        PropertyKind::Text => value.as_str().map(str::to_owned),
        PropertyKind::Choice => value
            .as_str()
            .filter(|choice| field.options.iter().any(|option| option == *choice))
            .map(str::to_owned),
        PropertyKind::Date => value
            .as_datetime()
            .map(ToString::to_string)
            .filter(|date| valid_date(date)),
        PropertyKind::Bool => value.as_bool().map(|boolean| boolean.to_string()),
        PropertyKind::Number => value
            .as_integer()
            .map(|integer| integer.to_string())
            .or_else(|| {
                value
                    .as_float()
                    .filter(|float| float.is_finite())
                    .map(|float| float.to_string())
            }),
    }
}

fn valid_date(input: &str) -> bool {
    input.len() == 10
        && input
            .parse::<NaiveDate>()
            .is_ok_and(|date| date.to_string() == input)
}

fn to_yaml(value: Value) -> ScalarValue {
    match value {
        Value::String(value) => ScalarValue::double_quoted(value.into_value()),
        Value::Datetime(value) => ScalarValue::double_quoted(value.into_value().to_string()),
        Value::Integer(value) => ScalarValue::from(value.into_value()),
        Value::Float(value) => ScalarValue::parse(format!("{:e}", value.into_value())),
        Value::Boolean(value) => ScalarValue::from(value.into_value()),
        _ => unreachable!("property values are scalar"),
    }
}

fn yaml_value(path: &Path, node: &YamlNode, field: &PropertyField) -> io::Result<String> {
    let scalar = node
        .as_scalar()
        .ok_or_else(|| invalid_property(path, field))?;
    let text = match field.kind {
        PropertyKind::Text | PropertyKind::Choice | PropertyKind::Date => {
            (ScalarValue::from_scalar(scalar).scalar_type() == ScalarType::String)
                .then(|| scalar.as_string())
        }
        PropertyKind::Bool => node.to_bool().map(|boolean| boolean.to_string()),
        PropertyKind::Number => node
            .to_i64()
            .map(|integer| integer.to_string())
            .or_else(|| {
                node.to_f64()
                    .filter(|float| float.is_finite())
                    .map(|float| float.to_string())
            }),
    }
    .ok_or_else(|| invalid_property(path, field))?;
    parse_value(field, &text).map_err(|_| invalid_property(path, field))?;
    Ok(text)
}

fn invalid_property(path: &Path, field: &PropertyField) -> io::Error {
    invalid_data(
        path,
        format!("invalid {} property {}", field.kind.key(), field.id),
    )
}

fn input_error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Classification, DAILY_FILE};

    fn fixture() -> io::Result<(tempfile::TempDir, DataDir, NaiveDate)> {
        let root = tempfile::tempdir()?;
        let data = DataDir::for_exe(&root.path().join("ChronoFolio.exe"))?;
        Ok((root, data, "2026-12-14".parse().unwrap()))
    }

    fn add(
        data: &DataDir,
        fields: &mut PropertyFields,
        scope: PropertyScope,
        kind: PropertyKind,
        options: &[String],
    ) -> io::Result<PropertyField> {
        let id = data.create_property_field(fields, kind.key(), scope, kind, options)?;
        assert_eq!(Uuid::parse_str(&id).unwrap().to_string(), id);
        Ok(find_field(&fields.items, &id)?.clone())
    }

    #[test]
    fn only_day_values_are_written_and_zero_false_and_unset_are_distinct() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut fields = data.property_fields()?;
        let number = add(
            &data,
            &mut fields,
            PropertyScope::Day,
            PropertyKind::Number,
            &[],
        )?;
        let boolean = add(
            &data,
            &mut fields,
            PropertyScope::Day,
            PropertyKind::Bool,
            &[],
        )?;
        let mut day = data.load_day(date)?;
        assert_eq!(data.day_property(&day, &number)?, None);
        data.set_day_property(&mut day, &number, None)?;
        assert!(!data.day_path(date).exists());
        data.set_day_property(&mut day, &number, Some("0"))?;
        data.set_day_property(&mut day, &boolean, Some("false"))?;
        assert_eq!(data.day_property(&day, &number)?.as_deref(), Some("0"));
        assert_eq!(data.day_property(&day, &boolean)?.as_deref(), Some("false"));
        assert_eq!(fs::read_dir(data.day_path(date))?.count(), 1);
        let mut day = data.load_day(date)?;
        assert!(day.entries.is_empty());
        assert_eq!(data.day_property(&day, &boolean)?.as_deref(), Some("false"));

        data.set_day_property(&mut day, &number, None)?;
        assert_eq!(data.day_property(&day, &number)?, None);
        let path = data.day_path(date).join(DAY_FILE);
        let disk = fs::read_to_string(&path)?;
        assert!(disk.contains(&format!("{} = false", boolean.id)));
        assert!(!disk.contains(&number.id));
        let external = format!("{disk}# saved externally\n");
        fs::write(&path, &external)?;
        assert_eq!(
            data.set_day_property(&mut day, &boolean, None)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path)?, external);
        Ok(())
    }

    #[test]
    fn day_properties_preserve_old_toml_and_crlf() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut fields = data.property_fields()?;
        let date_field = add(
            &data,
            &mut fields,
            PropertyScope::Day,
            PropertyKind::Date,
            &[],
        )?;
        let directory = data.day_path(date);
        fs::create_dir_all(&directory)?;
        let path = directory.join(DAY_FILE);
        let legacy = "# preserved\r\nmood = 4 # morning\r\nother = 8\r\n\r\n[properties] # user data\r\nunknown = { flags = [1, 2] } # retained\r\n";
        fs::write(&path, legacy)?;
        let mut day = data.load_day(date)?;
        assert_eq!(day.mood, Some(4));
        assert!(
            data.set_day_property(&mut day, &date_field, Some("2026-02-29"))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path)?, legacy);
        data.set_day_property(&mut day, &date_field, Some("2024-02-29"))?;
        let saved = fs::read_to_string(&path)?;
        assert!(saved.starts_with(legacy), "{saved:?}");
        assert!(saved.ends_with(&format!("{} = 2024-02-29\r\n", date_field.id)));
        assert_eq!(
            data.day_property(&day, &date_field)?.as_deref(),
            Some("2024-02-29")
        );
        data.set_day_property(&mut day, &date_field, None)?;
        assert_eq!(fs::read_to_string(&path)?, legacy);
        Ok(())
    }

    #[test]
    fn field_rename_and_disable_preserve_configuration_and_history() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut fields = data.property_fields()?;
        let field = add(
            &data,
            &mut fields,
            PropertyScope::Day,
            PropertyKind::Text,
            &[],
        )?;
        let mut day = data.load_day(date)?;
        data.set_day_property(&mut day, &field, Some(""))?;
        let saved_day = fs::read_to_string(data.day_path(date).join(DAY_FILE))?;
        let path = data.property_fields_path();
        let disk = fs::read_to_string(&path)?;
        let external = format!(
            "# definitions\r\n{}future = [1, 2] # storage\r\n",
            disk.replace('\n', "\r\n")
        );
        fs::write(&path, &external)?;
        assert_eq!(
            data.rename_property_field(&mut fields, &field.id, "改名")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        let mut fields = data.property_fields()?;
        data.rename_property_field(&mut fields, &field.id, "改名")?;
        data.set_property_field_disabled(&mut fields, &field.id, true)?;
        assert!(data.set_day_property(&mut day, &field, None).is_err());
        let fields_on_disk = data.property_fields()?;
        let disabled = find_field(&fields_on_disk.items, &field.id)?;
        assert!(disabled.disabled);
        assert_eq!(disabled.name, "改名");
        assert_eq!(data.day_property(&day, disabled)?.as_deref(), Some(""));
        assert_eq!(
            fs::read_to_string(data.day_path(date).join(DAY_FILE))?,
            saved_day
        );
        let saved_fields = fs::read_to_string(path)?;
        assert!(saved_fields.starts_with("# definitions\r\n"));
        assert!(saved_fields.contains("future = [1, 2] # storage\r\n"));
        assert!(!saved_fields.replace("\r\n", "").contains('\n'));
        data.set_property_field_disabled(&mut fields, &field.id, false)?;
        data.set_day_property(&mut day, &field, Some("restored"))?;
        Ok(())
    }

    #[test]
    fn entry_properties_preserve_crlf_classification_unknown_fields_and_edit_buffer()
    -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut fields = data.property_fields()?;
        let options = ["不能".to_owned(), "可以".to_owned()];
        let cases = [
            (PropertyKind::Text, " 'false' \" 🌕\r\n# 原文\t ", &[][..]),
            (PropertyKind::Number, "7.5", &[][..]),
            (PropertyKind::Date, "2024-02-29", &[][..]),
            (PropertyKind::Bool, "false", &[][..]),
            (PropertyKind::Choice, "可以", &options[..]),
        ];
        let directory = data.day_path(date);
        fs::create_dir_all(&directory)?;
        let path = directory.join(DAILY_FILE);
        let body = "# 原文 📝\r\n\r\n---\r\n末行";
        let old_fields = "# Header comment\r\ntime: '10:00'\r\nnotebook: 'dev' # old\r\ntags: [旧值, draft]\r\nfavorite: true\r\nproperties: # custom\r\n  unknown: |-\r\n    Keep this\r\n  nested: [1, 2] # nested\r\n";
        fs::write(&path, format!("---\r\n{old_fields}---\r\n{body}"))?;
        let mut entry = data.load_day(date)?.entries.remove(0);
        let classification = Classification {
            notebook: "dev".to_owned(),
            tags: vec!["旧值".to_owned(), "draft".to_owned()],
            favorite: true,
        };
        entry.body = "local draft".to_owned();
        let mut defined = Vec::new();
        for (kind, value, options) in cases {
            let field = add(&data, &mut fields, PropertyScope::Entry, kind, options)?;
            data.set_entry_property(&mut entry, &field, Some(value))?;
            assert_eq!(data.entry_property(&entry, &field)?.as_deref(), Some(value));
            assert_eq!(entry.body, "local draft");
            defined.push((field, value));
        }
        let saved = fs::read_to_string(&path)?;
        assert!(
            saved.starts_with(&format!("---\r\n{old_fields}")),
            "{saved:?}"
        );
        assert!(saved.ends_with(body));
        assert!(!saved.replace("\r\n", "").contains('\n'));
        let reloaded = data.load_day(date)?.entries.remove(0);
        assert_eq!(reloaded.classification, classification);
        for (field, value) in &defined {
            assert_eq!(
                data.entry_property(&reloaded, field)?.as_deref(),
                Some(*value)
            );
            data.set_entry_property(&mut entry, field, None)?;
        }
        assert_eq!(
            fs::read_to_string(&path)?,
            format!("---\r\n{old_fields}---\r\n{body}")
        );
        Ok(())
    }

    #[test]
    fn entry_flow_map_and_external_body_conflict() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut fields = data.property_fields()?;
        let field = add(
            &data,
            &mut fields,
            PropertyScope::Entry,
            PropertyKind::Number,
            &[],
        )?;
        let mut unsaved = Entry::new(date, true);
        assert!(
            data.set_entry_property(&mut unsaved, &field, Some("0"))
                .is_err()
        );
        assert!(!data.day_path(date).exists());
        let directory = data.day_path(date);
        fs::create_dir_all(&directory)?;
        let path = directory.join(DAILY_FILE);
        let legacy =
            "---\ntime: '10:00'\nproperties: {unknown: 'retain # text'} # keep\n---\n正文\n";
        fs::write(&path, legacy)?;
        let mut entry = data.load_day(date)?.entries.remove(0);
        assert!(
            data.set_entry_property(&mut entry, &field, Some("NaN"))
                .is_err()
        );
        data.set_entry_property(&mut entry, &field, Some("0"))?;
        assert_eq!(data.entry_property(&entry, &field)?.as_deref(), Some("0"));
        data.set_entry_property(&mut entry, &field, None)?;
        assert_eq!(fs::read_to_string(&path)?, legacy);
        let external = format!("{legacy}手工补记");
        fs::write(&path, &external)?;
        assert_eq!(
            data.set_entry_property(&mut entry, &field, Some("0"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path)?, external);
        Ok(())
    }

    #[test]
    fn new_entry_properties_mapping_can_be_created_and_cleared() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut fields = data.property_fields()?;
        let field = add(
            &data,
            &mut fields,
            PropertyScope::Entry,
            PropertyKind::Text,
            &[],
        )?;
        let mut entry = Entry::new(date, false);
        data.save_entry(&mut entry, "body")?;
        data.set_entry_property(&mut entry, &field, Some("false"))?;
        assert_eq!(
            data.entry_property(&entry, &field)?.as_deref(),
            Some("false")
        );
        data.set_entry_property(&mut entry, &field, None)?;
        assert_eq!(data.entry_property(&entry, &field)?, None);
        let reloaded = data.load_day(date)?.entries.remove(0);
        assert_eq!(reloaded.body, "body");
        assert_eq!(data.entry_property(&reloaded, &field)?, None);
        Ok(())
    }

    #[test]
    fn clearing_annotated_values_retains_comments() -> io::Result<()> {
        let (_root, data, date) = fixture()?;
        let mut fields = data.property_fields()?;
        let day_field = add(
            &data,
            &mut fields,
            PropertyScope::Day,
            PropertyKind::Text,
            &[],
        )?;
        let entry_field = add(
            &data,
            &mut fields,
            PropertyScope::Entry,
            PropertyKind::Text,
            &[],
        )?;
        let directory = data.day_path(date);
        fs::create_dir_all(&directory)?;
        let daily = directory.join(DAY_FILE);
        let entry = directory.join(DAILY_FILE);
        fs::write(
            &daily,
            format!(
                "mood = 3\n[properties] # section\n# preceding\n{} = 'value' # inline\n",
                day_field.id,
            ),
        )?;
        fs::write(
            &entry,
            format!(
                "---\r\ntime: '10:00'\r\nproperties: # section\r\n  # preceding\r\n  {}: 'value' # inline\r\n---\r\nbody",
                entry_field.id,
            ),
        )?;
        let mut day = data.load_day(date)?;
        let mut entry = day.entries[0].clone();
        data.set_day_property(&mut day, &day_field, None)?;
        data.set_entry_property(&mut entry, &entry_field, None)?;
        let day_disk = fs::read_to_string(daily)?;
        let entry_disk = fs::read_to_string(directory.join(DAILY_FILE))?;
        for comment in ["# section", "# preceding", "# inline"] {
            assert!(day_disk.contains(comment), "{day_disk:?}");
            assert!(entry_disk.contains(comment), "{entry_disk:?}");
        }
        assert!(!entry_disk.replace("\r\n", "").contains('\n'));
        assert_eq!(data.day_property(&day, &day_field)?, None);
        assert_eq!(data.entry_property(&entry, &entry_field)?, None);
        Ok(())
    }
}
