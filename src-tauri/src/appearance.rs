use crate::shell::{native, window, Runtime};
use order_core::settings::{Appearance, Backdrop};
use order_win::shell as win;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowAppearance {
    tint_strength: u8,
    acrylic: bool,
    clear: bool,
    refraction: bool,
    accent: Option<[u8; 3]>,
}

impl WindowAppearance {
    fn read(appearance: &Appearance) -> Self {
        let translucent = appearance.backdrop != Backdrop::None && win::transparency_enabled();
        Self {
            tint_strength: appearance.tint_strength,
            acrylic: translucent,
            clear: translucent && appearance.backdrop == Backdrop::Clear,
            refraction: appearance.refraction,
            accent: win::accent_color(),
        }
    }
}

#[tauri::command]
pub fn get_appearance(app: AppHandle) -> WindowAppearance {
    WindowAppearance::read(&app.state::<Runtime>().config().appearance)
}

pub fn apply(app: &AppHandle, appearance: &Appearance) {
    let view = WindowAppearance::read(appearance);
    let backdrop = if view.acrylic {
        appearance.backdrop
    } else {
        Backdrop::None
    };
    for label in ["launcher", "popup"] {
        native(&window(app, label)).backdrop(backdrop);
    }
    if let Some(settings) = app.get_webview_window(crate::settings::LABEL) {
        native(&settings).set_window_theme();
    }
    let _ = app.emit("order-appearance", view);
}

pub fn system_changed(app: &AppHandle) {
    if let Some(runtime) = app.try_state::<Runtime>() {
        apply(app, &runtime.config().appearance);
    }
}
