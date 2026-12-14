//! ChronoFolio journal domain.

pub mod search;
pub mod tasks;

use chrono::{Datelike, NaiveDate, TimeDelta};

/// Expand only tokens in the original Markdown. Inserted values are literal.
pub fn expand_template(mut source: &str, date: NaiveDate, time: &str, notebook: &str) -> String {
    let mut body = String::with_capacity(source.len());
    while let Some((prefix, rest)) = source.split_once("{{") {
        body.push_str(prefix);
        let Some((key, tail)) = rest.split_once("}}") else {
            body.push_str("{{");
            body.push_str(rest);
            return body;
        };
        match key {
            "date" => body.push_str(&date.to_string()),
            "time" => body.push_str(time),
            "notebook" => body.push_str(notebook),
            _ => {
                body.push_str("{{");
                body.push_str(key);
                body.push_str("}}");
            }
        }
        source = tail;
    }
    body.push_str(source);
    body
}

#[test]
fn expands_record_context_once_across_leap_day() {
    for day in ["2024-02-29", "2024-03-01"] {
        let text = expand_template(
            "# {{date}} 复盘\r\n{{notebook}} · {{time}} {{date}}{{未知}} {{",
            day.parse().unwrap(),
            "00:05",
            "工作{{date}}",
        );
        assert_eq!(
            text,
            format!("# {day} 复盘\r\n工作{{{{date}}}} · 00:05 {day}{{{{未知}}}} {{{{")
        );
        assert_eq!(draft_title(&text), format!("{day} 复盘"));
    }
}

/// Monday-first grid, including adjacent months to keep navigation stationary.
pub fn calendar(month: NaiveDate) -> [Option<NaiveDate>; 42] {
    let first = month.with_day(1).unwrap();
    let offset = i64::from(first.weekday().num_days_from_monday());
    std::array::from_fn(|i| first.checked_add_signed(TimeDelta::days(i as i64 - offset)))
}

#[test]
fn weeks_cross_year_and_leap_day() {
    let jan = calendar(NaiveDate::from_ymd_opt(2026, 1, 12).unwrap());
    assert_eq!(jan[0], NaiveDate::from_ymd_opt(2025, 12, 29));
    let feb = calendar(NaiveDate::from_ymd_opt(2024, 2, 1).unwrap());
    assert_eq!(feb[31], NaiveDate::from_ymd_opt(2024, 2, 29));
}

pub fn draft_title(text: &str) -> &str {
    text.lines()
        .map(|line| line.trim().trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
        .unwrap_or("未命名草稿")
}

#[test]
fn title_uses_first_content_line() {
    assert_eq!(draft_title(" \r\n## 日有页 🍃\n正文"), "日有页 🍃");
    assert_eq!(draft_title("   "), "未命名草稿");
}
