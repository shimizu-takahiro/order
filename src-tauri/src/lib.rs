mod appearance;
mod chat;
mod commands;
mod intake;
mod presenter;
mod registered;
mod search;
mod settings;
mod shell;
mod shortcuts;
mod startup;
mod storage;
mod tasks;
mod workspaces;

use order_app::{
    commands::CommandPlan,
    launch::NativeLauncher,
    submission::{Submission, SubmissionOutcome},
    NativeOperation,
};
use order_win::{launch as win_launch, shell as native};
pub use registered::RegisteredOutcome;
use serde_json::json;
use shell::{window, LauncherWindow, Notifications, Runtime, Summon, SummonMetrics};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use storage::Files;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WebviewWindow, WindowEvent,
};

static EARLY_OPEN: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn get_catalog(app: AppHandle) -> order_app::catalog::WireCatalog {
    shell::catalog(&app)
}
#[tauri::command]
fn launcher_ready(app: AppHandle) {
    let pending = app
        .state::<Runtime>()
        .update(|_, _, launcher| launcher.ready());
    match pending {
        Some(Summon::Conversation) => chat::bar::summon_bar(&app),
        Some(Summon::Launcher) => shell::summon(&app, false),
        None => {}
    }
}
#[tauri::command]
fn current_notice(app: AppHandle) -> Option<shell::Notice> {
    app.state::<Notifications>().current()
}
#[tauri::command]
fn notice_rendered(app: AppHandle, id: u64) {
    shell::present_notice(&app, id)
}
#[tauri::command]
fn dismiss_notice(app: AppHandle, id: u64) {
    shell::hide_notice(&app, id)
}
#[tauri::command]
fn dismiss_launcher(app: AppHandle, epoch: u64, blur: bool) -> bool {
    shell::dismiss(&app, Some(epoch), blur)
}
#[tauri::command]
fn button_held() -> bool {
    native::button_down()
}
#[tauri::command]
fn report_painted(
    app: AppHandle,
    epoch: u64,
    frame_ms: f64,
    focused: bool,
) -> Option<shell::Timing> {
    shell::painted(&app, epoch, frame_ms, focused)
}
#[tauri::command]
fn resize_launcher(app: AppHandle, height: f64) {
    if !height.is_finite() {
        return;
    }
    let h = height.clamp(96., 520.);
    if app.state::<LauncherWindow>().change_height(h) {
        shell::native(&window(&app, "launcher")).resize(h);
    }
}
#[tauri::command]
fn resize_popup(app: AppHandle, window: WebviewWindow, height: f64) {
    if window.label() != "popup" || !height.is_finite() {
        return;
    }
    if !app
        .try_state::<chat::Chats>()
        .is_some_and(|chats| chats.visible())
    {
        return;
    }
    let h = height.clamp(160., 1200.);
    if app.state::<LauncherWindow>().change_popup_height(h) {
        let (corner, pinned) = app.state::<Runtime>().read(|cfg, prefs, _| {
            let pinned = app
                .state::<LauncherWindow>()
                .display()
                .is_none_or(|m| !prefs.popup_positions.contains_key(&m.key));
            (cfg.popup.corner, pinned)
        });
        shell::native(&window).resize_popup(corner, h, pinned);
    }
}
#[tauri::command]
fn move_launcher(window: WebviewWindow) -> Result<(), String> {
    if window.label() != "launcher" {
        return Err("Only the launcher can move".into());
    }
    window.start_dragging().map_err(|e| e.to_string())
}
#[tauri::command]
fn reset_position(app: AppHandle) -> Result<(), String> {
    let (m, h) = app.state::<LauncherWindow>().geometry();
    if let Some(m) = m {
        let top = app
            .state::<Runtime>()
            .persist(&app.state::<Files>(), |cfg, prefs, _| {
                prefs.positions.remove(&m.key);
                Ok(cfg.launcher.top)
            })
            .map_err(|e| e.to_string())?;
        shell::native(&window(&app, "launcher")).place(m.launcher(top, None, h));
    }
    Ok(())
}
#[tauri::command]
fn reset_ranking(app: AppHandle) -> Result<(), String> {
    app.state::<Runtime>()
        .persist(&app.state::<Files>(), |_, prefs, _| {
            prefs.ranking.clear();
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let _ = app.emit_to("launcher", "order-catalog", shell::catalog(&app));
    Ok(())
}
#[tauri::command]
async fn submit(
    app: AppHandle,
    window: WebviewWindow,
    epoch: u64,
    request: Submission,
) -> Result<SubmissionOutcome, String> {
    if window.label() != "launcher" {
        return Err("Only the launcher can submit commands".into());
    }
    commands::submit(app, epoch, request)
        .await
        .map_err(|e| format!("{e:#}"))
}
#[tauri::command]
async fn preview_open(
    app: AppHandle,
    window: WebviewWindow,
    epoch: u64,
    request: Submission,
) -> Result<String, String> {
    if window.label() != "launcher" {
        return Err("Only the launcher can preview commands".into());
    }
    commands::preview_open(app, epoch, request)
        .await
        .map_err(|e| format!("{e:#}"))
}
#[tauri::command]
async fn reopen_draft(app: AppHandle, epoch: u64) -> Result<(), String> {
    shell::on_ui(&app, move |app| {
        let still_hidden = app
            .state::<Runtime>()
            .read(|_, _, launcher| !launcher.visible() && launcher.epoch() == epoch);
        if still_hidden {
            shell::summon(app, false);
        }
    })
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
async fn reload_settings(app: AppHandle) {
    settings::reload(&app, true).await;
}
#[tauri::command]
fn quit_app(app: AppHandle) {
    quit(&app)
}
/// Save pending history and state, then exit. Runs off the UI thread so the tray
/// stays responsive, and a stuck disk cannot keep Order from quitting.
fn quit(app: &AppHandle) {
    let owner = app.clone();
    std::thread::spawn(move || {
        let (done, wait) = std::sync::mpsc::channel();
        let flusher = owner.clone();
        std::thread::spawn(move || {
            let _ = flusher.state::<chat::Chats>().store.flush(None);
            flusher.state::<Runtime>().flush(&flusher.state::<Files>());
            let _ = done.send(());
        });
        let _ = wait.recv_timeout(std::time::Duration::from_secs(3));
        owner.exit(0);
    });
}

#[derive(Clone, Copy)]
pub struct DesktopNative {
    pub launch: fn(NativeOperation<'_>) -> anyhow::Result<()>,
    pub code_executable: fn(Option<&Path>) -> anyhow::Result<PathBuf>,
    pub registered: fn(&CommandPlan, &AtomicBool) -> anyhow::Result<RegisteredOutcome>,
    pub paste_target: fn() -> Option<order_win::text_target::TextTarget>,
    pub paste_text: fn(&order_win::text_target::TextTarget, isize, &str) -> anyhow::Result<()>,
    pub clipboard_text: fn(isize, &str) -> anyhow::Result<()>,
    pub clipboard_input: fn() -> anyhow::Result<String>,
    pub selection_input: fn(&order_win::text_target::TextTarget) -> anyhow::Result<String>,
}

impl Default for DesktopNative {
    fn default() -> Self {
        Self {
            launch,
            code_executable: win_launch::code_executable,
            registered: registered::launch_registered,
            paste_target: order_win::text_target::TextTarget::capture,
            paste_text: order_win::text_target::TextTarget::paste,
            clipboard_text: order_win::clipboard::write_text,
            clipboard_input: order_win::clipboard::read_text,
            selection_input: order_win::text_target::TextTarget::selection,
        }
    }
}

impl NativeLauncher for DesktopNative {
    fn launch(&self, operation: NativeOperation<'_>) -> anyhow::Result<()> {
        (self.launch)(operation)
    }
}

pub fn launch(operation: NativeOperation<'_>) -> anyhow::Result<()> {
    match operation {
        NativeOperation::Show(path) => win_launch::show_folder(path),
        NativeOperation::Code {
            executable,
            workspace,
        } => win_launch::open_code(executable, workspace),
        NativeOperation::CodeFile {
            executable,
            path,
            line,
        } => win_launch::open_code_file(executable, path, line),
        NativeOperation::RevealFile(path) => win_launch::reveal_file(path),
        NativeOperation::OpenDocument(path) => win_launch::open_document(path),
        NativeOperation::OpenWeb(url) => win_launch::open_web(url),
        NativeOperation::OpenMailto(url) => win_launch::open_mailto(url),
        NativeOperation::OpenNote(uri) => win_launch::open_note(uri),
    }
}

/// Start the tray shell with its platform adapters.
pub fn run() {
    if order_win::elevated() {
        order_win::alert(
            "Order",
            "Order does not run as administrator. Start it normally so that drag and drop works and agents run with your usual rights.",
        );
        return;
    }
    run_with_inputs(
        DesktopNative::default(),
        order_win::clipboard::read,
        order_win::capture::select,
        false,
    )
}
/// Source boundaries for tests with recording platform adapters.
pub fn run_with_inputs(
    platform: DesktopNative,
    clipboard: fn() -> anyhow::Result<order_win::clipboard::Contents>,
    capture: fn() -> anyhow::Result<Option<Vec<u8>>>,
    isolated_fixture: bool,
) {
    let presenter_output = presenter::Output::from_args();
    let mut context = tauri::generate_context!();
    if isolated_fixture {
        context.config_mut().identifier = format!(
            "io.github.shimizu-takahiro.order.fixture.{}",
            std::process::id()
        );
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if app.try_state::<Runtime>().is_some() {
                shell::summon(app, false)
            } else {
                EARLY_OPEN.store(true, Ordering::SeqCst);
                // Setup may have taken the flag just before it was set.
                if app.try_state::<Runtime>().is_some() && EARLY_OPEN.swap(false, Ordering::SeqCst)
                {
                    shell::summon(app, false)
                }
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            workspaces::workspace_list,
            workspaces::select_workspace,
            workspaces::add_workspace,
            workspaces::list_models,
            workspaces::select_model,
            chat::history_list,
            chat::history_open,
            chat::input::save_answer,
            appearance::get_appearance,
            get_catalog,
            launcher_ready,
            chat::popup::chat_snapshot,
            chat::popup::chat_rendered,
            chat::input::chat_stop,
            chat::popup::chat_hide,
            chat::popup::chat_begin_popup_input,
            chat::popup::chat_end_popup_input,
            chat::bar::chat_bar_get,
            chat::bar::chat_focus_popup,
            chat::bar::chat_return_to_bar,
            chat::bar::move_surface,
            chat::bar::chat_select,
            chat::bar::chat_leave,
            chat::input::chat_copy,
            chat::input::chat_reply,
            chat::input::chat_retry,
            chat::input::chat_decide,
            chat::input::chat_elicit,
            chat::popup::chat_open_link,
            current_notice,
            notice_rendered,
            dismiss_notice,
            dismiss_launcher,
            button_held,
            report_painted,
            resize_launcher,
            resize_popup,
            move_launcher,
            reset_position,
            reset_ranking,
            submit,
            preview_open,
            registered::preview_command,
            registered::run_command,
            registered::confirm_command,
            registered::discard_command_preview,
            registered::activity::command_activity_snapshot,
            registered::activity::command_run_status,
            registered::activity::copy_command_output,
            registered::activity::cancel_command,
            search::start_search,
            search::cancel_search,
            search::activate_search_result,
            tasks::list_tasks,
            tasks::release_tasks,
            reopen_draft,
            intake::sources::attach_bytes,
            intake::download::attach_url,
            intake::page::preview_page,
            intake::sources::attach_clipboard,
            intake::sources::attachment_preview,
            intake::store::remove_attachments,
            intake::screen_capture::start_capture,
            intake::bridge::focus_after_drop,
            presenter::presenter_drag,
            settings::open_settings,
            reload_settings,
            settings::settings_load,
            settings::settings_save,
            settings::settings_test_prompt,
            settings::settings_preview_command,
            settings::settings_test_command,
            settings::settings_open_config,
            settings::settings_pick_path,
            settings::settings_close,
            chat::popup::chat_last_answer,
            quit_app
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let owner = handle.clone();
            let files = storage::Files::open(move |msg| {
                let app = owner.clone();
                let _ = owner.run_on_main_thread(move || shell::notice(&app, msg, true));
            })?;
            let (cfg, config_revision, config_error) = match files.runtime_settings() {
                Ok((cfg, revision)) => (cfg, Some(revision), None),
                Err(e) => (Default::default(), None, Some(format!("{e:#}"))),
            };
            let (mut state, state_error) = match files.read_state() {
                Ok(st) => (st, None),
                Err(e) => (Default::default(), Some(format!("{e:#}"))),
            };
            if config_error.is_none() && state_error.is_none() {
                state.update_workspaces(&cfg, workspaces::home().as_deref());
            }
            let requested = std::env::args_os().skip(1).any(|arg| arg == "--show");
            let history_owner = handle.clone();
            let presenters = std::sync::Arc::new(order_app::presenter::PresenterStream::default());
            app.manage(presenters.clone());
            app.manage(chat::Chats::new(
                files.threads.clone(),
                presenters.clone(),
                move |msg| {
                    let h = history_owner.clone();
                    let _ = history_owner.run_on_main_thread(move || {
                        h.state::<chat::Chats>().refresh_storage_status();
                        if let Some(msg) = msg {
                            shell::notice(&h, msg, true);
                        }
                        chat::tray(&h);
                    });
                },
            ));
            if !isolated_fixture {
                let startup_workspace = workspaces::selected(&cfg, &state);
                if let Ok(adapter) = app
                    .state::<chat::Chats>()
                    .adapter(&cfg, &startup_workspace.agent)
                {
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                        let _ = adapter.warm_up().await;
                    });
                }
            }
            app.manage(settings::Editor::default());
            app.manage(intake::sources::ClipboardReader(clipboard));
            app.manage(intake::screen_capture::CaptureSelection(capture));
            app.manage(intake::Attachments::new());
            app.manage(order_app::notes::NoteService::new(
                order_app::notes::obsidian::ObsidianNotes::new(
                    files.registry.clone(),
                    files.transactions.clone(),
                    order_win::publish_note,
                ),
            ));
            app.manage(search::Workers::start()?);
            app.manage(Mutex::<registered::Runs>::default());
            app.manage(Mutex::<shortcuts::Registration>::default());
            app.manage(settings::scripts::ScriptWatcher::default());
            app.manage(LauncherWindow::default());
            app.manage(Notifications::default());
            app.manage(SummonMetrics::default());
            app.manage(platform);
            app.manage(files);
            app.manage(Runtime::new(cfg.clone(), state, requested));
            chat::Chats::start_view_worker(&handle);
            if let Some(output) = presenter_output {
                output.start(presenters);
            }
            // A second start during setup asked to show the launcher.
            if EARLY_OPEN.swap(false, Ordering::SeqCst) {
                app.state::<Runtime>()
                    .update(|_, _, launcher| launcher.request_summon(Summon::Launcher));
            }
            let launcher = shell::native(&window(&handle, "launcher"));
            intake::bridge::install_bridge(&window(&handle, "launcher"))?;
            let popup = shell::native(&window(&handle, "popup"));
            let owner = handle.clone();
            let appearance_owner = handle.clone();
            launcher.install(
                false,
                move |display, pos| {
                    let files = owner.state::<Files>();
                    let key = display.key.clone();
                    owner.state::<LauncherWindow>().set_display(display);
                    if let Err(e) = owner.state::<Runtime>().persist(&files, |_, prefs, _| {
                        prefs.positions.insert(key, pos);
                        Ok(())
                    }) {
                        let _ = files
                            .log
                            .send(json!({"event":"state-error","message":e.to_string()}));
                    }
                },
                Some(Box::new(move || {
                    appearance::system_changed(&appearance_owner);
                })),
            )?;
            let owner = handle.clone();
            popup.install(
                true,
                move |display, pos| {
                    let files = owner.state::<Files>();
                    if let Err(e) = owner.state::<Runtime>().persist(&files, |_, prefs, _| {
                        prefs.popup_positions.insert(display.key, pos);
                        Ok(())
                    }) {
                        let _ = files
                            .log
                            .send(json!({"event":"state-error","message":e.to_string()}));
                    }
                },
                None,
            )?;
            appearance::apply(&handle, &cfg.appearance);
            app.state::<LauncherWindow>()
                .set_cloaked(launcher.prepare());
            let open = MenuItem::with_id(app, "open", "Open Order", true, None::<&str>)?;
            let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let on_screen_keyboard = MenuItem::with_id(
                app,
                "on-screen-keyboard",
                "On-Screen Keyboard",
                true,
                None::<&str>,
            )?;
            let last =
                MenuItem::with_id(app, "last-answer", "Open Conversation", true, None::<&str>)?;
            let workspaces_menu =
                tauri::menu::Submenu::with_id(app, "workspaces", "Workspaces", true)?;
            let registration = startup::enabled();
            let startup_error = registration
                .as_ref()
                .err()
                .map(|e| format!("Read start-at-sign-in setting: {e:#}"));
            let sign_in = tauri::menu::CheckMenuItem::with_id(
                app,
                "sign-in",
                "Start at sign-in",
                registration.is_ok(),
                registration.unwrap_or(false),
                None::<&str>,
            )?;
            let menu = Menu::with_items(
                app,
                &[
                    &open,
                    &last,
                    &workspaces_menu,
                    &sign_in,
                    &settings,
                    &on_screen_keyboard,
                    &quit,
                ],
            )?;
            app.manage(workspaces::WorkspaceMenu(workspaces_menu));
            let sign_in_status = sign_in.clone();
            TrayIconBuilder::with_id("order")
                .menu(&menu)
                .icon(tauri::include_image!("./icons/order.png"))
                .tooltip("Order")
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, e| match e.id().as_ref() {
                    "open" => shell::summon(app, false),
                    "last-answer" => chat::bar::summon_bar(app),
                    key if key.starts_with("ws:") => {
                        let app = app.clone();
                        let id = key[3..].to_owned();
                        tauri::async_runtime::spawn(async move {
                            if let Err(e) = workspaces::select_tray_workspace(&app, &id).await {
                                let _ = shell::on_ui(&app, move |app| {
                                    shell::notice(app, format!("{e:#}"), true)
                                })
                                .await;
                            }
                        });
                    }
                    "sign-in" => match startup::toggle() {
                        Ok(enabled) => {
                            let _ = sign_in.set_checked(enabled);
                        }
                        Err(e) => {
                            let _ = sign_in.set_checked(startup::enabled().unwrap_or(false));
                            shell::notice(app, format!("Start at sign-in: {e:#}"), true);
                        }
                    },
                    "settings" => settings::open_from_tray(app.clone()),
                    "on-screen-keyboard" => {
                        let app = app.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            if let Err(e) = win_launch::open_keyboard() {
                                let owner = app.clone();
                                let _ = app.run_on_main_thread(move || {
                                    shell::notice(
                                        &owner,
                                        format!("On-Screen Keyboard: {e:#}"),
                                        true,
                                    );
                                });
                            }
                        });
                    }
                    "quit" => crate::quit(app),
                    _ => (),
                })
                .on_tray_icon_event(move |tray, e| {
                    if matches!(
                        e,
                        TrayIconEvent::Click {
                            button: MouseButton::Right,
                            button_state: MouseButtonState::Down,
                            ..
                        }
                    ) {
                        if let Ok(enabled) = startup::enabled() {
                            let _ = sign_in_status.set_checked(enabled);
                        }
                    }

                    if matches!(
                        e,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        shell::summon(tray.app_handle(), true)
                    }
                })
                .build(app)?;
            // At startup there is no previous binding to preserve. Keep the
            // launcher available even when only the popup chord is occupied.
            let launcher_only = order_core::settings::Hotkeys {
                launcher: cfg.hotkeys.launcher.clone(),
                popup: String::new(),
            };
            let registration = shell::apply_settings(&handle, cfg)
                .err()
                .map(|e| format!("{e:#}"));
            if registration.is_some() && !shortcuts::launcher_active(&handle) {
                let _ = shortcuts::apply(&handle, &launcher_only);
            }
            if registration.is_none() {
                if let Some(revision) = config_revision {
                    settings::initial_revision(&handle, revision);
                }
            }
            let owner = handle.clone();
            let files = app.state::<Files>();
            let watcher = storage::watch_config(&files.config, move || {
                settings::queue_reload(owner.clone());
            });
            let watch_error = match watcher {
                Ok(w) => {
                    app.manage(Mutex::new(w));
                    None
                }
                Err(e) => Some(format!("Watch config.toml: {e}")),
            };
            let cfg = app.state::<Runtime>().config();
            let scripts_error = settings::scripts::watch(&handle, &cfg.script_folders)
                .err()
                .map(|error| format!("{error:#}"));
            let warnings = [
                registration,
                startup_error,
                config_error,
                state_error,
                watch_error,
                scripts_error,
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
            if !warnings.is_empty() {
                shell::set_warning(&handle, Some(warnings.join(" · ")))
            }
            let _ = files
                .log
                .send(json!({"event":"started","cloaked":app.state::<LauncherWindow>().cloaked()}));
            Ok(())
        })
        .on_window_event(|w, e| {
            if w.label() == "launcher" && matches!(e, WindowEvent::ThemeChanged(_)) {
                appearance::system_changed(w.app_handle());
            }
            if let WindowEvent::Focused(focused) = e {
                if w.label() == "launcher" {
                    if !focused {
                        if let Some(runtime) = w.try_state::<Runtime>() {
                            runtime.update(|_, _, launcher| {
                                if launcher
                                    .paste_target
                                    .as_ref()
                                    .is_some_and(|target| !target.is_recording())
                                {
                                    launcher.paste_target = None;
                                }
                            });
                        }
                    }
                    let _ = w.emit_to("launcher", "order-activation", *focused);
                } else if w.label() == settings::LABEL {
                    // The launcher is topmost. Raise Settings above it while
                    // active and let other applications cover it on blur.
                    let _ = w.set_always_on_top(*focused);
                } else if w.label() == "popup" && *focused && w.try_state::<chat::Chats>().is_some()
                {
                    chat::mark_read(w.app_handle());
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                if w.label() == "launcher" {
                    shell::dismiss(w.app_handle(), None, false);
                } else if w.label() == settings::LABEL {
                    let _ = w.emit_to(settings::LABEL, settings::CLOSE_REQUESTED, ());
                } else if w.try_state::<chat::Chats>().is_some_and(|c| c.visible()) {
                    chat::popup::chat_hide(w.app_handle().clone());
                } else if let Some(state) = w.try_state::<Notifications>() {
                    let notice = state.current();
                    if let Some(n) = notice {
                        shell::hide_notice(w.app_handle(), n.id)
                    }
                }
            }
        })
        .run(context)
        .expect("run Order");
}
