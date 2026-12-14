use super::*;
use chronofolio_storage::{PropertyField, PropertyFields, PropertyKind, PropertyScope};

pub(super) enum Fields {
    Definitions(Definitions),
    Values(Values),
}

pub(super) struct Definitions {
    pub catalog: PropertyFields,
    pub selected: Option<String>,
    pub name: Entity<TextInput>,
    pub options: Entity<TextInput>,
    pub scope: PropertyScope,
    pub kind: PropertyKind,
    pub disabled: bool,
}

pub(super) struct Values {
    pub date: NaiveDate,
    pub entry_file: Option<String>,
    pub entry_title: Option<String>,
    pub rows: Vec<ValueRow>,
}

pub(super) struct ValueRow {
    pub field: PropertyField,
    pub control: ValueControl,
    pub problem: Option<String>,
    saved: Option<String>,
}

pub(super) enum ValueControl {
    Input {
        input: Entity<TextInput>,
        present: bool,
    },
    Choice(Option<String>),
}

impl Fields {
    pub(super) fn dirty(&self, cx: &App) -> bool {
        match self {
            Self::Definitions(fields) => fields.dirty(cx),
            Self::Values(values) => values.rows.iter().any(|row| row.dirty(cx)),
        }
    }
}

impl Definitions {
    pub fn active(&self) -> Option<&PropertyField> {
        self.catalog
            .items
            .iter()
            .find(|field| Some(&field.id) == self.selected.as_ref())
    }

    fn dirty(&self, cx: &App) -> bool {
        let input = self.name.read(cx);
        if let Some(field) = self.active() {
            input.text() != field.name || self.disabled != field.disabled || input.edits().1
        } else {
            !input.text().is_empty()
                || input.edits().1
                || self.scope != PropertyScope::Day
                || self.kind != PropertyKind::Text
                || (self.kind == PropertyKind::Choice
                    && (!self.options.read(cx).text().is_empty()
                        || self.options.read(cx).edits().1))
        }
    }

    fn select(&mut self, id: Option<String>, cx: &mut Context<Journal>) {
        self.selected = id;
        let active = self.active().cloned();
        self.scope = active
            .as_ref()
            .map_or(PropertyScope::Day, |field| field.scope);
        self.kind = active
            .as_ref()
            .map_or(PropertyKind::Text, |field| field.kind);
        self.disabled = active.as_ref().is_some_and(|field| field.disabled);
        let name = active.as_ref().map_or("", |field| field.name.as_str());
        self.name.update(cx, |input, cx| input.set_text(name, cx));
        let options = active.map_or_else(String::new, |field| field.options.join("\n"));
        self.options
            .update(cx, |input, cx| input.set_text(&options, cx));
    }

    fn save(&mut self, data: &DataDir, cx: &mut Context<Journal>) -> Result<(), String> {
        let name = self.name.read(cx);
        let options = self.options.read(cx);
        let editing_choices = self.selected.is_none() && self.kind == PropertyKind::Choice;
        if name.edits().1 || (editing_choices && options.edits().1) {
            return Err("请先完成输入法组字。".into());
        }
        let selected = if let Some(id) = &self.selected {
            data.update_property_field(&mut self.catalog, id, name.committed(), self.disabled)
                .map_err(|err| format!("属性定义未保存 · {err}"))?;
            id.clone()
        } else {
            let options = if editing_choices {
                options
                    .committed()
                    .lines()
                    .map(str::trim)
                    .filter(|option| !option.is_empty())
                    .map(str::to_owned)
                    .collect()
            } else {
                Vec::new()
            };
            data.create_property_field(
                &mut self.catalog,
                name.committed(),
                self.scope,
                self.kind,
                &options,
            )
            .map_err(|err| format!("属性定义未保存 · {err}"))?
        };
        self.select(Some(selected), cx);
        Ok(())
    }
}

impl ValueRow {
    fn value(&self, cx: &App, committed: bool) -> Option<String> {
        match &self.control {
            ValueControl::Choice(value) => value.clone(),
            ValueControl::Input {
                input,
                present: true,
            } => {
                let input = input.read(cx);
                Some(if committed {
                    input.committed().to_owned()
                } else {
                    input.text().to_string()
                })
            }
            ValueControl::Input { present: false, .. } => None,
        }
    }

