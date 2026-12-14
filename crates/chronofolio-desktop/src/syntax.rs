use std::{cell::RefCell, ops::Range};

use ely_core::forms::{Highlight, TextInput};
use gpui::{App, FontStyle, FontWeight, HighlightStyle, WeakEntity, rgb};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

const INK: u32 = 0x263c32;
const GREEN: u32 = 0x326448;
const MUTED: u32 = 0x687e70;
const SOFT: u32 = 0xe8f0e6;
const LINK: u32 = 0x276746;

type Span = (Range<usize>, Highlight);

// Ely 0.2 compares every span against every text run. Bound that work while keeping
// the region around the caret styled even at the end of a long, markup-heavy entry.
const LIVE_SPAN_LIMIT: usize = 512;

#[derive(Default)]
struct MarkdownCache {
    source: String,
    spans: Vec<Span>,
}

impl MarkdownCache {
    fn update(&mut self, source: &str) {
        if source != self.source {
            self.spans = markdown_spans(source);
            self.source.clear();
            self.source.push_str(source);
        }
    }

    fn near(&self, cursor: usize) -> &[Span] {
        if self.spans.len() <= LIVE_SPAN_LIMIT {
            return &self.spans;
        }
        let center = self.spans.partition_point(|(range, _)| range.end <= cursor);
        let start = center
            .saturating_sub(LIVE_SPAN_LIMIT / 2)
            .min(self.spans.len() - LIVE_SPAN_LIMIT);
        &self.spans[start..start + LIVE_SPAN_LIMIT]
    }
}

/// Color the raw source during layout without changing the editor's text or selection.
pub fn markdown_highlighter(editor: WeakEntity<TextInput>) -> impl Fn(&str, &App) -> Vec<Span> {
    let cache = RefCell::new(MarkdownCache::default());
    move |source, cx| {
        let mut cache = cache.borrow_mut();
        cache.update(source);
        if cache.spans.len() <= LIVE_SPAN_LIMIT {
            return cache.spans.clone();
        }
        // Ely calls this from request_layout and prepaint while already holding a
        // shared read of this field. Reading its caret uses the same immutable App.
        let cursor = editor.read_with(cx, |field, _| field.cursor()).unwrap_or(0);
        cache.near(cursor).to_vec()
    }
}

#[derive(Default)]
struct MarkdownSpans {
    spans: Vec<Span>,
    position: usize,
    style: Option<Highlight>,
    stack: Vec<(TagEnd, Option<Highlight>)>,
}

impl MarkdownSpans {
    fn write(&mut self, end: usize, style: Option<Highlight>) {
        if end <= self.position {
            return;
        }
        let start = std::mem::replace(&mut self.position, end);
        let Some(style) = style else { return };
        if let Some((last, previous)) = self.spans.last_mut()
            && last.end == start
            && *previous == style
        {
            last.end = end;
        } else {
            self.spans.push((start..end, style));
        }
    }

    fn mark(&mut self, range: Range<usize>, style: Highlight) {
        self.write(range.start, self.style);
        self.write(range.end, Some(style));
    }

    fn open(&mut self, range: Range<usize>, tag: TagEnd, style: Highlight) {
        self.mark(range, color(MUTED));
        self.stack.push((tag, self.style.replace(style)));
    }

    fn close(&mut self, tag: TagEnd, end: usize) {
        if self.stack.last().is_some_and(|(open, _)| *open == tag) {
            self.write(end, Some(color(MUTED)));
            self.style = self.stack.pop().and_then(|(_, style)| style);
        }
    }
}

fn color(rgb_value: u32) -> Highlight {
    Highlight::new(rgb(rgb_value).into())
}

