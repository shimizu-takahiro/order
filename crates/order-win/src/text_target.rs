//! Text delivery addresses the captured control directly. It never queues system-wide keystrokes.
mod automation;

use anyhow::{ensure, Context, Result};
use std::{
    mem::size_of,
    path::Path,
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextTarget {
    label: String,
    window: Option<Window>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Window {
    root: Identity,
    focus: Identity,
    edit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    hwnd: isize,
    process: u32,
    thread: u32,
    class: String,
}

impl Identity {
    unsafe fn of(hwnd: HWND) -> Option<Self> {
        let mut process = 0;
        let thread = GetWindowThreadProcessId(hwnd, &mut process);
        if thread == 0 || process == 0 || process == std::process::id() {
            return None;
        }
        let mut class = [0u16; 256];
        let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        (len > 0).then(|| Self {
            hwnd: hwnd as isize,
            process,
            thread,
            class: String::from_utf16_lossy(&class[..len as usize]),
        })
    }

    fn hwnd(&self) -> HWND {
        self.hwnd as HWND
    }

    fn current(&self) -> bool {
        unsafe { Self::of(self.hwnd()).as_ref() == Some(self) }
    }
}

impl Window {
    unsafe fn focused(&self) -> bool {
        self.root.current()
            && self.focus.current()
            && GetForegroundWindow() == self.root.hwnd()
            && focus(self.root.thread) == Some(self.focus.hwnd())
            && self.safe_control()
    }

    unsafe fn safe_control(&self) -> bool {
        const ES_PASSWORD: isize = 0x0020;
        const ES_READONLY: isize = 0x0800;
        GetAncestor(self.focus.hwnd(), GA_ROOT) == self.root.hwnd()
            && IsWindowUnicode(self.focus.hwnd()) != 0
            && (!self.edit
                || (GetWindowLongPtrW(self.focus.hwnd(), GWL_STYLE) & (ES_PASSWORD | ES_READONLY))
                    == 0)
    }
}

unsafe fn focus(thread: u32) -> Option<HWND> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let blocked = GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE;
    (GetGUIThreadInfo(thread, &mut info) != 0
        && info.flags & blocked == 0
        && !info.hwndFocus.is_null())
    .then_some(info.hwndFocus)
}

unsafe fn application_name(process: u32) -> Option<String> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
    if handle.is_null() {
        return None;
    }
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len);
    CloseHandle(handle);
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    Path::new(&path).file_name()?.to_str().map(str::to_owned)
}

impl TextTarget {
    pub fn capture() -> Option<Self> {
        unsafe {
            let root = Identity::of(GetForegroundWindow())?;
            let focus = Identity::of(focus(root.thread)?)?;
            let class = focus.class.to_ascii_lowercase();
            let edit = matches!(class.as_str(), "edit" | "richedit20w" | "richedit50w");
            let window = Window { root, focus, edit };
            if !window.focused() {
                return None;
            }
            let label = application_name(window.root.process)?;
            Some(Self {
                label,
                window: Some(window),
            })
        }
    }

