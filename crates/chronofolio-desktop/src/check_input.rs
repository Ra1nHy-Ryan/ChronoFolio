use super::*;

/// Exercise GPUI's Windows DPI-change path on our own test window. No system
/// display, per-user setting or input layout is changed by this simulation.
pub(super) fn next_test_scale(w: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, GetWindowThreadProcessId, SendMessageW, WM_DPICHANGED,
    };
    if !std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.parent()?
                .file_name()?
                .to_str()
                .map(|n| n.starts_with("smoke-ime-"))
        })
        .unwrap_or(false)
    {
        return;
    }
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(w).unwrap().as_raw() else {
        return;
    };
    let handle = raw.hwnd.get();
    let dpi: usize = match (w.scale_factor() * 96.).round() as u32 {
        96 => 144,
        144 => 192,
        _ => 96,
    };
    let logical = w.viewport_size();
    let scale = dpi as f32 / 96.;
    let width = (f32::from(logical.width) * scale).round() as i32;
    let height = (f32::from(logical.height) * scale).round() as i32;
    // Send synchronously from a worker to avoid re-entering a borrowed GPUI
    // window. The suggested rectangle stays live until the receiver returns.
    std::thread::spawn(move || {
        let handle = handle as HWND;
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        let mut owner = 0;
        // SAFETY: only our fixture's HWND is used. Both output pointers and
        // the message's RECT point to this worker's stack for the entire call.
        unsafe {
            if GetWindowThreadProcessId(handle, &mut owner) == 0
                || owner != std::process::id()
                || GetWindowRect(handle, &mut outer) == 0
                || GetClientRect(handle, &mut client) == 0
            {
                return;
            }
            outer.right += width - client.right;
            outer.bottom += height - client.bottom;
            SendMessageW(
                handle,
                WM_DPICHANGED,
                dpi | (dpi << 16),
                &raw const outer as isize,
            );
        }
    });
}

/// IMM contexts are local to the owning UI thread. Compare the physical candidate
/// location to Ely's caret on an isolated visual-test window.
pub(super) fn ime_position(input: &TextInput, view: &EditorScroll, w: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::Input::Ime::*;
    let Ok(path) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = path.parent().filter(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("smoke-ime-"))
    }) else {
        return;
    };
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(w).unwrap().as_raw() else {
        return;
    };
    let handle = raw.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let mut candidate = CANDIDATEFORM::default();
    let mut composition = COMPOSITIONFORM::default();
    // SAFETY: the handle belongs to this window, on the current UI thread. The
    // acquired IME context is released here, before returning to GPUI.
    let (read_candidate, read_composition) = unsafe {
        let context = ImmGetContext(handle);
        if context.is_null() {
            (false, false)
        } else {
            let c = ImmGetCandidateWindow(context, 0, &mut candidate) != 0;
            let a = ImmGetCompositionWindow(context, &mut composition) != 0;
            ImmReleaseContext(handle, context);
            (c, a)
        }
    };
    let scale = w.scale_factor();
    let physical = |p: Pixels| (f32::from(p) * scale) as i32;
    let size = w.viewport_size();
    let caret = input.caret_bounds().expect("editor laid out");
    let (x, y) = (
        physical(caret.origin.x),
        physical(caret.origin.y) + physical(caret.size.height) / 2,
    );
    let c = candidate.ptCurrentPos;
    let a = composition.ptCurrentPos;
    let bounds = view.bounds();
    let visible = input.focus().is_focused(w)
        && caret.top() >= bounds.top()
        && caret.bottom() <= bounds.bottom()
        && caret.left() >= bounds.left()
        && caret.right() <= bounds.right();
    std::fs::write(dir.join("position.txt"), format!(
        "width={}\nheight={}\ndpi={}\nx={x}\ny={y}\nvisible={visible}\noffset={}\ncandidate={}\ncx={}\ncy={}\ncomposition={}\nax={}\nay={}\n",
        physical(size.width), physical(size.height), (scale * 96.).round(), input.cursor(),
        read_candidate && candidate.dwStyle == CFS_CANDIDATEPOS, c.x, c.y,
        read_composition && composition.dwStyle == CFS_POINT, a.x, a.y,
    )).expect("save IME metrics");
}