fn markdown_spans(source: &str) -> Vec<Span> {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut events = Parser::new_ext(source, options).into_offset_iter();
    let mut output = MarkdownSpans::default();

    while let Some((event, range)) = events.next() {
        let raw = &source[range.clone()];
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let language = match kind {
                    CodeBlockKind::Fenced(info) => Some(info),
                    CodeBlockKind::Indented => None,
                };
                fenced_spans(
                    &mut output,
                    range,
                    raw,
                    language.as_deref(),
                    &mut events,
                    source,
                );
            }
            Event::Start(tag) => {
                let mut style = output.style.unwrap_or_else(|| color(INK));
                let marker_len = match tag {
                    Tag::Heading { level, .. } => {
                        style.color = rgb(GREEN).into();
                        style.weight = Some(match level {
                            HeadingLevel::H1 | HeadingLevel::H2 => FontWeight::BOLD,
                            _ => FontWeight::SEMIBOLD,
                        });
                        raw.bytes().take_while(|&byte| byte == b'#').count()
                    }
                    Tag::Emphasis => {
                        style.italic = true;
                        1
                    }
                    Tag::Strong => {
                        style.weight = Some(FontWeight::BOLD);
                        2
                    }
                    Tag::Strikethrough => {
                        style.strike = true;
                        if raw.starts_with("~~") { 2 } else { 1 }
                    }
                    Tag::Link { .. } | Tag::Image { .. } => {
                        style.color = rgb(LINK).into();
                        style.weight = Some(style.weight.unwrap_or(FontWeight::MEDIUM));
                        if raw.starts_with("![") { 2 } else { 1 }
                    }
                    Tag::Item => {
                        if let Some(len) = list_marker_len(raw) {
                            output.mark(range.start..range.start + len, color(MUTED));
                        }
                        continue;
                    }
                    Tag::BlockQuote(_) => {
                        if let Some(marker) = raw.find('>') {
                            let start = range.start + marker;
                            output.mark(start..start + 1, color(MUTED));
                        }
                        continue;
                    }
                    _ => continue,
                };
                output.open(range.start..range.start + marker_len, tag.to_end(), style);
            }
            Event::End(tag) => output.close(tag, range.end),
            Event::Code(_) => {
                let ticks = raw.bytes().take_while(|&byte| byte == b'`').count();
                let start = range.start + ticks;
                let end = range.end - ticks;
                let inline = Highlight {
                    color: rgb(GREEN).into(),
                    background: Some(rgb(SOFT).into()),
                    ..output.style.unwrap_or_else(|| color(INK))
                };
                output.mark(range.start..start, color(MUTED));
                output.mark(start..end, inline);
                output.mark(end..range.end, color(MUTED));
            }
            Event::TaskListMarker(checked) => {
                output.mark(
                    range,
                    Highlight {
                        weight: Some(FontWeight::BOLD),
                        background: checked.then(|| rgb(SOFT).into()),
                        ..color(if checked { GREEN } else { MUTED })
                    },
                );
            }
            Event::Rule | Event::InlineHtml(_) | Event::Html(_) => output.mark(range, color(MUTED)),
            Event::Text(_) | Event::SoftBreak | Event::HardBreak => {
                output.write(range.end, output.style);
            }
            _ => {}
        }
    }
    output.spans
}

fn list_marker_len(raw: &str) -> Option<usize> {
    let raw = raw.as_bytes();
    if matches!(raw.first(), Some(b'-' | b'+' | b'*')) {
        return Some(1);
    }
    let digits = raw.iter().take_while(|byte| byte.is_ascii_digit()).count();
    (digits > 0 && matches!(raw.get(digits), Some(b'.' | b')'))).then_some(digits + 1)
}

