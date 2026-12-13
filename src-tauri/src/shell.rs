use crate::{
    storage::{now_ms, Files},
    DesktopNative,
};
use anyhow::Result;
use order_app::presenter::{ApplicationEvent, NoticeLevel};
use order_app::{catalog::WireCatalog, search::SearchSelection, submission::Hidden};
pub use order_core::catalog::{Notice, Timing};
use order_core::settings::Configuration;
use order_win::shell::{self as win, NativeWindow};
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

mod presentation;
mod runtime;

pub(crate) use presentation::{LauncherWindow, Notifications, SummonMetrics};
pub(crate) use runtime::{ChatContext, LauncherSession, Runtime, Summon};

pub fn window(app: &AppHandle, label: &str) -> WebviewWindow {
    app.get_webview_window(label)
        .expect("configured shell window")
}
pub fn native(w: &WebviewWindow) -> NativeWindow {
    NativeWindow::new(w.hwnd().expect("Windows window handle").0 as isize)
}

pub fn catalog(app: &AppHandle) -> WireCatalog {
    let (cfg, workspace, workspace_revision, ranking) =
        app.state::<Runtime>().read(|cfg, state, _| {
            (
                cfg.clone(),
                crate::workspaces::selected(cfg, state),
                state.workspace_revision.to_string(),
                state.ranking.clone(),
            )
        });
    let actions = cfg.registry.for_provider(&cfg, &workspace.agent);
    WireCatalog {
        workspace_id: workspace.id,
        workspace: workspace.name,
        workspace_revision,
        model: workspace.model,
        actions,
        provider: cfg.provider_title(&workspace.agent).into(),
        default_action: cfg.launcher.default_action.clone(),
        pinned: cfg.launcher.pinned.clone(),
        ranking,
        draft_keep_seconds: cfg.launcher.draft_keep_seconds,
        hide_on_blur: cfg.launcher.hide_on_blur,
        refraction: cfg.appearance.refraction && win::transparency_enabled(),
        tint_strength: cfg.appearance.tint_strength,
        hotkey: cfg.hotkeys.launcher.clone(),
    }
}

pub fn summon(app: &AppHandle, toggle: bool) {
    show_launcher(app, toggle, true);
}

pub(crate) fn summon_chat(app: &AppHandle) {
    let epoch = app
        .state::<Runtime>()
        .read(|_, _, launcher| launcher.visible().then(|| launcher.epoch()));
    if let Some(epoch) = epoch {
        refocus_after_drop(app, epoch);
    } else {
        show_launcher(app, false, true);
    }
}

pub(crate) fn resume_after_capture(app: &AppHandle, focus: bool) {
    let window = window(app, "launcher");
    let native = native(&window);
    let surface = app.state::<LauncherWindow>();
    let cloak = surface.cloaked();
    let retained = if focus {
        native.reveal(cloak)
    } else {
        native.reveal_without_focus(cloak)
    };
    if !retained && cloak {
        surface.set_cloaked(false);
    }
    if focus {
        focus_webview(&window, native, false);
    }
    let _ = window.emit("order-tasks-changed", ());
    app.state::<crate::chat::Chats>().refresh_bar();
}

pub(crate) fn refocus_after_drop(app: &AppHandle, epoch: u64) {
    let eligible = app
        .state::<Runtime>()
        .read(|_, _, launcher| launcher.refocusable(epoch));
    if !eligible {
        return;
    }
    let launcher = window(app, "launcher");
    let native = native(&launcher);
    if !native.foreground() && native.focus_visible() {
        focus_webview(&launcher, native, false);
    }
}

fn focus_webview(window: &WebviewWindow, native: NativeWindow, close_ime: bool) {
    let _ = window.with_webview(move |webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
        let _ = webview.controller().MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        if close_ime {
            native.close_ime();
        }
    });
}

