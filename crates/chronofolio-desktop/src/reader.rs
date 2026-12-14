use std::{
    cell::RefCell,
    collections::HashMap,
    iter::Peekable,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::NaiveDate;
use chronofolio_storage::{Attachment, DataDir};
use gpui::{
    Context, Div, EntityId, FontStyle, FontWeight, HighlightStyle, InteractiveElement, ObjectFit,
    ParentElement, SharedString, StatefulInteractiveElement, StrikethroughStyle, Styled,
    StyledImage, StyledText, UnderlineStyle, WeakEntity, div, img, px, rgb,
};
use pulldown_cmark::{Event, HeadingLevel, OffsetIter, Options, Parser, Tag, TagEnd};

use crate::Journal;

const INK: u32 = 0x263c32;
const GREEN: u32 = 0x326448;
const MUTED: u32 = 0x687e70;
const LINE: u32 = 0xd8e5d9;
const SOFT: u32 = 0xf0f4ed;
const MAX_BLOCK_DEPTH: usize = 24;
const MAX_CACHED_FILES: usize = 128;
const FILE_CACHE_TTL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Marker {
    offset: usize,
    done: bool,
}

#[derive(Default)]
struct Inline {
    text: String,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    code: Vec<Range<usize>>,
    task: Option<Marker>,
    files: Vec<(String, bool)>,
}

impl Inline {
    fn push(&mut self, text: &str, style: HighlightStyle, code: bool) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let range = start..self.text.len();
        if style != HighlightStyle::default() {
            self.highlights.push((range.clone(), style));
        }
        if code {
            self.code.push(range);
        }
    }

    fn render(&self) -> StyledText {
        StyledText::new(self.text.clone())
            .with_highlights(self.highlights.iter().cloned())
            .with_font_family_overrides(
                self.code
                    .iter()
                    .cloned()
                    .map(|range| (range, SharedString::from("Consolas"))),
            )
    }
}

struct Item {
    task: Option<Marker>,
    blocks: Vec<Block>,
}

enum Block {
    Paragraph(Inline),
    Heading(HeadingLevel, Inline),
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Item>),
    Code(SharedString, Vec<(Range<usize>, HighlightStyle)>),
    Plain(String),
    Rule,
}

type Events<'a> = Peekable<OffsetIter<'a>>;

fn parse(text: &str) -> Vec<Block> {
    let markdown = text.strip_prefix('\u{feff}').unwrap_or(text);
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut events = Parser::new_ext(markdown, options)
        .into_offset_iter()
        .peekable();
    parse_blocks(&mut events, markdown, text.len() - markdown.len(), None, 0)
}

fn parse_blocks(
    events: &mut Events<'_>,
    markdown: &str,
    source_start: usize,
    end: Option<TagEnd>,
    depth: usize,
) -> Vec<Block> {
    let mut blocks = Vec::new();
    while let Some((event, range)) = events.peek() {
        let block = match event {
            Event::End(tag) if Some(*tag) == end => {
                events.next();
                break;
            }
            Event::Start(Tag::Paragraph | Tag::HtmlBlock) => {
                events.next();
                let text = parse_inline(events, source_start).unwrap_or_default();
                events.next();
                Block::Paragraph(text)
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let level = *level;
                events.next();
                let text = parse_inline(events, source_start).unwrap_or_default();
                events.next();
                Block::Heading(level, text)
            }
            Event::Start(Tag::BlockQuote(_) | Tag::List(_)) if depth >= MAX_BLOCK_DEPTH => {
                let start = range.start;
                let mut end = range.end;
                events.next();
                let mut nesting = 1;
                for (event, range) in events.by_ref() {
                    end = end.max(range.end);
                    match event {
                        Event::Start(_) => nesting += 1,
                        Event::End(_) => nesting -= 1,
                        _ => {}
                    }
                    if nesting == 0 {
                        break;
                    }
                }
                Block::Plain(markdown[start..end].to_owned())
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                let end = TagEnd::BlockQuote(*kind);
                events.next();
                Block::Quote(parse_blocks(
                    events,
                    markdown,
                    source_start,
                    Some(end),
                    depth + 1,
                ))
            }
            Event::Start(Tag::List(start)) => {
                let start = *start;
                events.next();
                let mut items = Vec::new();
                while matches!(events.peek(), Some((Event::Start(Tag::Item), _))) {
                    events.next();
                    let blocks = parse_blocks(
                        events,
                        markdown,
                        source_start,
                        Some(TagEnd::Item),
                        depth + 1,
                    );
                    let task = match blocks.first() {
                        Some(Block::Paragraph(text)) => text.task,
                        _ => None,
                    };
                    items.push(Item { task, blocks });
                }
                events.next();
                Block::List(start, items)
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let language = match kind {
                    pulldown_cmark::CodeBlockKind::Fenced(info) => info.to_string(),
                    _ => String::new(),
                };
                events.next();
                let code = parse_inline(events, source_start).unwrap_or_default().text;
                events.next();
                let source = code.strip_suffix('\n').unwrap_or(&code);
                let highlights = crate::syntax::code_highlights(source, &language);
                Block::Code(SharedString::from(source.to_owned()), highlights)
            }
            Event::Rule => {
                events.next();
                Block::Rule
            }
            _ => {
                // Tight list items contain inline events without a paragraph tag.
                let Some(text) = parse_inline(events, source_start) else {
                    events.next();
                    continue;
                };
                Block::Paragraph(text)
            }
        };
        blocks.push(block);
    }
    blocks
}

