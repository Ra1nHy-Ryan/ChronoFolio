use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use async_channel::{Receiver, Sender};
use windows_sys::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    WM_HOTKEY, WM_QUIT,
};

const HOTKEY_ID: i32 = 1;
const MODIFIERS: [(HOT_KEY_MODIFIERS, &str); 3] = [
    (MOD_CONTROL, "Ctrl"),
    (MOD_ALT, "Alt"),
    (MOD_SHIFT, "Shift"),
];

struct Chord {
    modifiers: HOT_KEY_MODIFIERS,
    key: u8,
}

impl Chord {
    fn parse(spec: &str) -> io::Result<Self> {
        fn invalid() -> io::Error {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "请使用至少两个不同的修饰键（Ctrl、Alt、Shift）加一个英文字母或数字，例如 Ctrl+Alt+J。",
            )
        }

        let (prefix, key) = spec.rsplit_once('+').ok_or_else(invalid)?;
        let key = match key.trim().as_bytes() {
            [key] if key.is_ascii_alphanumeric() => key.to_ascii_uppercase(),
            _ => return Err(invalid()),
        };

        let mut modifiers = 0;
        for token in prefix.split('+') {
            let (flag, _) = MODIFIERS
                .iter()
                .find(|(_, name)| token.trim().eq_ignore_ascii_case(name))
                .ok_or_else(invalid)?;
            if modifiers & flag != 0 {
                return Err(invalid());
            }
            modifiers |= flag;
        }
        if modifiers.count_ones() < 2 {
            return Err(invalid());
        }
        Ok(Self { modifiers, key })
    }
}

pub(crate) fn normalize(spec: &str) -> io::Result<String> {
    let chord = Chord::parse(spec)?;
    let mut normalized = String::new();
    for (flag, name) in MODIFIERS {
        if chord.modifiers & flag != 0 {
            normalized.push_str(name);
            normalized.push('+');
        }
    }
    normalized.push(char::from(chord.key));
    Ok(normalized)
}

pub(crate) fn is_occupied(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_HOTKEY_ALREADY_REGISTERED as i32)
}

pub(crate) struct Hotkey {
    stop: Arc<OwnedHandle>,
    worker: Option<JoinHandle<()>>,
}

impl Hotkey {
    #[cfg(feature = "visual-test")]
    pub(super) fn signal_for_check(&self) {
        use windows_sys::Win32::{
            System::Threading::GetThreadId, UI::WindowsAndMessaging::PostThreadMessageW,
        };
        let worker = self.worker.as_ref().unwrap();
        // SAFETY: the live worker owns its queue, no keyboard input or external window is targeted.
        unsafe {
            let thread = GetThreadId(worker.as_raw_handle());
            assert_ne!(thread, 0);
            assert_ne!(
                PostThreadMessageW(thread, WM_HOTKEY, HOTKEY_ID as usize, 0),
                0
            );
        }
    }

