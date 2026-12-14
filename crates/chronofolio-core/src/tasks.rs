//! Task markers in a journal's Markdown body.

use pulldown_cmark::{Event, Options, Parser};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Task {
    /// One-based source line within the Markdown body.
    pub line: usize,
    /// Trimmed Markdown following the marker on its source line.
    pub label: String,
    pub done: bool,
    /// UTF-8 byte offset of the opening bracket of the three-byte marker.
    pub offset: usize,
    /// SHA-256 of the exact Markdown body from which the marker was extracted.
    pub revision: [u8; 32],
}

/// Extract Markdown task markers in source order.
pub fn extract(body: &str) -> Vec<Task> {
    let mut revision = None;
    let mut line = 1;
    let mut line_endings = body
        .match_indices(['\r', '\n'])
        .filter(|&(offset, ending)| {
            ending == "\n" || body.as_bytes().get(offset + 1) != Some(&b'\n')
        })
        .peekable();

    markers(body)
        .map(|(offset, done)| {
            while line_endings.next_if(|&(end, _)| end < offset).is_some() {
                line += 1;
            }
            let label = body[offset + 3..]
                .split(['\r', '\n'])
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned();
            Task {
                line,
                label,
                done,
                offset,
                revision: *revision.get_or_insert_with(|| body_revision(body)),
            }
        })
        .collect()
}

/// Change a task's marker in its original revision, preserving all other bytes.
pub fn toggle(body: &str, task: &Task) -> Option<String> {
    if task.revision != body_revision(body)
        || !markers(body).any(|marker| marker == (task.offset, task.done))
    {
        return None;
    }

    let mut updated = body.to_owned();
    let replacement = if task.done { " " } else { "x" };
    updated.replace_range(task.offset + 1..task.offset + 2, replacement);
    Some(updated)
}

fn markers(body: &str) -> impl Iterator<Item = (usize, bool)> + '_ {
    let markdown = body.strip_prefix('\u{feff}').unwrap_or(body);
    let start = body.len() - markdown.len();
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    Parser::new_ext(markdown, options)
        .into_offset_iter()
        .filter_map(move |(event, range)| {
            let Event::TaskListMarker(done) = event else {
                return None;
            };
            // The event range can include indentation before the brackets.
            let offset = range.end.checked_sub(3)?;
            match markdown.as_bytes().get(offset..range.end)? {
                [b'[', b'x' | b'X', b']'] if done => Some((start + offset, true)),
                [b'[', b' ' | b'\t' | 0x0b | 0x0c, b']'] if !done => Some((start + offset, false)),
                _ => None,
            }
        })
}

fn body_revision(body: &str) -> [u8; 32] {
    Sha256::digest(body.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_nested_and_quoted_tasks_but_skips_examples() {
        let body = "# 计划\n\n\
                    - [ ] 日常 🍃\n\
                    \x20 - [X] 子项目\n\
                    > 1. [x] 引用\n\
                    >    - [ ] 嵌套引用\n\n\
                    普通文本 [ ]\n\
                    `- [ ] 行内代码`\n\n\
                    ````md\n\
                    - [ ] 围栏示例\n\
                    ```\n\
                    - [ ] 仍在围栏中\n\
                    ````\n\n\
                    \x20   - [ ] 缩进代码\n\n\
                    > ~~~\n\
                    > - [ ] 引用代码\n\
                    > ~~~\n\n\
                    + \\[ ] 转义\n\
                    + [x]无分隔符\n\
                    + [ ] **保留标记**  \n";
        let tasks = extract(body);
        let rows: Vec<_> = tasks
            .iter()
            .map(|task| (task.line, task.label.as_str(), task.done))
            .collect();
        assert_eq!(
            rows,
            [
                (3, "日常 🍃", false),
                (4, "子项目", true),
                (5, "引用", true),
                (6, "嵌套引用", false),
                (25, "**保留标记**", false),
            ]
        );
        for task in tasks {
            assert!(matches!(
                &body[task.offset..task.offset + 3],
                "[ ]" | "[x]" | "[X]"
            ));
        }
    }

    #[test]
    fn toggles_only_one_marker_with_bom_unicode_and_original_line_endings() {
        let body = "\u{feff}- [ ] 开始 🍃\r\n\r* [X] 检查\n* [ ] 结束";
        let tasks = extract(body);
        assert_eq!(
            tasks.iter().map(|task| task.line).collect::<Vec<_>>(),
            [1, 3, 4]
        );
        assert_eq!(tasks[0].offset, "\u{feff}- ".len());
        assert_eq!(tasks[1].offset, body.find("[X]").unwrap());
        assert_eq!(
            toggle(body, &tasks[1]).as_deref(),
            Some("\u{feff}- [ ] 开始 🍃\r\n\r* [ ] 检查\n* [ ] 结束")
        );
        assert_eq!(
            toggle(body, &tasks[2]).as_deref(),
            Some("\u{feff}- [ ] 开始 🍃\r\n\r* [X] 检查\n* [x] 结束")
        );
    }

    #[test]
    fn keeps_bracket_offsets_with_noncanonical_spacing_and_empty_labels() {
        let body = "  -   [\t]  first\r\n  - [ ]\r\n";
        let tasks = extract(body);
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].offset, body.find('[').unwrap());
        assert_eq!(tasks[0].label, "first");
        assert_eq!(tasks[1].offset, body.rfind('[').unwrap());
        assert!(tasks[1].label.is_empty());
        assert_eq!(
            toggle(body, &tasks[0]).as_deref(),
            Some("  -   [x]  first\r\n  - [ ]\r\n")
        );
    }

    #[test]
    fn rejects_stale_positions_including_duplicated_tasks() {
        let body = "- [ ] first\n- [ ] same\n- [ ] same\n";
        let tasks = extract(body);
        let selected = &tasks[1];
        assert_eq!(
            toggle(body, selected).as_deref(),
            Some("- [ ] first\n- [x] same\n- [ ] same\n")
        );
        for edited in [
            "- [ ] first\n- [ ] same\n",
            "- [ ] first\n- [x] same\n- [ ] same\n",
            "- [ ] first\n- [ ] same\n- [ ] same\n- [ ] same\n",
            "- [ ] other\n- [ ] same\n- [ ] same\n",
        ] {
            assert_eq!(toggle(edited, selected), None);
        }
    }

    #[test]
    fn rejects_invalid_marker_offset_and_state_for_a_valid_revision() {
        let body = "- [ ] real\n\n```md\n- [ ] example\n```";
        let mut task = extract(body).pop().unwrap();
        task.done = true;
        assert_eq!(toggle(body, &task), None);
        task.done = false;
        task.offset = body.rfind("[ ]").unwrap();
        assert_eq!(toggle(body, &task), None);
        task.offset = usize::MAX;
        assert_eq!(toggle(body, &task), None);
    }

    #[test]
    fn extracts_many_tasks_with_byte_offsets_and_line_numbers() {
        let row = "- [ ] 同名 🍃\r\n";
        let body = row.repeat(10_000);
        let tasks = extract(&body);
        assert_eq!(tasks.len(), 10_000);
        for (index, task) in tasks.iter().enumerate() {
            assert_eq!(task.line, index + 1);
            assert_eq!(task.offset, row.len() * index + 2);
            assert_eq!(task.revision, tasks[0].revision);
        }
    }
}
