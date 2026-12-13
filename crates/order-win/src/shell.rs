//! Window operations used by the resident shell. Coordinates are physical desktop pixels.
mod appearance;
mod display;

pub use appearance::{accent_color, transparency_enabled};
use display::display;
pub use display::{target_display, Display};

use anyhow::Result;
use std::{
    mem::{size_of, size_of_val},
    ptr::null_mut,
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::*,
        Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST},
    },
    System::Threading::{AttachThreadInput, GetCurrentThreadId},
    UI::{
        Input::{Ime::ImmGetDefaultIMEWnd, KeyboardAndMouse::*},
        Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub fn button_down() -> bool {
    unsafe {
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
            .iter()
            .any(|k| GetAsyncKeyState(*k as i32) < 0)
    }
}

struct Hook {
    popup: bool,
    moved: Box<dyn Fn(Display, [f64; 2])>,
    appearance: Option<Box<dyn Fn()>>,
}
const SUBCLASS: usize = 1;
/// The top edge the shell last placed or the user dragged the window to.
/// Growing near the bottom of the screen moves the window up; shrinking again
/// returns it to this anchor instead of drifting upward for good.
const ANCHOR: *const u16 = windows_sys::w!("OrderAnchorTop");
unsafe fn set_anchor(h: HWND, top: i32) {
    // Tagged so that a top edge of 0 differs from "not set".
    SetPropW(h, ANCHOR, ((top as u32 as usize) | 1 << 32) as HANDLE);
}
unsafe fn anchor(h: HWND) -> Option<i32> {
    let v = GetPropW(h, ANCHOR) as usize;
    (v != 0).then_some((v & 0xffff_ffff) as u32 as i32)
}
/// Window procedures are entered from Windows: a panic must not unwind into it.
unsafe extern "system" fn subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle(h, msg, wp, lp, id, data)
    }));
    match handled {
        Ok(Some(result)) => result,
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}
unsafe fn handle(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> Option<LRESULT> {
    // `data` is an `Rc<Hook>` owned by the subclass. No reference to it outlives
    // a call that can re-enter this procedure or destroy the window.
    let hook = data as *const Hook;
    match msg {
        WM_STYLECHANGING if wp as i32 == GWL_STYLE => {
            (*(lp as *mut STYLESTRUCT)).styleNew &= !(WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
        }
        WM_NCACTIVATE if (*hook).popup => return Some(DefSubclassProc(h, msg, 1, lp)),
        WM_EXITSIZEMOVE => {
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r) != 0 {
                set_anchor(h, r.top);
                if let Some(m) = display(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)) {
                    let position = [
                        (r.left - m.left) as f64 / m.width as f64,
                        (r.top - m.top) as f64 / m.height as f64,
                    ];
                    // Keep the hook alive even if the callback destroys the window.
                    Rc::increment_strong_count(hook);
                    let owned = Rc::from_raw(hook);
                    (owned.moved)(m, position);
                }
            }
        }
        WM_DWMCOLORIZATIONCOLORCHANGED => {
            if (*hook).appearance.is_some() {
                Rc::increment_strong_count(hook);
                let owned = Rc::from_raw(hook);
                if let Some(callback) = &owned.appearance {
                    callback();
                }
            }
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(h, Some(subclass), id);
            RemovePropW(h, ANCHOR);
            drop(Rc::from_raw(hook));
        }
        _ => {}
    }
    None
}
/// Bring a window to the foreground. When the foreground lock refuses
/// (another process received the last input), briefly share input state with
/// the foreground thread, as Windows permits for attached threads.
///
/// # Safety
/// The caller must own the live target window for the duration of the call.
pub(crate) unsafe fn force_foreground(h: HWND) -> bool {
    unsafe {
        if SetForegroundWindow(h) != 0 && GetForegroundWindow() == h {
            return true;
        }
        let current = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(current, null_mut());
        let ours = GetCurrentThreadId();
        if theirs != 0 && theirs != ours && AttachThreadInput(ours, theirs, 1) != 0 {
            BringWindowToTop(h);
            SetForegroundWindow(h);
            AttachThreadInput(ours, theirs, 0);
        }
        GetForegroundWindow() == h
    }
}

