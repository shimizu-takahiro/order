use super::NativeWindow;
use order_core::settings::Backdrop;
use std::{
    ffi::c_void,
    mem::{size_of, size_of_val},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::*,
    System::{
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        Registry::*,
    },
    UI::Controls::MARGINS,
};

fn personalization(name: *const u16) -> bool {
    let mut enabled = 1u32;
    let mut bytes = size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows_sys::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut enabled as *mut u32).cast(),
            &mut bytes,
        );
    }
    enabled != 0
}

pub fn transparency_enabled() -> bool {
    personalization(windows_sys::w!("EnableTransparency"))
}

fn use_dark_mode() -> bool {
    !personalization(windows_sys::w!("AppsUseLightTheme"))
}

pub fn accent_color() -> Option<[u8; 3]> {
    let (mut color, mut opaque) = (0u32, 0);
    // DWM supplies alpha, red, green and blue in that order.
    if unsafe { DwmGetColorizationColor(&mut color, &mut opaque) } < 0 {
        return None;
    }
    let [_, red, green, blue] = color.to_be_bytes();
    Some([red, green, blue])
}

impl NativeWindow {
    /// Syncs the native Windows 11 title bar dark-mode attribute with the system theme.
    pub fn set_window_theme(self) {
        let dark = use_dark_mode();
        self.attr(DWMWA_USE_IMMERSIVE_DARK_MODE, &i32::from(dark));
    }

    pub fn backdrop(self, kind: Backdrop) {
        let dark = use_dark_mode();
        self.attr(DWMWA_USE_IMMERSIVE_DARK_MODE, &i32::from(dark));
        unsafe {
            let acrylic = matches!(kind, Backdrop::Acrylic);
            // Extending the frame (-1 for full Acrylic, 1px top inset for Solid)
            // keeps Windows 11's soft native elevation shadow on borderless windows.
            // Clear and AcrylicAccent keep zero frame margins so WebView2 alpha blends cleanly.
            let margins = if acrylic {
                MARGINS {
                    cxLeftWidth: -1,
                    cxRightWidth: -1,
                    cyTopHeight: -1,
                    cyBottomHeight: -1,
                }
            } else if kind == Backdrop::None {
                MARGINS {
                    cxLeftWidth: 0,
                    cxRightWidth: 0,
                    cyTopHeight: 1,
                    cyBottomHeight: 0,
                }
            } else {
                MARGINS {
                    cxLeftWidth: 0,
                    cxRightWidth: 0,
                    cyTopHeight: 0,
                    cyBottomHeight: 0,
                }
            };
            DwmExtendFrameIntoClientArea(self.hwnd(), &margins);
            if !acrylic {
                self.attr(DWMWA_SYSTEMBACKDROP_TYPE, &1i32);
            }
            // Reset the legacy accent when switching back to a system backdrop or Clear.
            #[repr(C)]
            struct Accent {
                state: u32,
                flags: u32,
                tint: u32,
                animation: u32,
            }
            #[repr(C)]
            struct Attribute {
                kind: u32,
                data: *mut c_void,
                size: usize,
            }
            type SetAccent = unsafe extern "system" fn(HWND, *mut Attribute) -> i32;
            if let Some(proc) = GetProcAddress(
                GetModuleHandleW(windows_sys::w!("user32.dll")),
                c"SetWindowCompositionAttribute".as_ptr().cast(),
            ) {
                let call: SetAccent = std::mem::transmute(proc);
                let mut accent = Accent {
                    state: if kind == Backdrop::AcrylicAccent {
                        4
                    } else {
                        0
                    },
                    flags: 2,
                    // Use minimal non-zero alpha so DWM blur stays active while
                    // the CSS tint slider controls shading across 0%..100%.
                    tint: if dark { 0x0111_1215 } else { 0x01fa_fbfc },
                    animation: 0,
                };
                call(
                    self.hwnd(),
                    &mut Attribute {
                        kind: 19,
                        data: (&mut accent as *mut Accent).cast(),
                        size: size_of_val(&accent),
                    },
                );
            }
            if acrylic {
                self.attr(DWMWA_SYSTEMBACKDROP_TYPE, &3i32);
            }
        }
    }
}