fn parse_inline(events: &mut Events<'_>, source_start: usize) -> Option<Inline> {
    let mut inline = Inline::default();
    let mut styles = vec![HighlightStyle::default()];
    let mut consumed = false;
    while let Some((event, range)) = events.peek() {
        let style = *styles.last().expect("base inline style");
        match event {
            Event::Start(tag) => {
                let mut nested = style;
                match tag {
                    Tag::Emphasis => nested.font_style = Some(FontStyle::Italic),
                    Tag::Strong => nested.font_weight = Some(FontWeight::BOLD),
                    Tag::Strikethrough => {
                        nested.strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.),
                            ..Default::default()
                        });
                    }
                    Tag::Link { dest_url, .. } => {
                        if local_asset(dest_url) {
                            inline.files.push((dest_url.to_string(), false));
                        }
                        nested.color = Some(rgb(GREEN).into());
                        nested.underline = Some(UnderlineStyle {
                            thickness: px(1.),
                            ..Default::default()
                        });
                    }
                    Tag::Image { dest_url, .. } => {
                        nested.color = Some(rgb(MUTED).into());
                        if local_asset(dest_url) {
                            inline.files.push((dest_url.to_string(), true));
                        }
                    }
                    _ => break,
                }
                styles.push(nested);
            }
            Event::End(_) if styles.len() > 1 => {
                styles.pop();
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                inline.push(text, style, false);
            }
            Event::Code(code) => inline.push(
                code,
                HighlightStyle {
                    background_color: Some(rgb(SOFT).into()),
                    ..style
                },
                true,
            ),
            Event::SoftBreak => inline.push(" ", style, false),
            Event::HardBreak => inline.push("\n", style, false),
            Event::TaskListMarker(done) => {
                inline.task = range.end.checked_sub(3).map(|offset| Marker {
                    offset: source_start + offset,
                    done: *done,
                });
            }
            _ => break,
        }
        events.next();
        consumed = true;
    }
    consumed.then_some(inline)
}

fn local_asset(url: &str) -> bool {
    url.strip_prefix("./").unwrap_or(url).starts_with("assets/")
}

#[derive(Default)]
pub(super) struct ReaderCache(RefCell<CachedReader>);

impl ReaderCache {
    pub(super) fn clear(&self) {
        self.0.replace(CachedReader::default());
    }
}

#[derive(Default)]
struct CachedReader {
    source: Arc<str>,
    blocks: Vec<Block>,
    files: FileCache,
}

impl CachedReader {
    fn update(&mut self, source: &str) {
        if self.source.as_ref() != source {
            self.blocks = parse(source);
            self.source = Arc::from(source);
        }
    }
}

#[derive(Default)]
struct FileCache {
    location: Option<(NaiveDate, String)>,
    files: HashMap<String, (Instant, Option<Attachment>)>,
}

impl FileCache {
    fn select(&mut self, date: NaiveDate, filename: &str) {
        if self
            .location
            .as_ref()
            .is_none_or(|(old_date, old_name)| *old_date != date || old_name != filename)
        {
            self.location = Some((date, filename.to_owned()));
            self.files.clear();
        }
    }