#[derive(Clone, Copy)]
pub struct NativeWindow(isize);
impl NativeWindow {
    /// The caller owns this top-level window and keeps it alive while this handle is used.
    pub fn new(handle: isize) -> Self {
        Self(handle)
    }
    fn hwnd(self) -> HWND {
        self.0 as HWND
    }
    fn attr<T>(self, key: DWMWINDOWATTRIBUTE, value: &T) -> bool {
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd(),
                key as u32,
                (value as *const T).cast(),
                size_of_val(value) as u32,
            ) >= 0
        }
    }
    /// Call on the window's own thread. A second call replaces the first hook.
    pub fn install(
        self,
        popup: bool,
        moved: impl Fn(Display, [f64; 2]) + 'static,
        appearance: Option<Box<dyn Fn()>>,
    ) -> Result<()> {
        unsafe {
            let h = self.hwnd();
            anyhow::ensure!(
                GetWindowThreadProcessId(h, null_mut()) == GetCurrentThreadId(),
                "install window subclass from the window's thread"
            );
            let mut previous = 0usize;
            let replaced = GetWindowSubclass(h, Some(subclass), SUBCLASS, &mut previous) != 0;
            let hook = Rc::into_raw(Rc::new(Hook {
                popup,
                moved: Box::new(moved),
                appearance,
            }));
            if SetWindowSubclass(h, Some(subclass), SUBCLASS, hook as usize) == 0 {
                drop(Rc::from_raw(hook));
                anyhow::bail!(
                    "install window subclass: {}",
                    std::io::Error::last_os_error()
                );
            }
            if replaced && previous != 0 {
                drop(Rc::from_raw(previous as *const Hook));
            }
            let style = GetWindowLongPtrW(h, GWL_STYLE);
            SetWindowLongPtrW(
                h,
                GWL_STYLE,
                style & !((WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as isize),
            );
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(
                h,
                GWL_EXSTYLE,
                (ex | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize),
            );
            SetWindowPos(
                h,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            self.attr(DWMWA_TRANSITIONS_FORCEDISABLED, &1i32);
            self.attr(DWMWA_WINDOW_CORNER_PREFERENCE, &2i32);
            self.attr(DWMWA_BORDER_COLOR, &0xffff_fffeu32);
            Ok(())
        }
    }
    pub fn prepare(self) -> bool {
        if self.attr(DWMWA_CLOAK, &1i32) {
            unsafe {
                ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE);
            }
            true
        } else {
            false
        }
    }
    /// Show, raise and focus. Returns whether the window is still in cloaked mode.
    pub fn reveal(self, cloaked: bool) -> bool {
        let cloaked = self.reveal_without_focus(cloaked);
        unsafe {
            // The caller keeps the NativeWindow alive through reveal.
            force_foreground(self.hwnd());
        }
        cloaked
    }
    /// Show and raise while keeping the current foreground window.
    pub fn reveal_without_focus(self, cloaked: bool) -> bool {
        let h = self.hwnd();
        let cloaked = unsafe {
            if cloaked && self.attr(DWMWA_CLOAK, &0i32) && IsWindowVisible(h) != 0 {
                true
            } else {
                // DWM was reset or the window was hidden: fall back to a plain show.
                self.attr(DWMWA_CLOAK, &0i32);
                ShowWindow(h, SW_SHOWNOACTIVATE);
                false
            }
        };
        unsafe {
            SetWindowPos(
                h,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        cloaked
    }
    /// Hide. Returns whether the window stays in cloaked mode (shown but cloaked).
    /// If cloaking fails it is hidden instead, never shown again uncloaked.
    pub fn dismiss(self, cloaked: bool) -> bool {
        unsafe {
            let stays = cloaked && self.attr(DWMWA_CLOAK, &1i32);
            ShowWindow(self.hwnd(), SW_HIDE);
            if stays {
                ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE);
            }
            stays
        }
    }
    pub fn present_notice(self) {
        unsafe {
            ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE);
            SendMessageW(self.hwnd(), WM_NCACTIVATE, 1, 0);
        }
    }
    pub fn foreground(self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd() }
    }
    /// Activate a visible window without changing whether it is shown.
    pub fn focus_visible(self) -> bool {
        unsafe { IsWindowVisible(self.hwnd()) != 0 && force_foreground(self.hwnd()) }
    }
    /// Explicit focus transfer between our windows on the same UI thread.
    pub fn activate_visible(self) -> bool {
        if self.focus_visible() {
            return true;
        }
        unsafe {
            let h = self.hwnd();
            if IsWindowVisible(h) == 0
                || GetWindowThreadProcessId(h, null_mut()) != GetCurrentThreadId()
            {
                return false;
            }
            // A private desktop can activate a window on its own input queue
            // even when no window on it can be the system foreground window.
            SetActiveWindow(h);
            if GetActiveWindow() != h {
                return false;
            }
            SetFocus(h);
            true
        }
    }
    /// Use the system move loop, including Enter to accept and Escape to cancel.
    pub fn move_with_keyboard(self) -> Result<()> {
        anyhow::ensure!(self.foreground(), "Focus the window to move it");
        if unsafe { PostMessageW(self.hwnd(), WM_SYSCOMMAND, SC_MOVE as usize, 0) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    pub fn place(self, [x, y, w, h]: [i32; 4]) {
        unsafe {
            let set = || {
                SetWindowPos(
                    self.hwnd(),
                    null_mut(),
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            };
            set();
            // Moving onto a monitor with another DPI sends WM_DPICHANGED, whose
            // handler applies Windows' suggested rectangle. Apply ours again.
            let mut r = RECT::default();
            if GetWindowRect(self.hwnd(), &mut r) != 0
                && (r.left, r.top, r.right - r.left, r.bottom - r.top) != (x, y, w, h)
            {
                set();
            }
            set_anchor(self.hwnd(), y);
        }
    }
    pub fn resize(self, height: f64) {
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(self.hwnd(), &mut r) == 0 {
                return;
            }
            let Some(m) = display(MonitorFromWindow(self.hwnd(), MONITOR_DEFAULTTONEAREST)) else {
                return;
            };
            let h = m.px(height).clamp(1, m.height);
            let w = (r.right - r.left).min(m.width);
            if h != r.bottom - r.top {
                let top = anchor(self.hwnd()).unwrap_or(r.top);
                let y = top.clamp(m.top, m.top + m.height - h);
                SetWindowPos(
                    self.hwnd(),
                    null_mut(),
                    r.left,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
    }
    pub fn resize_popup(
        self,
        corner: order_core::settings::Corner,
        height: f64,
        pinned_to_corner: bool,
    ) {
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(self.hwnd(), &mut r) == 0 {
                return;
            }
            let Some(m) = display(MonitorFromWindow(self.hwnd(), MONITOR_DEFAULTTONEAREST)) else {
                return;
            };
            let max_logical = (m.height as f64 * 0.65 / m.scale).max(160.);
            let h = m.px(height.clamp(160., max_logical)).clamp(1, m.height);
            let w = (r.right - r.left).min(m.width);
            if h != r.bottom - r.top {
                let margin = m.px(16.);
                let y = if pinned_to_corner
                    && matches!(
                        corner,
                        order_core::settings::Corner::BottomLeft
                            | order_core::settings::Corner::BottomRight
                    ) {
                    (m.top + m.height - h - margin).clamp(m.top, m.top + m.height - h)
                } else {
                    let top = anchor(self.hwnd()).unwrap_or(r.top);
                    top.clamp(m.top, m.top + m.height - h)
                };
                SetWindowPos(
                    self.hwnd(),
                    null_mut(),
                    r.left,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
    }
    pub fn close_ime(self) {
        unsafe {
            if !self.foreground() {
                return;
            }
            let thread = GetWindowThreadProcessId(self.hwnd(), null_mut());
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(thread, &mut info) != 0 {
                // WebView2's focused child shares this input queue; fall back to
                // the host window when no focus is reported.
                let target = if info.hwndFocus.is_null() {
                    self.hwnd()
                } else {
                    info.hwndFocus
                };
                let ime = ImmGetDefaultIMEWnd(target);
                if !ime.is_null() {
                    SendMessageTimeoutW(
                        ime,
                        WM_IME_CONTROL,
                        6,
                        0,
                        SMTO_ABORTIFHUNG,
                        60,
                        null_mut(),
                    );
                }
            }
        }
    }
}