/// Drive the same input handlers and hotkey worker as the native application in an isolated copy.
pub(super) fn key(journal: &mut Journal, key: &str, w: &mut Window, cx: &mut Context<Journal>) {
    if key == "f13" {
        next_test_scale(w);
        return;
    }
    if !matches!(key, "f18" | "f19" | "f20" | "f22" | "f23" | "f24") {
        return;
    }
    let Ok(path) = std::env::current_exe() else {
        return;
    };
    let Some(fixture) = path.parent().and_then(|p| p.file_name()) else {
        return;
    };
    let fixture = fixture.to_string_lossy();
    let cancel = key == "f23";
    if cancel {
        if let Some(manager) = &journal.manager {
            ime_position(manager.body.read(cx), &manager.editor_scroll, w);
        } else {
            ime_position(journal.editor.read(cx), &journal.editor_scroll, w);
        }
    }
    if fixture.starts_with("smoke-ime-") {
        mixed_input(journal, key, w, cx);
        return;
    }
    if !matches!(key, "f23" | "f24") || !fixture.starts_with("smoke-resilience-") {
        return;
    }
    if cancel {
        journal.editor.update(cx, |edit, cx| {
            if edit.edits().1 {
                edit.replace_text_in_range(None, "", w, cx);
            }
        });
        return;
    }
    if let Some(h) = &journal.hub {
        if h.page == Page::Settings {
            h.key
                .update(cx, |input, cx| input.set_text("Ctrl+Alt+Shift+8", cx));
        }
        return;
    }
    if journal.error.is_some() {
        journal.save_copy(w, cx);
    } else if let Some(binding) = &journal.shortcut {
        binding.signal_for_check();
    } else {
        journal.editor.update(cx, |edit, cx| {
            if edit.edits().1 {
                edit.replace_text_in_range(None, "上海🍃", w, cx);
            } else {
                edit.replace_and_mark_text_in_range(None, "shanghai", Some(8..8), w, cx);
            }
        });
    }
}

fn mixed_input(journal: &Journal, key: &str, w: &mut Window, cx: &mut Context<Journal>) {
    let shortcut = match key {
        "f18" => "ctrl-shift-e",
        "f19" => {
            assert!(journal.split, "mixed input requires the split editor");
            let editor = journal.editor.clone();
            w.defer(cx, move |w, cx| replace_mixed_selection(&editor, w, cx));
            return;
        }
        "f20" => {
            journal.editor.update(cx, |edit, cx| {
                EntityInputHandler::paste(edit, ClipboardItem::new_string("粘贴📝".into()), w, cx);
            });
            return;
        }
        "f22" => "ctrl-z",
        "f24" => "ctrl-y",
        _ => return,
    };
    w.defer(cx, move |w, cx| {
        w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(), cx);
    });
}

fn replace_mixed_selection(editor: &Entity<TextInput>, w: &mut Window, cx: &mut App) {
    const SELECTED: &str = "选择🐼";
    let range_utf16 = editor.update(cx, |edit, cx| {
        assert!(edit.focus().is_focused(w), "split editor lost focus");
        let text = edit.committed();
        let start = text.rfind(SELECTED).expect("mixed input fixture text");
        let end = start + SELECTED.len();
        let start_utf16 = text[..start].encode_utf16().count();
        let end_utf16 = start_utf16 + SELECTED.encode_utf16().count();
        edit.select(end..end, cx);
        start_utf16..end_utf16
    });
    for _ in SELECTED.chars() {
        w.dispatch_keystroke(Keystroke::parse("shift-left").unwrap(), cx);
    }
    editor.update(cx, |edit, cx| {
        let selected = edit.selected_text_range(false, w, cx).expect("selection");
        assert_eq!(selected.range, range_utf16);
        assert!(selected.reversed);
        let mut actual = None;
        let text = edit.text_for_range(range_utf16.clone(), &mut actual, w, cx);
        assert_eq!(text.as_deref(), Some(SELECTED));
        assert_eq!(actual, Some(range_utf16.clone()));
        edit.replace_text_in_range(Some(range_utf16), "替换🌙", w, cx);
    });
}