    pub(crate) fn register(spec: &str) -> io::Result<(Self, Receiver<()>)> {
        let chord = Chord::parse(spec)?;
        // SAFETY: Null parameters request an unnamed, non-inheritable event.
        let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateEventW returned a new handle owned by this caller.
        let stop = Arc::new(unsafe { OwnedHandle::from_raw_handle(handle) });
        let worker_stop = stop.clone();
        let (ready, registration_result) = mpsc::channel();
        // A pending request is enough while GPUI is busy. The worker never waits on GPUI.
        let (events, receiver) = async_channel::bounded(1);
        let worker = thread::Builder::new()
            .name("chronofolio-hotkey".into())
            .spawn(move || match Registration::new(chord) {
                Ok(_registration) => {
                    if ready.send(Ok(())).is_ok() {
                        wait_for_hotkey(&worker_stop, events);
                    }
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            })?;
        let hotkey = Self {
            stop,
            worker: Some(worker),
        };

        registration_result
            .recv()
            .map_err(|_| io::Error::other("快捷键线程在注册完成前已退出。"))??;
        Ok((hotkey, receiver))
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        // SAFETY: This owned event stays valid through the worker's join.
        unsafe { SetEvent(self.stop.as_raw_handle()) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Registration;

impl Registration {
    fn new(chord: Chord) -> io::Result<Self> {
        // SAFETY: A null HWND associates this ID with the current worker thread.
        let registered = unsafe {
            RegisterHotKey(
                null_mut(),
                HOTKEY_ID,
                chord.modifiers | MOD_NOREPEAT,
                u32::from(chord.key),
            )
        };
        if registered == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: This private guard is dropped on the thread that registered the ID.
        unsafe { UnregisterHotKey(null_mut(), HOTKEY_ID) };
    }
}

fn wait_for_hotkey(stop: &OwnedHandle, events: Sender<()>) {
    let handle = stop.as_raw_handle();
    let mut message = MSG::default();
    loop {
        // SAFETY: `handle` references one live event throughout the wait.
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(1, &handle, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        // With one handle, WAIT_OBJECT_0 + 1 indicates queued input.
        if result != WAIT_OBJECT_0 + 1 {
            break;
        }

        // SAFETY: `message` is writable, and the null HWND selects this thread's queue.
        if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } == 0 {
            continue;
        }
        if message.message == WM_QUIT {
            break;
        }
        if message.message == WM_HOTKEY && message.wParam == HOTKEY_ID as usize {
            let _ = events.try_send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::Threading::GetThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

    #[test]
    fn normalizes_supported_chords() {
        for (input, expected) in [
            ("Ctrl+Alt+J", "Ctrl+Alt+J"),
            (" SHIFT + alt + 8 ", "Alt+Shift+8"),
            ("shift+ctrl+z", "Ctrl+Shift+Z"),
            ("alt+shift+ctrl+q", "Ctrl+Alt+Shift+Q"),
        ] {
            assert_eq!(normalize(input).unwrap(), expected);
        }
    }

    #[test]
    fn rejects_invalid_chords() {
        for input in [
            "",
            "J",
            "Ctrl+J",
            "Shift+J",
            "Win+Ctrl+J",
            "Ctrl+ctrl+J",
            "Ctrl++Alt+J",
            "Ctrl+Alt+",
            "Ctrl+Alt+F12",
            "Ctrl+Alt+鼠",
            "Ctrl+Alt+。",
            "J+Ctrl+Alt",
        ] {
            assert_eq!(
                normalize(input).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{input:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires interactive Windows desktop"]
    fn forwards_messages_reports_collision_and_releases_on_drop() {
        const TEST_CHORD: &str = "Ctrl+Alt+Shift+8";
        let (first, events) = Hotkey::register(TEST_CHORD).expect("register test chord");
        let error = Hotkey::register(TEST_CHORD)
            .err()
            .expect("second registration must fail");
        assert!(is_occupied(&error), "{error}");

        // Post directly to the worker queue to exercise forwarding without keyboard input.
        let worker = first.worker.as_ref().unwrap();
        let chord = Chord::parse(TEST_CHORD).unwrap();
        let key_data = (isize::from(chord.key) << 16) | chord.modifiers as isize;
        // SAFETY: The join handle is live and the worker owns its queue until `first` is dropped.
        let posted = unsafe {
            let thread_id = GetThreadId(worker.as_raw_handle());
            assert_ne!(thread_id, 0);
            PostThreadMessageW(thread_id, WM_HOTKEY, HOTKEY_ID as usize, key_data)
        };
        assert_ne!(posted, 0, "{}", io::Error::last_os_error());
        let start = Instant::now();
        while events.is_empty() && start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(events.try_recv(), Ok(()));

        drop(first);
        assert!(events.is_closed());

        let replacement = Hotkey::register(TEST_CHORD).expect("test chord was released");
        drop(replacement);
    }
}