    fn resolve(
        &mut self,
        link: &str,
        now: Instant,
        load: impl FnOnce() -> Option<Attachment>,
    ) -> Option<Attachment> {
        let link = link.strip_prefix("./").unwrap_or(link);
        if let Some((expires, item)) = self.files.get(link)
            && *expires > now
        {
            return item.clone();
        }
        let item = load();
        if self.files.len() == MAX_CACHED_FILES {
            self.files.retain(|_, (expires, _)| *expires > now);
        }
        if self.files.len() < MAX_CACHED_FILES {
            self.files
                .insert(link.to_owned(), (now + FILE_CACHE_TTL, item.clone()));
        }
        item
    }
}

struct LocalFiles<'a> {
    data: Arc<DataDir>,
    date: NaiveDate,
    cache: &'a mut FileCache,
    now: Instant,
}

#[derive(Clone)]
struct TaskTarget {
    owner: WeakEntity<Journal>,
    editor: EntityId,
    source: Arc<str>,
}

#[derive(Default)]
struct RenderState<'a> {
    task_target: Option<TaskTarget>,
    local: Option<LocalFiles<'a>>,
    links: usize,
}

/// Template previews never dereference links or offer to edit a task.
pub fn render(text: &str) -> Div {
    document(&parse(text), &mut RenderState::default())
}

pub(super) fn render_entry(text: &str, journal: &Journal, cx: &Context<Journal>) -> Div {
    let mut cache = journal.reader_cache.0.borrow_mut();
    cache.update(text);
    let CachedReader {
        source,
        blocks,
        files,
    } = &mut *cache;
    let local = journal.slot.map(|_| {
        let date = journal.day.date;
        files.select(date, journal.active().name());
        LocalFiles {
            data: journal.data.clone(),
            date,
            cache: files,
            now: Instant::now(),
        }
    });
    let mut state = RenderState {
        task_target: Some(TaskTarget {
            owner: cx.weak_entity(),
            editor: journal.editor.entity_id(),
            source: source.clone(),
        }),
        local,
        links: 0,
    };
    document(blocks, &mut state)
}

fn document(blocks: &[Block], state: &mut RenderState<'_>) -> Div {
    render_blocks(blocks, 16., state)
        .text_color(rgb(INK))
        .text_size(px(15.))
        .line_height(px(25.))
}

fn render_blocks(blocks: &[Block], gap: f32, state: &mut RenderState<'_>) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(gap))
        .children(blocks.iter().map(|block| render_block(block, state)))
}

fn inline_with_files(el: Div, text: &Inline, state: &mut RenderState<'_>) -> Div {
    let mut el = el.child(text.render());
    let Some(local) = &mut state.local else {
        return el;
    };
    for (link, image) in &text.files {
        state.links += 1;
        let date = local.date;
        let Some(file) = local.cache.resolve(link, local.now, || {
            local.data.resolve_attachment(date, link).ok()
        }) else {
            el = el.child(
                div()
                    .text_xs()
                    .text_color(rgb(0x963821))
                    .child("附件不可用"),
            );
            continue;
        };
        if *image && file.image {
            el = el.child(
                img(file.path)
                    .w_full()
                    .h(px(230.))
                    .object_fit(ObjectFit::Contain)
                    .rounded_md()
                    .my_2(),
            );
        }
        let workspace = local.data.clone();
        let link = link.clone();
        el = el.child(
            div()
                .id(("reveal-attachment", state.links))
                .mt_1()
                .text_xs()
                .rounded_md()
                .text_color(rgb(GREEN))
                .cursor_pointer()
                .hover(|e| e.bg(rgb(SOFT)))
                .child("在文件夹中查看附件   ↗")
                .on_click(move |_, _, cx| {
                    if let Ok(file) = workspace.resolve_attachment(date, &link) {
                        cx.reveal_path(&file.path);
                    }
                }),
        );
    }
    el
}