fn show_launcher(app: &AppHandle, toggle: bool, focus: bool) {
    let start = Instant::now();
    let runtime = app.state::<Runtime>();
    let surface = app.state::<LauncherWindow>();
    let w = window(app, "launcher");
    let n = native(&w);
    let Some(already_visible) = runtime.update(|_, _, launcher| {
        launcher
            .request_summon(Summon::Launcher)
            .then(|| launcher.visible())
    }) else {
        return;
    };
    if toggle && already_visible && n.foreground() {
        dismiss(app, None, false);
        return;
    }
    let paste_target = if already_visible {
        None
    } else {
        (app.state::<DesktopNative>().paste_target)()
    };
    let cfg = runtime.config();
    let (current_display, height) = surface.geometry();
    let monitor = if already_visible {
        current_display
    } else {
        win::target_display(cfg.launcher.monitor)
    };
    if let Some(m) = monitor {
        let pos = runtime.read(|_, prefs, _| prefs.positions.get(&m.key).copied());
        n.place(m.launcher(cfg.launcher.top, pos, height));
        surface.set_display(m);
    }
    let (epoch, retired_picker) = runtime.update(|_, _, launcher| launcher.show(paste_target));
    app.state::<SummonMetrics>().summoned(epoch, start);
    if let Some(chats) = app.try_state::<crate::chat::Chats>() {
        chats.reset_launcher_input(epoch - 1);
    }
    drop(retired_picker);
    let cloak = surface.cloaked();
    let cloaked = if focus {
        n.reveal(cloak)
    } else {
        n.reveal_without_focus(cloak)
    };
    if !cloaked && cloak {
        surface.set_cloaked(false);
    }
    if focus {
        focus_webview(&w, n, cfg.launcher.ime_off_on_summon);
    }
    let _ = w.emit_to("launcher", "order-summoned", epoch);
    crate::presenter::emit(app, ApplicationEvent::LauncherShown);
}
pub fn dismiss(app: &AppHandle, expected: Option<u64>, blur: bool) -> bool {
    dismiss_impl(app, expected, blur, None)
}
pub fn dismiss_submission(app: &AppHandle, epoch: u64, id: &str, revision: u64) -> bool {
    dismiss_impl(
        app,
        Some(epoch),
        false,
        Some(Handoff::Submission { id, revision }),
    )
}
pub(crate) fn dismiss_search(app: &AppHandle, selection: &SearchSelection) -> bool {
    dismiss_impl(
        app,
        Some(selection.epoch),
        false,
        Some(Handoff::Search(selection)),
    )
}

#[derive(Clone, Copy)]
enum Handoff<'a> {
    Submission { id: &'a str, revision: u64 },
    Search(&'a SearchSelection),
}

fn dismiss_impl(
    app: &AppHandle,
    expected: Option<u64>,
    blur: bool,
    handoff: Option<Handoff<'_>>,
) -> bool {
    let surface = app.state::<LauncherWindow>();
    let w = window(app, "launcher");
    let n = native(&w);
    if blur
        && (n.foreground()
            || win::button_down()
            || app
                .get_webview_window(crate::settings::LABEL)
                .is_some_and(|settings| native(&settings).foreground()))
    {
        return false;
    }
    let transition = app.state::<Runtime>().update(|_, prefs, launcher| {
        let epoch = launcher.epoch();
        if !launcher.active(expected.unwrap_or(epoch)) {
            return None;
        }
        let current = match handoff {
            Some(Handoff::Submission { revision, .. }) => prefs.workspace_revision == revision,
            Some(Handoff::Search(selection)) => {
                launcher.search.accepts(selection, prefs.workspace_revision)
            }
            None => true,
        };
        current.then(|| (epoch, launcher.dismiss()))
    });
    let Some((epoch, retired_picker)) = transition else {
        return false;
    };
    if let Some(chats) = app.try_state::<crate::chat::Chats>() {
        chats.reset_launcher_input(epoch);
    }
    let cloak = surface.cloaked();
    if !n.dismiss(cloak) && cloak {
        // DWM refused to cloak: the window is hidden now, and shown normally later.
        surface.set_cloaked(false);
    }
    drop(retired_picker);
    let _ = app
        .state::<Files>()
        .log
        .send(json!({"event":"dismiss","epoch":epoch,"blur":blur}));
    let _ = w.emit_to(
        "launcher",
        "order-hidden",
        Hidden {
            epoch,
            at: now_ms(),
            submission_id: match handoff {
                Some(Handoff::Submission { id, .. }) => Some(id),
                _ => None,
            },
        },
    );
    crate::presenter::emit(app, ApplicationEvent::LauncherHidden);
    true
}

pub fn notice(app: &AppHandle, text: String, warning: bool) {
    let value = app.state::<Notifications>().issue(text, warning);
    let _ = app.emit_to("popup", "order-notice", value);
    crate::presenter::emit(
        app,
        ApplicationEvent::Notice(Some(if warning {
            NoticeLevel::Warning
        } else {
            NoticeLevel::Information
        })),
    );
}
pub fn hide_notice(app: &AppHandle, id: u64) {
    if !app.state::<Notifications>().expire(id) {
        return;
    }
    let _ = app.emit_to("popup", "notice-expired", id);
    crate::presenter::emit(app, ApplicationEvent::Notice(None));
    if !app.state::<crate::chat::Chats>().visible() {
        native(&window(app, "popup")).dismiss(false);
    }
}
pub fn present_notice(app: &AppHandle, id: u64) {
    let Some(notice) = app
        .state::<Notifications>()
        .current()
        .filter(|notice| notice.id == id)
    else {
        return;
    };
    let runtime = app.state::<Runtime>();
    let Some(cfg) = runtime.read(|cfg, _, launcher| (!launcher.capturing()).then(|| cfg.clone()))
    else {
        return;
    };
    let warning = notice.warning;
    let monitor = app.state::<LauncherWindow>().display();
    let n = native(&window(app, "popup"));
    if !app.state::<crate::chat::Chats>().visible() {
        if let Some(m) = monitor.or_else(|| win::target_display(cfg.launcher.monitor)) {
            n.place(m.popup(cfg.popup.corner))
        }
        n.present_notice();
    }
    let _ = app
        .state::<Files>()
        .log
        .send(json!({"event":"notice","id":id,"warning":warning,"foreground":n.foreground()}));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(if warning { 6000 } else { 1500 })).await;
        let owner = app.clone();
        let _ = app.run_on_main_thread(move || hide_notice(&owner, id));
    });
}

