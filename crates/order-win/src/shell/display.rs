use order_core::settings::{Corner, MonitorChoice, Placement};
use std::{
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{GetCursorPos, GetForegroundWindow},
    },
};

#[derive(Clone, Debug)]
pub struct Display {
    pub key: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
}
impl Display {
    pub fn px(&self, logical: f64) -> i32 {
        (logical * self.scale).round() as i32
    }
    pub fn launcher(&self, top: Placement, saved: Option<[f64; 2]>, height: f64) -> [i32; 4] {
        let w = self.px(750.).min(self.width);
        let full = self.px(520.).min(self.height);
        let default_y = match top {
            Placement::Center(_) => (self.height - full) / 2,
            Placement::Fraction(f) => (self.height as f64 * f) as i32,
        };
        let h = self.px(height).clamp(1, self.height);
        let (mut x, mut y) = ((self.width - w) / 2, default_y);
        if let Some([sx, sy]) = saved.filter(|p| p.iter().all(|n| n.is_finite())) {
            let saved_x = (sx * self.width as f64).round() as i32;
            let saved_y = (sy * self.height as f64).round() as i32;
            let overlap = |start: i32, size: i32, extent: i32| {
                (start.saturating_add(size).min(extent) - start.clamp(0, extent)).max(0) as i64
            };
            if 2 * overlap(saved_x, w, self.width) * overlap(saved_y, h, self.height)
                >= w as i64 * h as i64
            {
                x = saved_x;
                y = saved_y;
            }
        }
        [
            self.left + x.clamp(0, self.width - w),
            self.top + y.clamp(0, self.height - h),
            w,
            h,
        ]
    }
    pub fn popup(&self, corner: Corner) -> [i32; 4] {
        self.corner(corner, 420., 64.)
    }
    /// The chat popup: 480 logical pixels wide, auto-sized vertically between
    /// 160 logical pixels and 65% of the work area, anchored to the configured
    /// corner or where the user last dragged it on this display.
    pub fn chat(&self, corner: Corner, saved: Option<[f64; 2]>, height: f64) -> [i32; 4] {
        let max_height = (self.height as f64 * 0.65 / self.scale).max(160.);
        let logical_height = height.clamp(160., max_height);
        let [x, y, w, h] = self.corner(corner, 480., logical_height);
        let Some([sx, sy]) = saved.filter(|p| p.iter().all(|n| n.is_finite())) else {
            return [x, y, w, h];
        };
        let at = |fraction: f64, size: i32, extent: i32| {
            ((fraction * extent as f64).round() as i32).clamp(0, (extent - size).max(0))
        };
        [
            self.left + at(sx, w, self.width),
            self.top + at(sy, h, self.height),
            w,
            h,
        ]
    }
    pub fn corner(&self, corner: Corner, width: f64, height: f64) -> [i32; 4] {
        let margin = self.px(16.);
        let w = self.px(width).min(self.width);
        let h = self.px(height).min(self.height);
        let x = if matches!(corner, Corner::TopLeft | Corner::BottomLeft) {
            margin
        } else {
            self.width - w - margin
        };
        let y = if matches!(corner, Corner::TopLeft | Corner::TopRight) {
            margin
        } else {
            self.height - h - margin
        };
        [
            self.left + x.clamp(0, self.width - w),
            self.top + y.clamp(0, self.height - h),
            w,
            h,
        ]
    }
}

unsafe extern "system" fn enumerate(h: HMONITOR, hdc: HDC, r: *mut RECT, data: LPARAM) -> i32 {
    // A panic must not unwind into Windows: stop the enumeration instead.
    std::panic::catch_unwind(|| visit_monitor(h, hdc, r, data)).unwrap_or(0)
}
unsafe fn visit_monitor(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(h, &mut info.monitorInfo) != 0 {
        let n = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let name = String::from_utf16_lossy(&info.szDevice[..n]);
        let r = info.monitorInfo.rcMonitor;
        let work = info.monitorInfo.rcWork;
        if work.right <= work.left || work.bottom <= work.top {
            return 1;
        }
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let key = format!(
            "{name}@{},{}:{}x{}",
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top
        );
        (*(data as *mut Vec<(isize, Display)>)).push((
            h as isize,
            Display {
                key,
                left: work.left,
                top: work.top,
                width: work.right - work.left,
                height: work.bottom - work.top,
                scale: dx.max(1) as f64 / 96.,
            },
        ));
    }
    1
}
pub(super) fn display(handle: HMONITOR) -> Option<Display> {
    let mut displays: Vec<(isize, Display)> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(enumerate),
            &mut displays as *mut _ as isize,
        );
    }
    displays.sort_by(|a, b| a.1.key.cmp(&b.1.key));
    let layout = displays
        .iter()
        .map(|d| d.1.key.as_str())
        .collect::<Vec<_>>()
        .join("|");
    let mut selected = displays
        .iter()
        .find(|d| d.0 == handle as isize)
        .or(displays.first())?
        .1
        .clone();
    selected.key = format!("{layout}/{}", selected.key);
    Some(selected)
}
pub fn target_display(choice: MonitorChoice) -> Option<Display> {
    let h = unsafe {
        match choice {
            MonitorChoice::ActiveWindow => {
                MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY)
            }
            MonitorChoice::Cursor => {
                let mut p = POINT::default();
                GetCursorPos(&mut p);
                MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
            }
            MonitorChoice::Primary => {
                MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
            }
        }
    };
    display(h)
}

#[cfg(test)]
mod tests {
    use super::{Corner, Display, Placement};
    use order_core::settings::Center;
    #[test]
    fn anchor_uses_full_height_and_new_monitor_dpi() {
        let m = Display {
            key: "left".into(),
            left: -1920,
            top: 40,
            width: 1920,
            height: 1040,
            scale: 1.5,
        };
        assert_eq!(
            m.launcher(Placement::Center(Center::Center), None, 200.),
            [-1523, 170, 1125, 300]
        );
        assert_eq!(
            m.launcher(Placement::Fraction(0.25), Some([8., 9.]), 100.)[1],
            300
        );
        assert_eq!(m.popup(Corner::BottomRight), [-654, 960, 630, 96]);
        let compact = m.chat(Corner::BottomRight, None, 220.);
        assert_eq!(compact, [-744, 726, 720, 330]);
    }
}