fn render_block(block: &Block, state: &mut RenderState<'_>) -> Div {
    match block {
        Block::Paragraph(text) => {
            let paragraph = if text.task.is_some_and(|task| task.done) {
                div().text_color(rgb(MUTED)).line_through()
            } else {
                div()
            };
            inline_with_files(paragraph, text, state)
        }
        Block::Heading(level, text) => {
            let size = match level {
                HeadingLevel::H1 => 26.,
                HeadingLevel::H2 => 18.,
                HeadingLevel::H3 => 16.,
                _ => 15.,
            };
            let heading = div()
                .mt_2()
                .text_size(px(size))
                .line_height(px(size + 8.))
                .font_weight(FontWeight::BOLD);
            inline_with_files(heading, text, state)
        }
        Block::Quote(blocks) => div()
            .flex()
            .gap_3()
            .rounded_md()
            .bg(rgb(SOFT))
            .p_3()
            .text_color(rgb(GREEN))
            .child(div().w(px(3.)).flex_none().rounded_full().bg(rgb(LINE)))
            .child(render_blocks(blocks, 8., state).flex_1()),
        Block::List(start, items) => {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(items.iter().enumerate().map(|(index, item)| {
                    let marker = match (item.task, start) {
                        (Some(marker), _) => task_checkbox(marker, state.task_target.as_ref()),
                        (None, Some(start)) => div()
                            .flex_none()
                            .text_color(rgb(GREEN))
                            .child(format!("{}.", start.saturating_add(index as u64))),
                        (None, None) => div().flex_none().text_color(rgb(GREEN)).child("•"),
                    };
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(marker)
                        .child(render_blocks(&item.blocks, 6., state).flex_1())
                }))
        }
        Block::Code(code, highlights) => div()
            .rounded_md()
            .bg(rgb(SOFT))
            .p_3()
            .font_family("Consolas")
            .text_size(px(13.))
            .line_height(px(21.))
            .child(StyledText::new(code.clone()).with_highlights(highlights.iter().cloned())),
        Block::Plain(text) => div().child(StyledText::new(text.clone())),
        Block::Rule => div().h(px(1.)).bg(rgb(LINE)),
    }
}

fn task_checkbox(marker: Marker, target: Option<&TaskTarget>) -> Div {
    let checkbox = checkbox(marker.done);
    let Some(target) = target.cloned() else {
        return checkbox;
    };
    div().flex_none().child(
        checkbox
            .id(("task-marker", marker.offset))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                let _ = target.owner.update(cx, |journal, cx| {
                    let task = (journal.editor.entity_id() == target.editor)
                        .then(|| {
                            matching_task(
                                journal.editor.read(cx).committed(),
                                &target.source,
                                marker,
                            )
                        })
                        .flatten();
                    if let Some(task) = task {
                        journal.toggle_preview_marker(&task, cx);
                    } else {
                        journal.notice = Some("任务位置已变化，请在当前预览中重试。".into());
                        cx.notify();
                    }
                });
            }),
    )
}

fn matching_task(
    current: &str,
    rendered: &str,
    marker: Marker,
) -> Option<chronofolio_core::tasks::Task> {
    if current != rendered {
        return None;
    }
    chronofolio_core::tasks::extract(current)
        .into_iter()
        .find(|task| task.offset == marker.offset && task.done == marker.done)
}

