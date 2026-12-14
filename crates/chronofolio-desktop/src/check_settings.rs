use super::*;
use crate::fields::{Fields, ValueControl};

const DAY_NUMBER: &str = "adbc1e97-28ce-43d6-996a-cc7bec327b78";
const ENTRY_BOOL: &str = "cded2f51-3643-4639-8a64-9b5fb6445686";

/// Bridges native smoke keys to app actions and keeps Win32 modifier events off the desktop.
pub(super) fn key(this: &mut Journal, key: &str, w: &mut Window, cx: &mut Context<Journal>) {
    let page = this.hub.as_ref().map(|hub| hub.page);
    match (key, page) {
        ("f15", None) => dispatch("ctrl-,", w, cx),
        ("f15", Some(Page::Settings)) => this.edit_prefs(cx, |prefs| {
            prefs.quick_target = QuickTarget::Independent;
            prefs.autosave_ms = 2000;
        }),
        ("f16", None) => dispatch("ctrl-shift-p", w, cx),
        ("f16", Some(Page::Values)) => stage_values(this, w, cx),
        ("f17", Some(_)) if this.hub_dirty(cx) => this.exit_hub(true, w, cx),
        ("f17", Some(Page::Values)) => this.show_page(Page::Fields, w, cx),
        ("f17", Some(Page::Fields)) => this.select_property_definition(None, w, cx),
        ("f17", None) => dispatch("ctrl-s", w, cx),
        _ => {}
    }
}

fn dispatch(keystroke: &'static str, w: &mut Window, cx: &mut Context<Journal>) {
    w.defer(cx, move |w, cx| {
        w.dispatch_keystroke(Keystroke::parse(keystroke).unwrap(), cx);
    });
}

fn stage_values(this: &mut Journal, w: &mut Window, cx: &mut Context<Journal>) {
    let Some(Fields::Values(values)) = this.hub.as_ref().and_then(|hub| hub.fields.as_ref()) else {
        return;
    };
    let number = values.rows.iter().enumerate().find_map(|(index, row)| {
        if row.field.id == DAY_NUMBER
            && let ValueControl::Input { input, present } = &row.control
            && !present
        {
            return Some((index, input.clone()));
        }
        None
    });
    let boolean = values
        .rows
        .iter()
        .position(|row| row.field.id == ENTRY_BOOL);
    if let Some(index) = boolean {
        this.edit_property_value(
            index,
            |control| *control = ValueControl::Choice(Some("false".into())),
            cx,
        );
    }
    if let Some((index, input)) = number {
        this.edit_property_value(
            index,
            |control| {
                if let ValueControl::Input { present, .. } = control {
                    *present = true;
                }
            },
            cx,
        );
        input.read(cx).focus().clone().focus(w, cx);
    }
}