fn fenced_spans<'a>(
    output: &mut MarkdownSpans,
    range: Range<usize>,
    raw: &str,
    info: Option<&str>,
    events: &mut impl Iterator<Item = (Event<'a>, Range<usize>)>,
    source: &str,
) {
    let mut body_end = range.start;
    if info.is_some() {
        body_end += raw.find(['\r', '\n']).unwrap_or(raw.len());
        output.mark(range.start..body_end, color(MUTED));
    }
    let language = info.and_then(Language::from_info);
    let mut code = String::new();
    let mut mappings = Vec::new();
    for (event, raw_range) in events {
        match event {
            Event::Text(text) => {
                body_end = body_end.max(raw_range.end);
                if language.is_some() {
                    // Pulldown removes structural prefixes and CRs and can emit
                    // synthetic blanks. Only map bytes it preserved verbatim.
                    if source.get(raw_range.clone()) == Some(text.as_ref()) {
                        mappings.push((code.len()..code.len() + text.len(), raw_range.start));
                    }
                    code.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => break,
            _ => {}
        }
    }
    if let Some(language) = language {
        let mut mappings = mappings.into_iter().peekable();
        for (token_range, token) in tokens(&code, language) {
            while let Some((code_range, raw_start)) = mappings.peek() {
                if code_range.start >= token_range.end {
                    break;
                }
                let start = token_range.start.max(code_range.start);
                let end = token_range.end.min(code_range.end);
                if start < end {
                    let raw_start = raw_start + (start - code_range.start);
                    output.mark(raw_start..raw_start + (end - start), token.editor());
                }
                if code_range.end > token_range.end {
                    break;
                }
                mappings.next();
            }
        }
    }
    if info.is_some() {
        let tail = source[body_end..range.end].trim_end_matches([' ', '\t', '\r', '\n']);
        let fence = raw.as_bytes()[0];
        let count = tail.bytes().rev().take_while(|&byte| byte == fence).count();
        if count >= 3 {
            let end = body_end + tail.len();
            output.mark(end - count..end, color(MUTED));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    Rust,
    Python,
    JavaScript,
    Json,
    Jsonc,
    Shell,
    Toml,
    Yaml,
    Sql,
    CFamily,
    Css,
}

impl Language {
    fn from_info(info: &str) -> Option<Self> {
        let name = info.split_whitespace().next()?.to_ascii_lowercase();
        Some(match name.as_str() {
            "rs" | "rust" => Self::Rust,
            "py" | "python" | "python3" => Self::Python,
            "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" => Self::JavaScript,
            "json" => Self::Json,
            "jsonc" | "json5" => Self::Jsonc,
            "sh" | "shell" | "bash" | "zsh" | "fish" => Self::Shell,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "sql" => Self::Sql,
            "c" | "h" | "cpp" | "c++" | "csharp" | "cs" | "java" | "go" | "swift" => Self::CFamily,
            "css" => Self::Css,
            _ => return None,
        })
    }

    fn is_keyword(self, word: &str) -> bool {
        let terms = match self {
            Self::Rust => {
                "as async await break const continue crate dyn else enum extern false fn for if \
                 impl in let loop match mod move mut pub ref return self Self static struct super \
                 trait true type unsafe use where while"
            }
            Self::Python => {
                "and as assert async await break case class continue def del elif else except \
                 False finally for from global if import in is lambda match None nonlocal not or \
                 pass raise return True try while with yield"
            }
            Self::JavaScript => {
                "as async await break case catch class const continue default delete do else \
                 enum export extends false finally for from function if implements import in \
                 instanceof interface let new null of private protected public return static \
                 super switch this throw true try type typeof undefined var void while yield"
            }
            Self::Json | Self::Jsonc | Self::Toml => "true false null",
            Self::Shell => {
                "case do done elif else esac exit export fi for function if in local readonly \
                 return select set then time until unset while"
            }
            Self::Yaml => "true false null yes no on off",
            Self::Sql => {
                "alter and as asc begin between by case create cross delete desc distinct drop \
                 else end exists false from group having in inner insert into is join left like \
                 limit not null on or order outer right select set table then true union update \
                 values when where with"
            }
            Self::CFamily => {
                "auto bool break case char class const continue default defer do double else enum \
                 extends false float for func if import int interface long namespace new null \
                 package private protected public return short signed static struct switch this \
                 throw true try typedef unsigned using var void while"
            }
            Self::Css => "important inherit initial none unset",
        };
        if matches!(self, Self::Sql | Self::Yaml | Self::Css) {
            terms
                .split_ascii_whitespace()
                .any(|term| word.eq_ignore_ascii_case(term))
        } else {
            terms.split_ascii_whitespace().any(|term| word == term)
        }
    }

    fn comment_len(self, input: &str, preceded_by_separator: bool) -> Option<usize> {
        let line_start = match self {
            Self::Rust | Self::JavaScript | Self::Jsonc | Self::CFamily => "//",
            Self::Python | Self::Toml => "#",
            Self::Shell | Self::Yaml if preceded_by_separator => "#",
            Self::Sql => "--",
            _ => "",
        };
        if !line_start.is_empty() && input.starts_with(line_start) {
            return Some(input.find(['\r', '\n']).unwrap_or(input.len()));
        }
        if matches!(
            self,
            Self::Rust | Self::JavaScript | Self::Jsonc | Self::Sql | Self::CFamily | Self::Css
        ) && input.starts_with("/*")
        {
            return Some(block_comment_len(input, self == Self::Rust));
        }
        None
    }

    fn string_len(self, input: &str) -> Option<usize> {
        if self == Self::Rust
            && let Some(len) = rust_raw_string_len(input)
        {
            return Some(len);
        }
        let quote = *input.as_bytes().first()?;
        match quote {
            b'\'' if self == Self::Rust => {
                let tail = &input[1..];
                let first = tail.chars().next()?;
                if first == '\\' {
                    let end = quoted_len(input, 1, true, false, false);
                    return (input.as_bytes().get(end - 1) == Some(&b'\'') && end > 2)
                        .then_some(end);
                }
                // A lone apostrophe before a Rust lifetime is not a quote.
                return (first != '\n' && tail[first.len_utf8()..].starts_with('\''))
                    .then_some(first.len_utf8() + 2);
            }
            b'\'' if self == Self::Json => return None,
            b'\'' | b'"' => {}
            b'`' if matches!(self, Self::JavaScript | Self::Shell | Self::Sql) => {}
            _ => return None,
        }
        let triple =
            matches!(self, Self::Python | Self::Toml) && input.as_bytes().starts_with(&[quote; 3]);
        let multiline = triple
            || matches!(self, Self::Shell | Self::Sql)
            || self == Self::Rust && quote == b'"'
            || self == Self::JavaScript && quote == b'`';
        let escaped =
            !(self == Self::Sql || quote == b'\'' && matches!(self, Self::Shell | Self::Toml));
        Some(quoted_len(
            input,
            if triple { 3 } else { 1 },
            escaped,
            multiline,
            self == Self::Sql,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Comment,
    String,
    Number,
    Keyword,
}

impl Token {
    fn color(self) -> u32 {
        match self {
            Self::Comment => MUTED,
            Self::String => 0x35683e,
            Self::Number => 0x895729,
            Self::Keyword => 0x435479,
        }
    }

    fn editor(self) -> Highlight {
        Highlight {
            italic: self == Self::Comment,
            weight: (self == Self::Keyword).then_some(FontWeight::SEMIBOLD),
            ..color(self.color())
        }
    }

    fn preview(self) -> HighlightStyle {
        HighlightStyle {
            color: Some(rgb(self.color()).into()),
            font_style: (self == Self::Comment).then_some(FontStyle::Italic),
            font_weight: (self == Self::Keyword).then_some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        }
    }
}

/// Syntax ranges for the exact UTF-8 text shown by a fenced-code preview.
pub fn code_highlights(source: &str, language: &str) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(language) = Language::from_info(language) else {
        return Vec::new();
    };
    tokens(source, language)
        .map(|(range, token)| (range, token.preview()))
        .collect()
}

fn tokens(source: &str, language: Language) -> impl Iterator<Item = (Range<usize>, Token)> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        while let Some(first) = source[offset..].chars().next() {
            let remaining = &source[offset..];
            let separator = offset == 0
                || source.as_bytes()[offset - 1].is_ascii_whitespace()
                || b";|&()".contains(&source.as_bytes()[offset - 1]);
            let (len, token) = if let Some(len) = language.comment_len(remaining, separator) {
                (len, Some(Token::Comment))
            } else if let Some(len) = language.string_len(remaining) {
                (len, Some(Token::String))
            } else if let Some(len) = number_len(remaining, language) {
                (len, Some(Token::Number))
            } else if first.is_alphabetic() || matches!(first, '_' | '$') {
                let len = remaining
                    .char_indices()
                    .find(|&(_, ch)| !ch.is_alphanumeric() && !matches!(ch, '_' | '$'))
                    .map_or(remaining.len(), |(ix, _)| ix);
                (
                    len,
                    language
                        .is_keyword(&remaining[..len])
                        .then_some(Token::Keyword),
                )
            } else {
                (first.len_utf8(), None)
            };
            let start = offset;
            offset += len;
            if let Some(token) = token {
                return Some((start..offset, token));
            }
        }
        None
    })
}

fn block_comment_len(input: &str, nested: bool) -> usize {
    let bytes = input.as_bytes();
    let mut depth = 1;
    let mut cursor = 2;
    while let Some(pair) = bytes.get(cursor..cursor + 2) {
        match pair {
            b"*/" => {
                depth -= 1;
                cursor += 2;
                if depth == 0 {
                    return cursor;
                }
            }
            b"/*" if nested => {
                depth += 1;
                cursor += 2;
            }
            _ => cursor += 1,
        }
    }
    input.len()
}

fn rust_raw_string_len(input: &str) -> Option<usize> {
    let prefix = input
        .strip_prefix("br")
        .or_else(|| input.strip_prefix('r'))?;
    let hashes = prefix.bytes().take_while(|&byte| byte == b'#').count();
    let body = prefix[hashes..].strip_prefix('"')?;
    let start = input.len() - body.len();
    let end = body.match_indices('"').find_map(|(index, _)| {
        let after = index + 1;
        let suffix = body.as_bytes().get(after..after + hashes)?;
        suffix
            .iter()
            .all(|&byte| byte == b'#')
            .then_some(start + after + hashes)
    });
    Some(end.unwrap_or(input.len()))
}

fn quoted_len(input: &str, width: usize, escaped: bool, multiline: bool, doubled: bool) -> usize {
    let bytes = input.as_bytes();
    let delimiter = &bytes[..width];
    let mut cursor = width;
    while cursor < bytes.len() {
        if bytes[cursor..].starts_with(delimiter) {
            cursor += width;
            if doubled && bytes[cursor..].starts_with(delimiter) {
                cursor += width;
            } else {
                return cursor;
            }
        } else if escaped && bytes[cursor] == b'\\' {
            cursor += 2;
        } else if !multiline && matches!(bytes[cursor], b'\n' | b'\r') {
            return cursor;
        } else {
            cursor += 1;
        }
    }
    bytes.len()
}

fn number_len(input: &str, language: Language) -> Option<usize> {
    let bytes = input.as_bytes();
    let negative_json = language == Language::Json && bytes.first() == Some(&b'-');
    let start = usize::from(negative_json);
    let digits = |start: usize| {
        bytes[start..]
            .iter()
            .take_while(|byte| {
                byte.is_ascii_digit() || language != Language::Json && **byte == b'_'
            })
            .count()
    };
    if bytes.get(start).is_some_and(u8::is_ascii_digit) {
        if language != Language::Json && bytes.starts_with(b"0") {
            let radix = match bytes.get(1) {
                Some(b'b' | b'B') => 2,
                Some(b'o' | b'O') => 8,
                Some(b'x' | b'X') => 16,
                _ => 0,
            };
            if radix != 0 {
                let len = bytes[2..]
                    .iter()
                    .take_while(|&&byte| byte == b'_' || (byte as char).is_digit(radix))
                    .count();
                if len > 0 {
                    return Some(2 + len);
                }
            }
        }
    } else if language == Language::Json
        || bytes.first() != Some(&b'.')
        || !bytes.get(1).is_some_and(u8::is_ascii_digit)
    {
        return None;
    }
    let mut end = start + digits(start);
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1 + digits(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let exponent = end
            + if matches!(bytes.get(end + 1), Some(b'-' | b'+')) {
                2
            } else {
                1
            };
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            end = exponent + digits(exponent);
        }
    }
    Some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style_at(source: &str, spans: &[Span], text: &str) -> Highlight {
        let start = source
            .find(text)
            .expect("test text is in the original source");
        spans
            .iter()
            .find(|(range, _)| range.start <= start && start + text.len() <= range.end)
            .expect("whole source fragment has one style")
            .1
    }

    fn assert_byte_ranges<T>(source: &str, spans: &[(Range<usize>, T)]) {
        let mut last = 0;
        for (range, _) in spans {
            assert!(last <= range.start && range.start < range.end);
            assert!(source.get(range.clone()).is_some(), "{range:?}");
            last = range.end;
        }
    }

    fn lex<'a>(source: &'a str, language: &str) -> Vec<(&'a str, Token)> {
        let dialect = Language::from_info(language).unwrap();
        let spans = tokens(source, dialect).collect::<Vec<_>>();
        assert_byte_ranges(source, &spans);
        spans
            .into_iter()
            .map(|(range, token)| (&source[range], token))
            .collect()
    }

    #[test]
    fn markdown_styles_nested_unicode_without_changing_raw_punctuation() {
        let source = "# 记录 ***强调🙂*** [例子](https://x) ` 中文 ` ###\r\n\r\n- [x] ~~结束~~\r\n\r\n下划线标题\r\n===\r\n";
        let spans = markdown_spans(source);
        assert_byte_ranges(source, &spans);

        assert_eq!(style_at(source, &spans, "#").color, color(MUTED).color);
        let heading = style_at(source, &spans, "记录");
        assert_eq!(heading.weight, Some(FontWeight::BOLD));
        assert_eq!(heading.color, color(GREEN).color);
        let emphasis = style_at(source, &spans, "强调🙂");
        assert_eq!(emphasis.weight, Some(FontWeight::BOLD));
        assert!(emphasis.italic);
        assert_eq!(style_at(source, &spans, "例子").color, color(LINK).color);
        assert_eq!(
            style_at(source, &spans, "https://x").color,
            color(MUTED).color
        );
        assert!(style_at(source, &spans, " 中文 ").background.is_some());
        assert!(style_at(source, &spans, "[x]").background.is_some());
        assert!(style_at(source, &spans, "结束").strike);
        assert_eq!(
            style_at(source, &spans, "下划线标题").weight,
            Some(FontWeight::BOLD)
        );
        assert_eq!(style_at(source, &spans, "===").color, color(MUTED).color);
    }

    #[test]
    fn fenced_highlights_map_multiline_tokens_to_nested_crlf_source() {
        let source = "> ~~~~rust linenos\r\n> /* 注释\r\n> 跨行 */ let x = 42;\r\n> ~~~~\r\n\r\n```unknown\n- [x] **literal**\n```\n";
        let spans = markdown_spans(source);
        assert_byte_ranges(source, &spans);

        assert_eq!(
            style_at(source, &spans, "~~~~rust linenos").color,
            color(MUTED).color
        );
        assert!(style_at(source, &spans, "/* 注释").italic);
        assert!(style_at(source, &spans, "跨行 */").italic);
        assert_eq!(style_at(source, &spans, "let"), Token::Keyword.editor());
        assert_eq!(style_at(source, &spans, "42"), Token::Number.editor());
        let literal = source.find("[x]").unwrap();
        assert!(!spans.iter().any(|(range, _)| range.contains(&literal)));
    }

    #[test]
    fn in_progress_markup_and_fences_keep_utf8_ranges_valid() {
        for source in [
            "中文*未闭合🌱",
            "[标题🙂](未闭合",
            "```python\nx = '未闭合",
            "  ```python\r# 注释\r  n = 42\r  ```",
            "> ```rust\n>\t/* 📝\n>\t中文 */\n> ```",
            "- ```json\n  \t{\"中文\":42}\n  ```",
        ] {
            let spans = markdown_spans(source);
            assert_byte_ranges(source, &spans);
            if source.contains("42") && source.contains('\n') {
                assert_eq!(style_at(source, &spans, "42"), Token::Number.editor());
            }
        }
    }

    #[test]
    fn common_fence_dialects_use_one_lexer_for_editor_and_preview() {
        assert_eq!(
            lex(
                "let x: &'a str = r#\"字 \\\"\"#; '中'; /* a /* b */ c */ 0xff",
                "rust no_run"
            ),
            [
                ("let", Token::Keyword),
                ("r#\"字 \\\"\"#", Token::String),
                ("'中'", Token::String),
                ("/* a /* b */ c */", Token::Comment),
                ("0xff", Token::Number),
            ],
        );
        assert_eq!(
            lex(
                "def f():\n  x = '''汉\n文 # 字符串''' # 注释\n  return 1.2e-3",
                "py"
            ),
            [
                ("def", Token::Keyword),
                ("'''汉\n文 # 字符串'''", Token::String),
                ("# 注释", Token::Comment),
                ("return", Token::Keyword),
                ("1.2e-3", Token::Number),
            ],
        );
        assert_eq!(
            lex(
                "const value = `a // 🦀`; // 注释\nlet n = .5;",
                "TypeScript"
            ),
            [
                ("const", Token::Keyword),
                ("`a // 🦀`", Token::String),
                ("// 注释", Token::Comment),
                ("let", Token::Keyword),
                (".5", Token::Number),
            ],
        );
        assert_eq!(
            lex(
                "echo 字#literal '# literal' # comment\nexport VALUE=12",
                "bash"
            ),
            [
                ("'# literal'", Token::String),
                ("# comment", Token::Comment),
                ("export", Token::Keyword),
                ("12", Token::Number),
            ],
        );
        let json = "{\"金额\":-1.2E+3,\"active\":true}";
        let preview = code_highlights(json, "JSON");
        assert_byte_ranges(json, &preview);
        let preview = preview
            .into_iter()
            .map(|(range, style)| (&json[range], style))
            .collect::<Vec<_>>();
        assert_eq!(preview[1], ("-1.2E+3", Token::Number.preview()));
        assert_eq!(preview[3], ("true", Token::Keyword.preview()));
        assert!(code_highlights("let x = 2", "unexpected").is_empty());
    }

    #[test]
    fn live_span_budget_follows_the_caret_through_long_entries() {
        let mut source = "# 标题🙂\n\n段落有 **重点**、`代码` 和 [链接](uri)。\n\n".repeat(3_000);
        source.push_str("# 结尾");
        let mut cache = MarkdownCache::default();
        cache.update(&source);
        assert_byte_ranges(&source, &cache.spans);
        assert!(cache.spans.len() > 10 * LIVE_SPAN_LIMIT);
        let first_page = cache.near(0);
        let last_page = cache.near(source.len());
        assert_eq!(first_page.len(), LIVE_SPAN_LIMIT);
        assert_eq!(last_page.len(), LIVE_SPAN_LIMIT);
        assert_eq!(first_page[0].0.start, 0);
        assert_eq!(last_page.last().unwrap().0.end, source.len());
        assert_eq!(
            style_at(&source, last_page, "结尾").weight,
            Some(FontWeight::BOLD)
        );

        source.push_str("追加");
        cache.update(&source);
        assert_eq!(cache.near(source.len()).last().unwrap().0.end, source.len());
        assert_eq!(cache.source, source);
    }
}