fn checkbox(checked: bool) -> Div {
    let square = div()
        .size(px(14.))
        .rounded(px(2.))
        .border_1()
        .border_color(rgb(if checked { GREEN } else { MUTED }));
    let square = if checked {
        square
            .bg(rgb(GREEN))
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .line_height(px(12.))
            .text_center()
            .child("✓")
    } else {
        square
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(25.))
        .child(square)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_lists_and_tight_and_loose_task_markers() {
        let source = "\u{feff}3. [x] 照片\n   - [ ] Back up\n4. Plain\n\n- [ ] Water\n\n  Today";
        let blocks = parse(source);
        let [Block::List(Some(3), ordered), Block::List(None, loose)] = blocks.as_slice() else {
            panic!("expected ordered and unordered lists");
        };
        let photos = ordered[0].task.unwrap();
        assert_eq!(photos.offset, source.find("[x] 照片").unwrap());
        assert!(photos.done);
        assert_eq!(ordered[1].task, None);
        let [Block::Paragraph(_), Block::List(None, nested)] = ordered[0].blocks.as_slice() else {
            panic!("expected nested list");
        };
        let nested = nested[0].task.unwrap();
        let loose_marker = loose[0].task.unwrap();
        assert_eq!(
            matching_task(source, source, nested).unwrap().label,
            "Back up"
        );
        let water = matching_task(source, source, loose_marker).unwrap();
        assert_eq!(water.offset, source.find("[ ] Water").unwrap());
        assert_eq!(water.label, "Water");
        assert!(!water.done);
        assert_eq!(loose[0].blocks.len(), 2);
        assert!(matching_task(&format!("{source}!"), source, loose_marker).is_none());
        assert!(
            matching_task(
                source,
                source,
                Marker {
                    done: true,
                    ..loose_marker
                }
            )
            .is_none()
        );
    }

    #[test]
    fn uses_utf8_byte_ranges_for_nested_inline_styles() {
        let blocks = parse("## 日 **粗 *斜*** 与 `代码`");
        let [Block::Heading(HeadingLevel::H2, title)] = blocks.as_slice() else {
            panic!("expected a second-level heading");
        };
        assert_eq!(title.text, "日 粗 斜 与 代码");
        let (range, style) = &title.highlights[1];
        assert_eq!(&title.text[range.clone()], "斜");
        assert_eq!(style.font_weight, Some(FontWeight::BOLD));
        assert_eq!(style.font_style, Some(FontStyle::Italic));
        assert_eq!(&title.text[title.code[0].clone()], "代码");
    }

    #[test]
    fn keeps_quotes_code_and_breaks_in_document_order() {
        let blocks = parse("> first\n> line  \n> next\n\n---\n\n```text\n  indent\n```\n");
        let [Block::Quote(quote), Block::Rule, Block::Code(code, _)] = blocks.as_slice() else {
            panic!("expected quote, rule and code");
        };
        let [Block::Paragraph(text)] = quote.as_slice() else {
            panic!("expected a quoted paragraph");
        };
        assert_eq!(text.text, "first line\nnext");
        assert_eq!(code.as_ref(), "  indent");
    }

    #[test]
    fn deeply_nested_markdown_stays_readable_and_does_not_shift_later_tasks() {
        let source = format!(
            "{}- [ ] deep task\n\n- [ ] visible task\n",
            "> ".repeat(MAX_BLOCK_DEPTH * 12)
        );
        let blocks = parse(&source);
        let [Block::Quote(inside), Block::List(None, visible)] = blocks.as_slice() else {
            panic!("expected the top-level blocks to remain distinct");
        };
        let mut nesting = 1;
        let mut inside = inside.as_slice();
        while let [Block::Quote(next)] = inside {
            nesting += 1;
            inside = next;
        }
        assert_eq!(nesting, MAX_BLOCK_DEPTH);
        assert!(matches!(inside, [Block::Plain(text)] if text.contains("deep task")));
        let marker = visible[0].task.unwrap();
        let task = matching_task(&source, &source, marker).unwrap();
        assert_eq!(task.label, "visible task");
        assert_eq!(task.offset, source.find("[ ] visible task").unwrap());
    }

    #[test]
    fn only_local_asset_destinations_become_attachment_candidates() {
        let blocks = parse(
            "[remote](https://example.invalid/asset.png) ![remote](//server/asset.png) \
             [file](file:///local.txt) [relative](elsewhere.txt) \
             ![photo](./assets/photo.png) [record](assets/report.pdf)",
        );
        let [Block::Paragraph(inline)] = blocks.as_slice() else {
            panic!("expected one paragraph");
        };
        assert_eq!(
            inline.files,
            [
                ("./assets/photo.png".into(), true),
                ("assets/report.pdf".into(), false)
            ]
        );
    }

    #[test]
    fn cached_document_reuses_the_exact_rendered_source() {
        let mut reader = CachedReader::default();
        reader.update("## 原文\n\n```rust\nlet x = 42;\n```\n");
        let start = reader.source.clone();
        reader.update(&start);
        assert!(Arc::ptr_eq(&reader.source, &start));
        assert!(
            matches!(reader.blocks.last(), Some(Block::Code(_, highlights)) if !highlights.is_empty())
        );
        reader.update("## 修改\n");
        assert!(!Arc::ptr_eq(&reader.source, &start));
        assert_eq!(reader.blocks.len(), 1);
    }

    #[test]
    fn file_resolutions_expire_and_are_bounded_to_one_entry() {
        let mut files = FileCache::default();
        let date = "2026-12-14".parse().unwrap();
        let now = Instant::now();
        files.select(date, "first.md");
        files.resolve("assets/missing.png", now, || None);
        files.resolve("./assets/missing.png", now, || {
            panic!("cached missing result")
        });
        files.select(date, "first.md");
        files.resolve("assets/missing.png", now, || {
            panic!("same entry keeps the cache")
        });

        let expired = now + FILE_CACHE_TTL;
        let attachment = files
            .resolve("assets/missing.png", expired, || {
                Some(Attachment {
                    path: "assets/missing.png".into(),
                    markdown: String::new(),
                    image: true,
                })
            })
            .unwrap();
        assert!(attachment.image);
        for index in 0..MAX_CACHED_FILES + 5 {
            files.resolve(&format!("assets/{index}.png"), expired, || None);
        }
        assert_eq!(files.files.len(), MAX_CACHED_FILES);
        files.select(date, "second.md");
        assert!(files.files.is_empty());
    }
}
