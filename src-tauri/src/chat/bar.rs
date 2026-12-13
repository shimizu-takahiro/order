use super::*;
use order_app::chat::wire::{BarRequest, BarThread, ChatBarOpened, ChatBarState, ChatInputGrant};

fn with_bar<T>(
    app: &AppHandle,
    epoch: u64,
    action: impl FnOnce(
        &Settings,
        &crate::storage::Persisted,
        Option<Display>,
        &Chats,
        &mut ConversationState,
    ) -> Result<T>,
) -> Result<T> {
    let runtime = app.state::<Runtime>();
    let monitor = app.state::<LauncherWindow>().display();
    let chats = app.state::<Chats>();
    chats.with_runtime(&runtime, |context, book| {
        ensure!(
            !context.capturing && context.visible_epoch == Some(epoch),
            "This conversation bar is no longer active"
        );
        action(&context.config, &context.prefs, monitor, &chats, book)
    })
}

pub(super) fn validate_epoch(app: &AppHandle, epoch: u64) -> Result<()> {
    with_bar(app, epoch, |_, _, _, _, _| Ok(()))
}

fn pending(t: &Thread) -> Vec<BarRequest> {
    let Some((turn, activity)) = t.view.turns.last().zip(t.activity.as_ref()) else {
        return Vec::new();
    };
    let mut requests = Vec::with_capacity(turn.approvals.len() + turn.forms.len());
    requests.extend(
        turn.approvals
            .iter()
            .filter(|r| activity.live_request(turn, &r.id))
            .cloned()
            .map(BarRequest::Permission),
    );
    requests.extend(
        turn.forms
            .iter()
            .filter(|r| activity.live_request(turn, &r.id))
            .cloned()
            .map(BarRequest::Form),
    );
    requests
}

#[tauri::command]
pub fn chat_bar_get(app: AppHandle, epoch: u64) -> Result<ChatBarState, String> {
    with_bar(&app, epoch, |cfg, _, _, chats, book| {
        let selected = book.book.selected().map(|t| t.view.id.clone());
        let threads = book
            .book
            .threads
            .iter()
            .map(|t| {
                let last = t.view.turns.last();
                BarThread {
                    id: t.view.id.clone(),
                    title: t.view.title.clone(),
                    workspace: t.view.workspace.clone(),
                    provider: t.view.provider.clone(),
                    model: t.view.model.clone(),
                    turn: last.map(|v| v.id.clone()),
                    status: last.map(|v| v.status),
                    savable: t.completed_answer().map(|v| v.id.clone()),
                    pending: pending(t),
                }
            })
            .collect();
        Ok(ChatBarState {
            selected,
            threads,
            writer_error: chats.store.error(),
            shortcut: cfg.hotkeys.popup.clone(),
            opened: chats
                .launcher_conversation_active(epoch)
                .then(|| book.bar_opened.clone())
                .flatten(),
            authority: book
                .surfaces
                .launcher()
                .filter(|_| chats.launcher_conversation_active(epoch))
                .map(|(token, thread)| ChatInputGrant {
                    token: token.to_owned(),
                    thread: thread.to_owned(),
                }),
        })
    })
    .map_err(|e| e.to_string())
}

pub(super) fn open_history(
    app: &AppHandle,
    epoch: u64,
    id: String,
    loaded: Option<Thread>,
) -> Result<()> {
    select_bar(app, epoch, id, true, loaded).map(|_| ())
}

fn select_bar(
    app: &AppHandle,
    epoch: u64,
    id: String,
    open: bool,
    loaded: Option<Thread>,
) -> Result<String> {
    let (authority, opening) = with_bar(app, epoch, |cfg, prefs, monitor, chats, book| {
        if let Some(thread) = loaded {
            book.insert_restored(thread, cfg, prefs, chats);
        }
        book.book.select(&id)?;
        book.desktop.entry(id.clone()).or_default().monitor = monitor;
        let token = book.surfaces.select_launcher(&id);
        chats.launcher_epoch.store(epoch, Ordering::Release);
        let thread = book.book.thread(&id)?;
        thread.unread = false;
        let opening = open.then(|| BarOpening {
            id,
            request: pending(thread).into_iter().next().map(|r| match r {
                BarRequest::Permission(r) => r.id,
                BarRequest::Form(r) => r.id,
            }),
        });
        book.bar_opened = opening.clone();
        Ok((token, opening))
    })?;
    show(app);
    app.state::<Chats>().refresh_bar();
    if let Some(opening) = opening {
        let _ = app.emit_to(
            "launcher",
            "chat-bar-opened",
            ChatBarOpened { epoch, opening },
        );
    }
    Ok(authority)
}

