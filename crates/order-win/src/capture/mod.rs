mod frame;
use anyhow::{ensure, Result};
pub use frame::Frame;
use frame::*;
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::{DwmFlush, DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
        Gdi::*,
    },
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentProcessId},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
const CLASS: *const u16 = windows_sys::w!("OrderRegionOverlay");
/// A GDI memory DC with a selected bitmap, released on drop.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}
impl Surface {
    /// A 32-bit DIB holding `pixels`, or an uninitialised one for a back buffer.
    fn new(w: i32, h: i32, pixels: Option<&[u32]>) -> Result<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            ensure!(!dc.is_null(), "memory DC unavailable");
            let mut bits = null_mut();
            let bitmap =
                CreateDIBSection(dc, &info(w, h), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                anyhow::bail!("overlay bitmap unavailable");
            }
            if let Some(pixels) = pixels {
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
            }
            let old = SelectObject(dc, bitmap);
            Ok(Self { dc, bitmap, old })
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
struct Overlay {
    window: HWND,
    frame: Frame,
    bright: Surface,
    dim: Surface,
    back: Surface,
}
/// The size label and hint bar resources, released on drop.
struct Label {
    font: HFONT,
    hint_font: HFONT,
    brush: HBRUSH,
    border_pen: HPEN,
    dark_brush: HBRUSH,
    size: SIZE,
    hint_size: SIZE,
    radius: i32,
}
impl Label {
    /// Sized for the densest display, so it reads the same everywhere.
    fn new(scale: f64) -> Self {
        let px = |n: f64| (n * scale).round() as i32;
        unsafe {
            Self {
                font: CreateFontW(
                    -px(13.),
                    0,
                    0,
                    0,
                    FW_SEMIBOLD as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    OUT_DEFAULT_PRECIS as u32,
                    CLIP_DEFAULT_PRECIS as u32,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    windows_sys::w!("Segoe UI"),
                ),
                hint_font: CreateFontW(
                    -px(12.),
                    0,
                    0,
                    0,
                    FW_MEDIUM as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    OUT_DEFAULT_PRECIS as u32,
                    CLIP_DEFAULT_PRECIS as u32,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    windows_sys::w!("Segoe UI"),
                ),
                // COLORREF is 0x00BBGGRR: deep obsidian #14161b + subtle edge #3c414f.
                brush: CreateSolidBrush(0x001b1614),
                border_pen: CreatePen(PS_SOLID, 1, 0x004f413c),
                dark_brush: CreateSolidBrush(0x00120f0d),
                size: SIZE {
                    cx: px(112.),
                    cy: px(28.),
                },
                hint_size: SIZE {
                    cx: px(372.),
                    cy: px(30.),
                },
                radius: px(8.),
            }
        }
    }
}
impl Drop for Label {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.font);
            DeleteObject(self.hint_font);
            DeleteObject(self.brush);
            DeleteObject(self.border_pen);
            DeleteObject(self.dark_brush);
        }
    }
}
struct View {
    screens: Vec<Overlay>,
    desktop: RECT,
    anchor: Option<POINT>,
    cursor: POINT,
    /// Visible top-level windows, front to back, as they were when the
    /// desktop was captured.
    windows: Vec<RECT>,
    label: Label,
}
impl View {
    /// The front window under a point, limited to the displays.
    fn snap(&self, p: POINT) -> Option<RECT> {
        let w = self
            .windows
            .iter()
            .find(|r| unsafe { PtInRect(*r, p) != 0 })?;
        let d = self.desktop;
        let r = RECT {
            left: w.left.max(d.left),
            top: w.top.max(d.top),
            right: w.right.min(d.right),
            bottom: w.bottom.min(d.bottom),
        };
        (r.right > r.left && r.bottom > r.top).then_some(r)
    }
    /// What Enter, a click or a finished drag would capture: the dragged
    /// rectangle, or the window under the pointer before a drag starts.
    fn target(&self) -> Option<RECT> {
        let c = self.cursor;
        match self.anchor {
            Some(a) if a.x != c.x && a.y != c.y => Some(selection(a, c)),
            Some(a) if a.x == c.x && a.y == c.y => self.snap(a),
            Some(_) => None,
            None => self.snap(c),
        }
    }
    /// Where the size label goes: below and right of the pointer, flipped to
    /// stay on the pointer's display.
    fn label_rect(&self) -> Option<RECT> {
        self.target()?;
        let c = self.cursor;
        let SIZE { cx, cy } = self.label.size;
        let screen = self
            .screens
            .iter()
            .map(|s| s.frame.bounds)
            .find(|b| unsafe { PtInRect(b, c) != 0 })
            .unwrap_or(self.desktop);
        let gap = cy / 2 + 4;
        let mut left = c.x + gap;
        let mut top = c.y + gap;
        if left + cx > screen.right {
            left = c.x - gap - cx;
        }
        if top + cy > screen.bottom {
            top = c.y - gap - cy;
        }
        Some(RECT {
            left,
            top,
            right: left + cx,
            bottom: top + cy,
        })
    }
    /// The centered top hint pill on the monitor holding the pointer before drag starts.
    fn hint_rect(&self) -> Option<RECT> {
        if self.anchor.is_some() {
            return None;
        }
        let b = self
            .screens
            .iter()
            .map(|s| s.frame.bounds)
            .find(|b| unsafe { PtInRect(b, self.cursor) != 0 })?;
        let SIZE { cx, cy } = self.label.hint_size;
        let left = b.left + (b.right - b.left - cx) / 2;
        let top = b.top + 18;
        if left < b.left + 8 || b.bottom - b.top <= 18 + cy + 16 {
            return None;
        }
        Some(RECT {
            left,
            top,
            right: left + cx,
            bottom: top + cy,
        })
    }
    /// What painting the current state touches, in virtual-desktop coordinates.
    fn painted(&self) -> RECT {
        let c = self.cursor;
        let mut parts = vec![RECT {
            left: c.x - 10,
            top: c.y - 10,
            right: c.x + 11,
            bottom: c.y + 11,
        }];
        if let Some(s) = self.target() {
            parts.push(RECT {
                left: s.left - 4,
                top: s.top - 4,
                right: s.right + 4,
                bottom: s.bottom + 4,
            });
        }
        parts.extend(self.label_rect());
        parts.extend(self.hint_rect());
        union(parts).unwrap()
    }
}
thread_local! {static VIEW:RefCell<Option<View>>=const{RefCell::new(None)};}