pub fn set_warning(app: &AppHandle, message: Option<String>) {
    app.state::<Notifications>().set_warning(message.clone());
    crate::chat::tray(app);
    if let Some(msg) = message {
        notice(app, msg, true);
    }
}
pub fn apply_settings(app: &AppHandle, cfg: Arc<Configuration>) -> Result<()> {
    crate::shortcuts::apply(app, &cfg.hotkeys)?;
    publish_settings(app, cfg);
    Ok(())
}

pub(crate) fn publish_settings(app: &AppHandle, cfg: Arc<Configuration>) {
    let (folders_changed, saved) = app.state::<Runtime>().publish_config(
        &app.state::<Files>(),
        cfg.clone(),
        crate::workspaces::home().as_deref(),
    );
    let state_error = saved.err();
    crate::appearance::apply(app, &cfg.appearance);
    crate::chat::apply_policies(app);
    let shortcut_error = crate::shortcuts::release_unused(app).err();
    let menu_error = crate::workspaces::refresh_menu(app).err();
    let scripts_error = if folders_changed {
        crate::settings::scripts::watch(app, &cfg.script_folders).err()
    } else {
        None
    };
    let warnings: Vec<_> = [shortcut_error, menu_error, scripts_error, state_error]
        .into_iter()
        .flatten()
        .map(|error| format!("{error:#}"))
        .collect();
    set_warning(app, (!warnings.is_empty()).then(|| warnings.join(" · ")));
    let _ = app.emit_to("launcher", "order-catalog", catalog(app));
    let _ = app.emit_to("launcher", "order-tasks-changed", ());
}
pub fn retry_shortcut_cleanup(app: &AppHandle) {
    let error = crate::shortcuts::release_unused(app).err();
    if let Some(error) = error {
        set_warning(app, Some(format!("{error:#}")));
    } else {
        let shortcut_warning = app
            .state::<Notifications>()
            .warning()
            .as_deref()
            .is_some_and(|warning| warning.starts_with("Could not release shortcuts"));
        if shortcut_warning {
            set_warning(app, None);
        }
    }
}

pub(crate) async fn on_ui<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(&AppHandle) -> T + Send + 'static,
) -> Result<T> {
    let owner = app.clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = send.send(f(&owner));
    })?;
    Ok(receive.await?)
}
pub fn painted(app: &AppHandle, epoch: u64, frame_ms: f64, focused: bool) -> Option<Timing> {
    if !app
        .state::<Runtime>()
        .read(|_, _, launcher| launcher.epoch() == epoch)
    {
        return None;
    }
    let (timing, warm) = app.state::<SummonMetrics>().painted(epoch, frame_ms)?;
    let _ = app.state::<Files>().log.send(json!({
        "event": "summon", "epoch": epoch, "warm": warm, "focused": focused,
        "ms": timing.ms, "frame_ms": frame_ms, "warm_p95_ms": timing.p95,
    }));
    Some(timing)
}