#[tauri::command]
pub async fn chat_select(app: AppHandle, epoch: u64, id: String) -> Result<String, String> {
    shell::on_ui(&app, move |app| select_bar(app, epoch, id, false, None))
        .await
        .and_then(|result| result)
        .map_err(|e| e.to_string())
}

/// Call on the main thread in response to an explicit window navigation action.
pub(super) fn focus_webview(window: &tauri::WebviewWindow) -> Result<()> {
    ensure!(
        shell::native(window).activate_visible(),
        "Could not activate the window"
    );
    window.with_webview(|webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
        let _ = webview.controller().MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
    })?;
    Ok(())
}

#[tauri::command]
pub async fn chat_focus_popup(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
) -> Result<(), String> {
    let app = window.app_handle().clone();
    shell::on_ui(&app, move |app| {
        super::input::with_input(&window, &authority, &id, |_, _, _, state| {
            state.book.select(&id)
        })?;
        show(app);
        let window = shell::window(app, "popup");
        focus_webview(&window).context("Could not focus the transcript")?;
        window.emit("order-popup-focus", &id)?;
        Ok(())
    })
    .await
    .and_then(|result| result)
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn chat_return_to_bar(
    app: AppHandle,
    id: String,
    visibility: String,
) -> Result<(), String> {
    shell::on_ui(&app, move |app| {
        ensure!(
            app.state::<Runtime>()
                .read(|_, _, launcher| !launcher.capturing()),
            "Finish capturing to return to the bar"
        );
        let already_in_bar = {
            let chats = app.state::<Chats>();
            let mut state = chats.book.lock().unwrap();
            ensure!(
                state.surfaces.end_popup(&id, &visibility),
                "This conversation is no longer visible"
            );
            state
                .surfaces
                .launcher()
                .is_some_and(|(_, thread)| thread == id)
        };
        shell::summon_chat(app);
        focus_webview(&shell::window(app, "launcher")).context("Could not focus the bar")?;
        let epoch = app
            .state::<Runtime>()
            .read(|_, _, launcher| launcher.epoch());
        if already_in_bar {
            app.emit_to("launcher", "order-bar-focus", epoch)?;
            Ok(())
        } else {
            select_bar(app, epoch, id, true, None).map(|_| ())
        }
    })
    .await
    .and_then(|result| result)
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn move_surface(window: tauri::WebviewWindow) -> Result<(), String> {
    if !matches!(window.label(), "launcher" | "popup") {
        return Err("Only the launcher and transcript can move".into());
    }
    shell::native(&window)
        .move_with_keyboard()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_leave(window: tauri::WebviewWindow, authority: String, id: String) {
    let chats = window.state::<Chats>();
    let mut state = chats.book.lock().unwrap();
    if window.label() == "launcher"
        && state
            .surfaces
            .accepts(InputSurface::Launcher, &authority, &id)
    {
        state
            .surfaces
            .leave(InputSurface::Launcher, &authority, &id);
        state.bar_opened = None;
        chats.launcher_epoch.store(0, Ordering::Release);
        chats.refresh_bar();
    }
}

pub(crate) fn summon_bar(app: &AppHandle) {
    let runtime = app.state::<Runtime>();
    if !runtime.update(|_, _, launcher| launcher.request_summon(Summon::Conversation)) {
        return;
    }
    let chats = app.state::<Chats>();
    let id = {
        let b = chats.book.lock().unwrap();
        b.book.selected().map(|t| t.view.id.clone())
    };
    let Some(id) = id else {
        shell::summon(app, false);
        return;
    };
    shell::summon_chat(app);
    let epoch = runtime.read(|_, _, launcher| launcher.epoch());
    let _ = select_bar(app, epoch, id, true, None);
}