/// Windows calls this procedure: a panic must not unwind into it.
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    std::panic::catch_unwind(|| handle(hwnd, msg, w, l)).unwrap_or_else(|_| {
        PostMessageW(hwnd, WM_APP + 1, 0, 0);
        0
    })
}
unsafe fn handle(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if matches!(msg, WM_CLOSE | WM_DISPLAYCHANGE | WM_CANCELMODE)
        || (msg == WM_ACTIVATEAPP && w == 0)
    {
        PostMessageW(hwnd, WM_APP + 1, 0, 0);
        return 0;
    }
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        VIEW.with_borrow(|view| {
            if let Some((v, s)) = view
                .as_ref()
                .and_then(|v| v.screens.iter().find(|s| s.window == hwnd).map(|s| (v, s)))
            {
                paint(v, s);
                let p = ps.rcPaint;
                BitBlt(
                    dc,
                    p.left,
                    p.top,
                    p.right - p.left,
                    p.bottom - p.top,
                    s.back.dc,
                    p.left,
                    p.top,
                    SRCCOPY,
                );
            }
        });
        EndPaint(hwnd, &ps);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    DefWindowProcW(hwnd, msg, w, l)
}
/// Compose the overlay off screen: the dimmed desktop, the selection at full
/// brightness inside a dual-contrast frame with corner handles, a dual-contrast
/// crosshair, rounded dimension badge, and a quiet top shortcut hint pill.
unsafe fn paint(v: &View, s: &Overlay) {
    let f = &s.frame;
    let b = f.bounds;
    let dc = s.back.dc;
    BitBlt(dc, 0, 0, f.width, f.height, s.dim.dc, 0, 0, SRCCOPY);
    let white = GetStockObject(WHITE_BRUSH);
    let dark = v.label.dark_brush;
    let local_rect = |r: RECT| RECT {
        left: r.left - b.left,
        top: r.top - b.top,
        right: r.right - b.left,
        bottom: r.bottom - b.top,
    };
    if let Some(r) = v.target() {
        let local = local_rect(r);
        BitBlt(
            dc,
            local.left,
            local.top,
            local.right - local.left,
            local.bottom - local.top,
            s.bright.dc,
            local.left,
            local.top,
            SRCCOPY,
        );
        // Dual-contrast outline outside the selection so it reads sharply over
        // both bright white and dark backgrounds while leaving every captured pixel clean.
        FrameRect(
            dc,
            &RECT {
                left: local.left - 2,
                top: local.top - 2,
                right: local.right + 2,
                bottom: local.bottom + 2,
            },
            dark,
        );
        FrameRect(
            dc,
            &RECT {
                left: local.left - 1,
                top: local.top - 1,
                right: local.right + 1,
                bottom: local.bottom + 1,
            },
            white,
        );
        // Subtle 10px corner L-brackets for visual precision.
        let arm = 10.min((local.right - local.left) / 2).min((local.bottom - local.top) / 2);
        if arm >= 4 {
            let corners = [
                RECT { left: local.left - 2, top: local.top - 2, right: local.left + arm, bottom: local.top },
                RECT { left: local.left - 2, top: local.top - 2, right: local.left, bottom: local.top + arm },
                RECT { left: local.right - arm, top: local.top - 2, right: local.right + 2, bottom: local.top },
                RECT { left: local.right, top: local.top - 2, right: local.right + 2, bottom: local.top + arm },
                RECT { left: local.left - 2, top: local.bottom, right: local.left + arm, bottom: local.bottom + 2 },
                RECT { left: local.left - 2, top: local.bottom - arm, right: local.left, bottom: local.bottom + 2 },
                RECT { left: local.right - arm, top: local.bottom, right: local.right + 2, bottom: local.bottom + 2 },
                RECT { left: local.right, top: local.bottom - arm, right: local.right + 2, bottom: local.bottom + 2 },
            ];
            for bar in &corners {
                FillRect(dc, bar, white);
            }
        }
    }
    // Dual-contrast crosshair (dark 3px halo + 1px white core).
    let x = v.cursor.x - b.left;
    let y = v.cursor.y - b.top;
    FillRect(dc, &RECT { left: x - 9, top: y - 1, right: x + 10, bottom: y + 2 }, dark);
    FillRect(dc, &RECT { left: x - 1, top: y - 9, right: x + 2, bottom: y + 10 }, dark);
    FillRect(dc, &RECT { left: x - 8, top: y, right: x + 9, bottom: y + 1 }, white);
    FillRect(dc, &RECT { left: x, top: y - 8, right: x + 1, bottom: y + 9 }, white);

    let draw_pill = |area: &mut RECT, font: HFONT, color: u32, text: &str| {
        let old_brush = SelectObject(dc, v.label.brush);
        let old_pen = SelectObject(dc, v.label.border_pen);
        RoundRect(dc, area.left, area.top, area.right, area.bottom, v.label.radius, v.label.radius);
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            wide.as_mut_ptr(),
            wide.len() as i32,
            area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(dc, old_font);
    };

    // Quiet centered hint pill at the top of the monitor currently holding the pointer.
    if PtInRect(&b, v.cursor) != 0 && v.anchor.is_none() {
        let SIZE { cx, cy } = v.label.hint_size;
        let top = 18;
        let left = (f.width - cx) / 2;
        if left >= 8 && f.height > top + cy + 16 {
            let mut hint_area = RECT { left, top, right: left + cx, bottom: top + cy };
            draw_pill(
                &mut hint_area,
                v.label.hint_font,
                0x00d8d4cf,
                "Drag or click window  \u{00b7}  Space / Arrows  \u{00b7}  Esc cancel",
            );
        }
    }

    if let (Some(r), Some(at)) = (v.target(), v.label_rect()) {
        // Physical pixels: the size the PNG will have.
        let text = format!("{} \u{d7} {}", r.right - r.left, r.bottom - r.top);
        let mut area = local_rect(at);
        draw_pill(&mut area, v.label.font, 0x00f7f5f4, &text);
    }
}
/// Visible top-level windows, front to back, by their visible frame. Order's
/// own windows and click-through overlays are left out.
fn top_windows() -> Vec<RECT> {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        std::panic::catch_unwind(|| {
            let found = &mut *(data as *mut Vec<RECT>);
            if let Some(r) = snap_rect(hwnd) {
                found.push(r);
            }
            (found.len() < 512) as i32
        })
        .unwrap_or(0)
    }
    let mut found = Vec::new();
    unsafe {
        EnumWindows(Some(visit), &mut found as *mut _ as LPARAM);
    }
    found
}
unsafe fn snap_rect(hwnd: HWND) -> Option<RECT> {
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return None;
    }
    if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0 {
        return None;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == GetCurrentProcessId() {
        return None;
    }
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        (&mut cloaked as *mut u32).cast(),
        4,
    ) >= 0
        && cloaked != 0
    {
        return None;
    }
    // The desktop itself is not a window to snap to.
    let mut class = [0u16; 16];
    let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    if matches!(class.as_str(), "Progman" | "WorkerW") {
        return None;
    }
    // The visible frame, without the invisible resize borders.
    let mut r = RECT::default();
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        (&mut r as *mut RECT).cast(),
        size_of::<RECT>() as u32,
    ) < 0
        && GetWindowRect(hwnd, &mut r) == 0
    {
        return None;
    }
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
fn window(rect: RECT) -> Result<Window> {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS,
            windows_sys::w!("Order capture"),
            WS_POPUP,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        ensure!(
            !hwnd.is_null(),
            "create window: {}",
            std::io::Error::last_os_error()
        );
        Ok(Window(hwnd))
    }
}
fn point() -> POINT {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p);
    }
    p
}
/// Wait until the hidden Order windows are gone from the composed desktop.
/// One flush only waits for the next composition, which may still show them.
fn flush() -> Result<()> {
    for _ in 0..2 {
        ensure!(unsafe { DwmFlush() } >= 0, "DwmFlush failed");
    }
    Ok(())
}
/// Repaint what changed: the area the old state painted and the new one.
fn invalidate(before: RECT, after: RECT) {
    VIEW.with_borrow(|v| {
        for s in &v.as_ref().unwrap().screens {
            let b = s.frame.bounds;
            for r in [before, after] {
                let local = RECT {
                    left: r.left - b.left,
                    top: r.top - b.top,
                    right: r.right - b.left,
                    bottom: r.bottom - b.top,
                };
                unsafe {
                    InvalidateRect(s.window, &local, 0);
                }
            }
        }
    });
}
/// Runs on a dedicated thread, after both Order windows have been hidden.
pub fn select() -> Result<Option<Vec<u8>>> {
    select_from(grab)
}
pub fn select_from(grab: impl Fn(RECT) -> Result<Frame>) -> Result<Option<Vec<u8>>> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: unsafe { GetModuleHandleW(null()) },
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_CROSS) },
        lpszClassName: CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() != Some(1410) {
            return Err(e.into());
        }
    }
    let result = (|| -> Result<Option<Vec<u8>>> {
        flush()?;
        let mut screens = vec![];
        let mut windows = vec![];
        for b in monitors()? {
            let frame = grab(b)?;
            ensure!(
                frame.width == b.right - b.left
                    && frame.height == b.bottom - b.top
                    && frame.bounds.left == b.left
                    && frame.bounds.top == b.top
                    && frame.bounds.right == b.right
                    && frame.bounds.bottom == b.bottom
                    && frame.pixels.len() == frame.width as usize * frame.height as usize,
                "Incomplete monitor frame"
            );
            let dim: Vec<u32> = frame.pixels.iter().map(|p| (p >> 1) & 0x7f7f7f).collect();
            let (w, h) = (frame.width, frame.height);
            let bright = Surface::new(w, h, Some(&frame.pixels))?;
            let dim = Surface::new(w, h, Some(&dim))?;
            let back = Surface::new(w, h, None)?;
            let win = window(b)?;
            // Screen recorders and sharing skip the overlay (Windows 10 2004+).
            unsafe {
                SetWindowDisplayAffinity(win.0, WDA_EXCLUDEFROMCAPTURE);
            }
            screens.push(Overlay {
                window: win.0,
                frame,
                bright,
                dim,
                back,
            });
            windows.push(win);
        }
        let desktop = union(screens.iter().map(|s| s.frame.bounds)).unwrap();
        let cursor = point();
        let scale = screens
            .iter()
            .map(|s| unsafe {
                let monitor = MonitorFromWindow(s.window, MONITOR_DEFAULTTONEAREST);
                let (mut x, mut y) = (96, 96);
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                x.max(96) as f64 / 96.
            })
            .fold(1., f64::max);
        VIEW.set(Some(View {
            screens,
            desktop,
            anchor: None,
            cursor,
            windows: top_windows(),
            label: Label::new(scale),
        }));
        for w in &windows {
            unsafe {
                ShowWindow(w.0, SW_SHOWNOACTIVATE);
                InvalidateRect(w.0, null(), 0);
                UpdateWindow(w.0);
            }
        }
        let active = VIEW.with_borrow(|v| {
            v.as_ref()
                .unwrap()
                .screens
                .iter()
                .find(|s| unsafe { PtInRect(&s.frame.bounds, cursor) != 0 })
                .map(|s| s.window)
                .unwrap_or(windows[0].0)
        });
        // Keys (Esc, Enter, arrows) need the overlay in front, not the app the
        // user last typed into.
        unsafe {
            // The overlay windows own the selected handle until this loop exits.
            crate::shell::force_foreground(active);
            SetFocus(active);
        }
        let mut accepted: Option<RECT> = None;
        unsafe {
            loop {
                let mut m = MSG::default();
                if GetMessageW(&mut m, null_mut(), 0, 0) <= 0 {
                    break;
                }
                // Cancel on release: closing on the press would hand the release
                // to the window below, which would open its context menu.
                if matches!(
                    m.message,
                    WM_RBUTTONUP | WM_CLOSE | WM_DISPLAYCHANGE | WM_CANCELMODE
                ) || m.message == WM_APP + 1
                    || (m.message == WM_KEYUP && m.wParam == VK_ESCAPE as usize)
                {
                    break;
                }
                if matches!(m.message, WM_RBUTTONDOWN | WM_CONTEXTMENU) {
                    continue;
                }
                let before = VIEW.with_borrow(|v| v.as_ref().unwrap().painted());
                // Bit 30 is the previous key state. A key held while opening the
                // overlay must receive a fresh press before it can accept a region.
                let fresh_key = m.message == WM_KEYDOWN && m.lParam & (1 << 30) == 0;
                if m.message == WM_LBUTTONUP || (fresh_key && m.wParam == VK_RETURN as usize) {
                    let release = m.message == WM_LBUTTONUP;
                    if release {
                        VIEW.with_borrow_mut(|v| v.as_mut().unwrap().cursor = point());
                        if !GetCapture().is_null() {
                            ReleaseCapture();
                        }
                    }
                    // A release only counts for a press on the overlay.
                    accepted = VIEW.with_borrow(|v| {
                        let v = v.as_ref().unwrap();
                        (!release || v.anchor.is_some())
                            .then(|| v.target())
                            .flatten()
                    });
                    if accepted.is_some() {
                        break;
                    }
                    if release {
                        VIEW.with_borrow_mut(|v| v.as_mut().unwrap().anchor = None);
                    }
                }
                match m.message {
                    WM_LBUTTONDOWN => {
                        SetCapture(m.hwnd);
                        let p = point();
                        VIEW.with_borrow_mut(|v| {
                            let v = v.as_mut().unwrap();
                            v.anchor = Some(p);
                            v.cursor = p;
                        });
                    }
                    WM_MOUSEMOVE => VIEW.with_borrow_mut(|v| v.as_mut().unwrap().cursor = point()),
                    WM_KEYDOWN if fresh_key && m.wParam == VK_SPACE as usize => {
                        let complete = VIEW.with_borrow_mut(|v| {
                            let v = v.as_mut().unwrap();
                            if v.anchor.is_some() {
                                return v.target();
                            }
                            v.anchor = Some(v.cursor);
                            None
                        });
                        if complete.is_some() {
                            accepted = complete;
                            break;
                        }
                    }
                    WM_KEYDOWN if (VK_LEFT as usize..=VK_DOWN as usize).contains(&m.wParam) => {
                        let n = if GetAsyncKeyState(VK_SHIFT as i32) < 0 {
                            10
                        } else {
                            1
                        };
                        let (mut p, d) = VIEW.with_borrow(|v| {
                            let v = v.as_ref().unwrap();
                            (v.cursor, v.desktop)
                        });
                        match m.wParam as u16 {
                            VK_LEFT => p.x -= n,
                            VK_RIGHT => p.x += n,
                            VK_UP => p.y -= n,
                            _ => p.y += n,
                        }
                        p.x = p.x.clamp(d.left, d.right - 1);
                        p.y = p.y.clamp(d.top, d.bottom - 1);
                        // Move the pointer too: the next mouse move would
                        // otherwise jump the selection back to it.
                        SetCursorPos(p.x, p.y);
                        VIEW.with_borrow_mut(|v| v.as_mut().unwrap().cursor = p);
                    }
                    _ => {
                        TranslateMessage(&m);
                        DispatchMessageW(&m);
                        continue;
                    }
                }
                let after = VIEW.with_borrow(|v| v.as_ref().unwrap().painted());
                invalidate(before, after);
            }
            if !GetCapture().is_null() {
                ReleaseCapture();
            }
        }

        let v = VIEW.take().unwrap();
        drop(windows);
        if let Some(r) = accepted {
            let frames = v.screens.into_iter().map(|s| s.frame).collect::<Vec<_>>();
            let mut png = Vec::new();
            encode(&frames, r, &mut png)?;
            Ok(Some(png))
        } else {
            Ok(None)
        }
    })();
    VIEW.take();
    result
}