    /// A recording adapter can show a target in review without a native window handle.
    pub fn recording(label: String) -> Self {
        Self {
            label,
            window: None,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_recording(&self) -> bool {
        self.window.is_none()
    }

    /// Read the previous control's selection without changing focus or the clipboard.
    /// Called on a worker only when the command's explicit review requests it.
    pub fn selection(&self) -> Result<String> {
        self.window
            .as_ref()
            .context("The previous text field is unavailable")?
            .selection()
    }

    pub fn paste(&self, launcher: isize, text: &str) -> Result<()> {
        let window = self
            .window
            .as_ref()
            .context("The reviewed paste target is unavailable")?;
        let text = text.trim_end_matches(['\r', '\n']);
        ensure!(!text.is_empty(), "Script output is empty");
        ensure!(
            text.chars()
                .all(|ch| !ch.is_control() || (window.edit && matches!(ch, '\n' | '\r' | '\t'))),
            "This text field cannot receive the script's control characters"
        );
        let utf16 = text.encode_utf16().chain([0]).collect::<Vec<_>>();
        let launcher = launcher as HWND;
        unsafe {
            ensure!(
                GetForegroundWindow() == launcher
                    && window.root.current()
                    && window.focus.current()
                    && window.safe_control(),
                "The reviewed paste target changed"
            );
            ensure!(
                [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
                    .into_iter()
                    .all(|key| GetAsyncKeyState(i32::from(key)) >= 0),
                "Release modifier keys before pasting"
            );
            ensure!(
                SetForegroundWindow(window.root.hwnd()) != 0,
                "Could not focus the reviewed app"
            );
            let sent = window.send(&utf16);
            if sent.is_err() && GetForegroundWindow() == window.root.hwnd() {
                SetForegroundWindow(launcher);
            }
            sent
        }
    }
}

impl Window {
    fn selection_target_is_current(&self) -> bool {
        unsafe {
            let mut foreground_process = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), &mut foreground_process);
            foreground_process == std::process::id()
                && self.root.current()
                && self.focus.current()
                && self.safe_control()
                && focus(self.root.thread).is_none_or(|control| control == self.focus.hwnd())
        }
    }

    fn selection(&self) -> Result<String> {
        if self.edit {
            self.native_selection()
        } else {
            automation::selection(self)
        }
    }

    fn native_selection(&self) -> Result<String> {
        const EM_GETSEL: u32 = 0x00b0;
        const EM_GETPASSWORDCHAR: u32 = 0x00d2;
        const MAX_TEXT_UNITS: usize = 32_768;
        let started = Instant::now();
        let send = |message, wparam, lparam| -> Result<usize> {
            ensure!(
                self.selection_target_is_current(),
                "The previous text field is unavailable or protected"
            );
            let left = Duration::from_millis(150)
                .saturating_sub(started.elapsed())
                .as_millis();
            let mut value = 0;
            ensure!(
                left > 0
                    && unsafe {
                        SendMessageTimeoutW(
                            self.focus.hwnd(),
                            message,
                            wparam,
                            lparam,
                            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                            left as u32,
                            &mut value,
                        )
                    } != 0,
                "The previous text field did not respond"
            );
            Ok(value)
        };
        ensure!(
            send(EM_GETPASSWORDCHAR, 0, 0)? == 0,
            "The previous text field is protected"
        );
        let range = send(EM_GETSEL, 0, 0)? as u32;
        let (start, end) = ((range & 0xffff) as usize, (range >> 16) as usize);
        ensure!(
            start < end && end < MAX_TEXT_UNITS,
            "Select text in the previous text field first"
        );
        let len = send(WM_GETTEXTLENGTH, 0, 0)?;
        ensure!(
            end <= len && len < MAX_TEXT_UNITS,
            "The previous text field is too large to read"
        );
        let mut units = vec![0u16; MAX_TEXT_UNITS];
        let read = send(WM_GETTEXT, units.len(), units.as_mut_ptr() as isize)?;
        ensure!(
            read == len
                && send(EM_GETSEL, 0, 0)? as u32 == range
                && self.selection_target_is_current(),
            "The selection changed. Review the command again."
        );
        // RichEdit may normalize line break units in WM_GETTEXT compared with
        // its internal range positions. Only use offsets that are unambiguous.
        ensure!(
            self.focus.class.eq_ignore_ascii_case("edit") || !units[..end].contains(&13),
            "The selected range in this rich text field is unavailable"
        );
        Ok(String::from_utf16(&units[start..end])?)
    }

    unsafe fn send(&self, utf16: &[u16]) -> Result<()> {
        const EM_REPLACESEL: u32 = 0x00c2;
        let started = Instant::now();
        let send = |msg, wparam, lparam| -> Result<()> {
            ensure!(self.focused(), "The reviewed paste target lost focus");
            let left = Duration::from_millis(200)
                .saturating_sub(started.elapsed())
                .as_millis();
            ensure!(
                left > 0
                    && SendMessageTimeoutW(
                        self.focus.hwnd(),
                        msg,
                        wparam,
                        lparam,
                        SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                        left as u32,
                        null_mut()
                    ) != 0,
                "The reviewed text field did not respond"
            );
            Ok(())
        };
        if self.edit {
            send(EM_REPLACESEL, 1, utf16.as_ptr() as isize)
        } else {
            for unit in &utf16[..utf16.len() - 1] {
                // WM_CHAR carries text without key-down, modifier, or submit events.
                send(WM_CHAR, usize::from(*unit), 1)?;
            }
            Ok(())
        }
    }
}
