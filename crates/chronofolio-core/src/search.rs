//! Literal search and UTF-8 offsets shared by the source reader, SQLite projection and UI.
use std::ops::Range;

/// Locale-independent Unicode case folding shared by the index, filters and highlights.
pub fn fold(text: &str) -> String {
    unicase::UniCase::new(text).to_folded_case()
}

pub fn first_match(text: &str, query: &str) -> Option<Range<usize>> {
    if query.is_empty() {
        return None;
    }
    if text.starts_with(query) {
        return Some(0..query.len());
    }
    let needle = fold(query);
    let start = fold(text).find(&needle)?;
    Some(source_range(text, start, needle.len()))
}

/// Expand a match that falls inside a case-fold expansion to the complete source scalar.
pub fn source_range(body: &str, match_start: usize, match_len: usize) -> Range<usize> {
    let match_end = match_start.saturating_add(match_len);
    let mut folded_pos = 0;
    let mut source_start = None;
    let mut offset = 0;
    while offset < body.len() {
        // Skip complete blocks before a distant hit without allocating per character.
        let end = body.floor_char_boundary((offset + 1024).min(body.len()));
        let chunk = &body[offset..end];
        let folded = fold(chunk);
        if folded_pos + folded.len() <= match_start {
            folded_pos += folded.len();
            offset = end;
            continue;
        }
        let unchanged = chunk.is_ascii() || chunk == folded;
        for (pos, ch) in chunk.char_indices() {
            let width = if unchanged || ch.is_ascii() {
                ch.len_utf8()
            } else {
                fold(&chunk[pos..pos + ch.len_utf8()]).len()
            };
            folded_pos += width;
            if folded_pos > match_start {
                source_start.get_or_insert(offset + pos);
            }
            if folded_pos >= match_end {
                return source_start.unwrap_or(offset + pos)..offset + pos + ch.len_utf8();
            }
        }
        offset = end;
    }
    source_start.unwrap_or(body.len())..body.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_case_folding_preserves_source_selection_across_chunks() {
        let mut body = "茶🍃İ".repeat(300);
        body.push_str(" ΟΣΑ Straße ﬃ 中文");
        for (query, expected) in [
            ("ΟΣ", "ΟΣ"),
            ("ος", "ΟΣ"),
            ("STRASSE", "Straße"),
            ("ss", "ß"),
            ("ff", "ﬃ"),
            ("中文", "中文"),
        ] {
            let hit = first_match(&body, query).unwrap();
            assert_eq!(&body[hit], expected);
        }
        assert_eq!(first_match("ß", "s"), Some(0..2));
    }

    #[test]
    fn locates_utf8_even_when_case_conversion_changes_byte_length() {
        let body = "沿湖🍃İSTANBUL\r\n水面出现银纹";
        for (query, matched) in [
            ("i", "İ"),
            ("stanbul", "STANBUL"),
            ("银纹", "银纹"),
            ("🍃İ", "🍃İ"),
            ("窄", ""),
        ] {
            assert_eq!(
                first_match(body, query)
                    .map(|r| &body[r])
                    .unwrap_or_default(),
                matched
            );
        }
        assert_eq!(first_match("HELLO hello", "hello"), Some(0..5));
        assert_eq!(first_match("abc", ""), None);
    }
}