#[test]
fn a_click_selects_the_front_window_and_a_drag_selects_a_rectangle() {
    let rect = |left, top, right, bottom| RECT {
        left,
        top,
        right,
        bottom,
    };
    let p = |x, y| POINT { x, y };
    let mut v = View {
        screens: vec![],
        desktop: rect(0, 0, 1000, 800),
        anchor: None,
        cursor: p(150, 150),
        // Front to back: a dialog over a window that runs off the display.
        windows: vec![rect(100, 100, 300, 200), rect(50, 50, 1200, 700)],
        label: Label::new(1.),
    };
    let size = |r: Option<RECT>| r.map(|r| (r.left, r.top, r.right, r.bottom));
    assert_eq!(size(v.target()), Some((100, 100, 300, 200)));
    v.cursor = p(900, 600);
    assert_eq!(
        size(v.target()),
        Some((50, 50, 1000, 700)),
        "clipped to the displays"
    );
    v.anchor = Some(p(900, 600));
    assert_eq!(
        size(v.target()),
        Some((50, 50, 1000, 700)),
        "a click without a drag"
    );
    v.cursor = p(909, 604);
    assert_eq!(
        size(v.target()),
        Some((900, 600, 910, 605)),
        "both corners included"
    );
    v.cursor = p(909, 600);
    assert_eq!(v.target().map(|_| ()), None, "a line is not a capture");
    v.anchor = None;
    v.cursor = p(990, 790);
    assert!(v.target().is_none(), "nothing to snap to over the desktop");
    v.cursor = p(980, 690);
    let label = v.label_rect().unwrap();
    assert!(label.right <= 1000 && label.bottom <= 800 && label.right <= 980);
}
