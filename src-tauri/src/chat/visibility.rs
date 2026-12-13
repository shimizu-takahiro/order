//! Chat window visibility and native controls.
use super::*;

/// Whether shell controls currently target this thread.
pub(super) fn showing(state: &ConversationState, id: &str) -> bool {
    state.surfaces.popup_thread() == Some(id)
}

pub(crate) fn show(app: &AppHandle) {
    let state = app.state::<Chats>();
    let monitor = {
        let mut b = state.book.lock().unwrap();
        let Some(t) = b.book.selected() else {
            return;
        };
        let id = t.view.id.clone();
        let monitor = b
            .desktop
            .get(&id)
            .and_then(|desktop| desktop.monitor.clone());
        b.surfaces.show_popup(&id);
        b.present(&state);
        monitor
    };
    let runtime = app.state::<Runtime>();
    if runtime.read(|_, _, launcher| launcher.capturing()) {
        return;
    }
    let n = shell::native(&shell::window(app, "popup"));
    if let Some(m) = monitor {
        let (corner, saved) = runtime
            .read(|cfg, prefs, _| (cfg.popup.corner, prefs.popup_positions.get(&m.key).copied()));
        let height = app.state::<shell::LauncherWindow>().popup_height();
        n.place(m.chat(corner, saved, height));
    }
    n.present_notice();
    tray(app);
}
pub(crate) fn mark_read(app: &AppHandle) {
    let chats = app.state::<Chats>();
    let mut b = chats.book.lock().unwrap();
    mark_displayed_read(&mut b);
    drop(b);
    tray(app);
}
fn mark_displayed_read(state: &mut ConversationState) {
    let Some(id) = state.surfaces.popup_thread().map(str::to_owned) else {
        return;
    };
    if let Ok(thread) = state.book.thread(&id) {
        thread.unread = false;
    }
}
pub(super) fn hide(app: &AppHandle) {
    let chats = app.state::<Chats>();
    {
        let mut b = chats.book.lock().unwrap();
        mark_displayed_read(&mut b);
        b.surfaces.hide_popup();
        b.present(&chats);
    }
    shell::native(&shell::window(app, "popup")).dismiss(false);
    tray(app)
}
pub(super) fn rendered(app: &AppHandle, id: &str) {
    let chats = app.state::<Chats>();
    let arrival = chats
        .book
        .lock()
        .unwrap()
        .desktop
        .get_mut(id)
        .and_then(|t| t.arrival.take());
    if let Some(start) = arrival {
        let native = shell::native(&shell::window(app, "popup"));
        let _=app.state::<Files>().log.send(serde_json::json!({"event":"ask-popup","ms":start.elapsed().as_secs_f64()*1000.,"foreground":native.foreground()}));
    }
}
/// Hide the popup `seconds` after an answer finishes, unless the user has
/// focused it, another conversation is shown, or the conversation moved on.
pub(super) fn auto_hide(app: &AppHandle, thread: String, turn: String, seconds: u32) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(seconds.into())).await;
        let _ = shell::on_ui(&app, move |app| {
            let idle = {
                let chats = app.state::<Chats>();
                let mut b = chats.book.lock().unwrap();
                showing(&b, &thread)
                    && b.book.thread(&thread).is_ok_and(|t| {
                        t.view.id == thread
                            && t.activity.is_none()
                            && t.view.turns.last().is_some_and(|v| v.id == turn)
                    })
            };
            if idle && !shell::native(&shell::window(app, "popup")).foreground() {
                hide(app)
            }
        })
        .await;
    });
}
