use super::*;
use std::{cell::Cell, rc::Rc};

/// The host owns scrolling so the full document remains reachable with the wheel.
/// Its viewport can be smaller than the editor (cover, toolbars, notices or split view).
#[derive(Clone, Default)]
pub(super) struct EditorScroll {
    scroll: ScrollHandle,
    previous: Rc<Cell<Option<CaretState>>>,
}

#[derive(Clone, Copy, PartialEq)]
struct CaretState {
    cursor: usize,
    edits: (u64, bool),
    viewport: Size<Pixels>,
    row: Pixels,
}

impl EditorScroll {
    #[cfg(feature = "visual-test")]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.scroll.bounds()
    }

    pub fn pane(&self, id: &'static str, input: &Entity<TextInput>) -> Stateful<Div> {
        let reveal = self.clone();
        let field = input.clone();
        let page = self.clone();
        let editor = input.clone();
        div()
            .on_children_prepainted(move |_, window, cx| {
                reveal.reveal(field.read(cx), window);
            })
            .id(id)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_key_down(move |event, window, cx| {
                let direction = match event.keystroke.key.as_str() {
                    "pageup" => -1.,
                    "pagedown" => 1.,
                    _ => return,
                };
                let input = editor.read(cx);
                if event.keystroke.modifiers != Modifiers::default()
                    || !input.focus().is_focused(window)
                    || input.edits().1
                {
                    return;
                }
                let Some(caret) = input.caret_bounds() else {
                    return;
                };
                let amount = (page.scroll.bounds().size.height - caret.size.height)
                    .max(caret.size.height)
                    * direction;
                let target = input.offset_for_point(point(caret.left(), caret.center().y + amount));
                editor.update(cx, |input, cx| input.select(target..target, cx));
                let old = page.scroll.offset();
                page.scroll.set_offset(point(old.x, old.y - amount));
                window.refresh();
                cx.stop_propagation();
            })
    }

    fn reveal(&self, field: &TextInput, window: &Window) {
        if !field.focus().is_focused(window) {
            self.previous.set(None);
            return;
        }
        let Some(caret) = field.caret_bounds() else {
            return;
        };
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset();
        let state = CaretState {
            cursor: field.cursor(),
            edits: field.edits(),
            viewport: viewport.size,
            row: caret.top() - viewport.top() - offset.y,
        };
        // Scrolling by hand changes screen coordinates but not the caret's document row.
        if self.previous.replace(Some(state)) == Some(state) {
            return;
        }
        let y = visible_offset(
            viewport.top(),
            viewport.bottom(),
            caret.top(),
            caret.bottom(),
            offset.y,
            self.scroll.max_offset().y,
        );
        if (offset.y - y).abs() > px(0.5) {
            self.scroll.set_offset(point(offset.x, y));
            window.on_next_frame(|window, _| window.refresh());
        }
    }
}

fn visible_offset(
    top: Pixels,
    bottom: Pixels,
    line_top: Pixels,
    line_bottom: Pixels,
    current: Pixels,
    max_scroll: Pixels,
) -> Pixels {
    let margin = px(8.).min(((bottom - top - (line_bottom - line_top)) / 2.).max(px(0.)));
    let shift = if line_top < top + margin {
        top + margin - line_top
    } else if line_bottom > bottom - margin {
        bottom - margin - line_bottom
    } else {
        px(0.)
    };
    (current + shift).clamp(-max_scroll, px(0.))
}

#[cfg(test)]
mod tests {
    use super::{px, visible_offset};

    #[test]
    fn reveals_only_clipped_lines_and_clamps_at_document_edges() {
        let adjust = |line: f32, pos: f32| {
            visible_offset(
                px(80.),
                px(520.),
                px(line),
                px(line + 24.),
                px(pos),
                px(1800.),
            )
        };
        assert_eq!(adjust(220., -760.), px(-760.));
        assert_eq!(adjust(740., -760.), px(-1012.));
        assert_eq!(adjust(32., -760.), px(-704.));
        assert_eq!(adjust(14., -20.), px(0.));
        assert_eq!(adjust(720., -1750.), px(-1800.));
        assert_eq!(adjust(80., 0.), px(0.));
    }
}