    fn composing(&self, cx: &App) -> bool {
        matches!(&self.control, ValueControl::Input { input, present: true } if input.read(cx).edits().1)
    }

    fn dirty(&self, cx: &App) -> bool {
        self.composing(cx) || self.value(cx, false) != self.saved
    }

    fn saved(&mut self, value: Option<String>, cx: &mut Context<Journal>) {
        match &mut self.control {
            ValueControl::Choice(current) => current.clone_from(&value),
            ValueControl::Input { input, present } => {
                *present = value.is_some();
                input.update(cx, |input, cx| {
                    input.set_text(value.as_deref().unwrap_or_default(), cx)
                });
            }
        }
        self.saved = value;
        self.problem = None;
    }
}

impl Journal {
    pub(super) fn init_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.hub.as_ref().map(|hub| hub.page) else {
            return;
        };
        let catalog = match self.data.property_fields() {
            Ok(catalog) => catalog,
            Err(err) => {
                if let Some(hub) = &mut self.hub {
                    hub.warning = Some(format!("读取属性定义失败 · {err}"));
                }
                return;
            }
        };
        let fields = match page {
            Page::Fields => {
                let selected = catalog.items.first().map(|field| field.id.clone());
                let mut fields = Definitions {
                    catalog,
                    selected: None,
                    name: field_input("属性名称", "", false, w, cx),
                    options: field_input("每行一个选项", "", true, w, cx),
                    scope: PropertyScope::Day,
                    kind: PropertyKind::Text,
                    disabled: false,
                };
                fields.select(selected, cx);
                Fields::Definitions(fields)
            }
            Page::Values => {
                let entry = self
                    .slot
                    .and_then(|slot| self.day.entries.get(slot))
                    .filter(|entry| entry.is_saved());
                let entry_file = entry.map(|entry| entry.name().to_owned());
                let entry_title = entry.map(|entry| {
                    if entry.daily {
                        "主日记".to_owned()
                    } else {
                        format!("{} 的日志", entry.time)
                    }
                });
                let mut rows = Vec::new();
                for field in catalog.items.into_iter().filter(|field| !field.disabled) {
                    let value = match field.scope {
                        PropertyScope::Day => self.data.day_property(&self.day, &field),
                        PropertyScope::Entry => {
                            let Some(entry) = entry else { continue };
                            self.data.entry_property(entry, &field)
                        }
                    };
                    let (saved, problem) = match value {
                        Ok(value) => (value, None),
                        Err(err) => (None, Some(format!("读取失败 · {err}"))),
                    };
                    let control = match field.kind {
                        PropertyKind::Bool | PropertyKind::Choice => {
                            ValueControl::Choice(saved.clone())
                        }
                        kind => {
                            let placeholder = match kind {
                                PropertyKind::Text => "输入文本",
                                PropertyKind::Number => "输入数字",
                                PropertyKind::Date => "YYYY-MM-DD",
                                _ => unreachable!(),
                            };
                            ValueControl::Input {
                                input: field_input(
                                    placeholder,
                                    saved.as_deref().unwrap_or_default(),
                                    kind == PropertyKind::Text,
                                    w,
                                    cx,
                                ),
                                present: saved.is_some(),
                            }
                        }
                    };
                    rows.push(ValueRow {
                        field,
                        control,
                        problem,
                        saved,
                    });
                }
                Fields::Values(Values {
                    date: self.day.date,
                    entry_file,
                    entry_title,
                    rows,
                })
            }
            _ => return,
        };
        if let Some(hub) = &mut self.hub {
            hub.fields = Some(fields);
        }
    }

    pub(super) fn save_fields(&mut self, cx: &mut Context<Self>) {
        let Some(mut fields) = self.hub.as_mut().and_then(|hub| hub.fields.take()) else {
            return;
        };
        let result = match &mut fields {
            Fields::Definitions(fields) => fields.save(&self.data, cx).map(|()| "属性定义已保存。"),
            Fields::Values(values) => {
                let mut wrote = false;
                let result = self.save_property_values(values, &mut wrote, cx);
                if wrote {
                    self.refresh_marks();
                    self.changed_date(self.day.date, cx);
                }
                result.map(|()| {
                    if wrote {
                        "属性值已保存。"
                    } else {
                        "属性值没有修改。"
                    }
                })
            }
        };
        if let Some(hub) = &mut self.hub {
            hub.fields = Some(fields);
            let (feedback, warning) = match result {
                Ok(message) => (Some(message.to_owned()), None),
                Err(message) => (None, Some(message)),
            };
            hub.feedback = feedback;
            hub.warning = warning;
        }
        cx.notify();
    }

    fn save_property_values(
        &mut self,
        values: &mut Values,
        wrote: &mut bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.day.date != values.date {
            return Err("日期已更改，请重新打开属性填写界面。".into());
        }
        let mut changes = Vec::new();
        for (index, row) in values
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.dirty(cx))
        {
            if row.composing(cx) {
                return Err(format!("{} · 请先完成输入法组字。", row.field.name));
            }
            let value = row.value(cx, true);
            let normalized = value
                .as_deref()
                .map(|value| row.field.normalize_value(value))
                .transpose()
                .map_err(|err| format!("{} · {err}", row.field.name))?;
            changes.push((index, value, normalized));
        }
        for (index, value, normalized) in changes {
            let row = &mut values.rows[index];
            let result = match row.field.scope {
                PropertyScope::Day => {
                    self.data
                        .set_day_property(&mut self.day, &row.field, value.as_deref())
                }
                PropertyScope::Entry => {
                    let entry = self
                        .day
                        .entries
                        .iter_mut()
                        .find(|entry| Some(entry.name()) == values.entry_file.as_deref())
                        .ok_or_else(|| "日志已更改，请重新打开属性填写界面。".to_owned())?;
                    self.data
                        .set_entry_property(entry, &row.field, value.as_deref())
                }
            };
            result.map_err(|err| format!("{} 未保存 · {err}", row.field.name))?;
            row.saved(normalized, cx);
            *wrote = true;
        }
        Ok(())
    }

    pub(super) fn select_property_definition(
        &mut self,
        id: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(hub) = &mut self.hub
            && let Some(Fields::Definitions(fields)) = &mut hub.fields
        {
            if fields.selected == id {
                fields.name.read(cx).focus().clone().focus(w, cx);
                return;
            }
            if fields.dirty(cx) {
                hub.warning = Some("请先保存当前属性的修改，或放弃修改并返回。".into());
            } else {
                fields.select(id, cx);
                fields.name.read(cx).focus().clone().focus(w, cx);
                hub.warning = None;
                hub.feedback = None;
            }
            cx.notify();
        }
    }

    pub(super) fn edit_property_definition(
        &mut self,
        edit: impl FnOnce(&mut Definitions),
        cx: &mut Context<Self>,
    ) {
        if let Some(hub) = &mut self.hub
            && let Some(Fields::Definitions(fields)) = &mut hub.fields
        {
            edit(fields);
            hub.warning = None;
            hub.feedback = None;
            cx.notify();
        }
    }

    pub(super) fn edit_property_value(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut ValueControl),
        cx: &mut Context<Self>,
    ) {
        if let Some(hub) = &mut self.hub
            && let Some(Fields::Values(values)) = &mut hub.fields
            && let Some(row) = values.rows.get_mut(index)
        {
            edit(&mut row.control);
            hub.warning = None;
            hub.feedback = None;
            cx.notify();
        }
    }
}

fn field_input(
    placeholder: &'static str,
    value: &str,
    multiline: bool,
    w: &mut Window,
    cx: &mut Context<Journal>,
) -> Entity<TextInput> {
    let input = cx.new(|cx| {
        let mut input = TextInput::new(w, cx).placeholder(placeholder);
        if multiline {
            input = input.multi_line(2, 6);
        }
        input.set_text(value, cx);
        input
    });
    cx.subscribe(&input, |_, _, event, cx| {
        if matches!(event, InputEvent::Changed) {
            cx.notify();
        }
    })
    .detach();
    input
}
