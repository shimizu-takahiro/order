//! Conversation mutations shared by the local launcher and popup.
use super::*;

fn origin(window: &tauri::WebviewWindow) -> Result<InputSurface> {
    match window.label() {
        "launcher" => Ok(InputSurface::Launcher),
        "popup" => Ok(InputSurface::Popup),
        _ => anyhow::bail!("This window cannot interact with conversations"),
    }
}

pub(super) fn with_input<T>(
    window: &tauri::WebviewWindow,
    authority: &str,
    id: &str,
    action: impl FnOnce(
        &Settings,
        &crate::storage::Persisted,
        &Chats,
        &mut ConversationState,
    ) -> Result<T>,
) -> Result<T> {
    let surface = origin(window)?;
    let runtime = window.state::<Runtime>();
    let chats = window.state::<Chats>();
    chats.with_runtime(&runtime, |context, state| {
        ensure!(
            !context.capturing
                && (!matches!(surface, InputSurface::Launcher)
                    || context
                        .visible_epoch
                        .is_some_and(|epoch| chats.launcher_conversation_active(epoch))),
            "This conversation surface is unavailable"
        );
        ensure!(
            state.surfaces.accepts(surface, authority, id),
            "This conversation input is no longer active on this surface"
        );
        action(&context.config, &context.prefs, &chats, state)
    })
}

fn on_turn<T>(
    window: &tauri::WebviewWindow,
    authority: &str,
    id: &str,
    turn: &str,
    action: impl FnOnce(&Settings, &Chats, &mut Thread) -> Result<T>,
) -> Result<T, String> {
    with_input(window, authority, id, |cfg, prefs, chats, state| {
        let thread = state.book.thread(id)?;
        thread.current(turn)?;
        if enforce(thread, cfg, prefs, &chats.store) {
            let turn = thread.current(turn)?;
            for change in [
                Change::approvals(turn),
                Change::forms(turn),
                Change::status(turn),
            ] {
                chats.publish(id, change);
            }
        }
        action(cfg, chats, thread)
    })
    .map_err(|e| e.to_string())
}

fn present_run(window: tauri::WebviewWindow, authority: String, id: String) {
    if window.label() != "launcher" {
        return;
    }
    let owner = window.app_handle().clone();
    let _ = owner.run_on_main_thread(move || {
        let reveal = with_input(&window, &authority, &id, |_, _, _, state| {
            if showing(state, &id) {
                return Ok(false);
            }
            state.book.select(&id)?;
            Ok(true)
        })
        .unwrap_or(false);
        if reveal {
            show(window.app_handle());
        }
    });
}

#[tauri::command]
pub fn chat_reply(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
    turn: String,
    text: String,
    attachments: Vec<String>,
) -> Result<(), String> {
    if text.trim().is_empty() && attachments.is_empty() {
        return Err("Enter a reply or attach a file".into());
    }
    let app = window.app_handle();
    let batch = window
        .state::<Attachments>()
        .resolve(&attachments)
        .map_err(|e| e.to_string())?;
    let run = on_turn(&window, &authority, &id, &turn, |cfg, chats, t| {
        ensure!(
            window.label() == "launcher" || attachments.is_empty(),
            "Use the conversation bar to attach files"
        );
        chats.store.check_writable(&id)?;
        t.can_continue()?;
        let adapter = prepare_run(t, cfg, chats)?;
        t.push(text, batch.chips(), batch, now_ms());
        Ok(Run::begin(t, chats, adapter, None))
    })?;
    present_run(window.clone(), authority, id);
    tray(app);
    run.start(app);
    Ok(())
}

#[tauri::command]
pub fn chat_retry(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
    turn: String,
) -> Result<(), String> {
    let app = window.app_handle();
    let run = on_turn(&window, &authority, &id, &turn, |cfg, chats, t| {
        chats.store.check_writable(&id)?;
        // Prepare only after checking that this run is still eligible.
        ensure!(
            t.activity.is_none() && matches!(t.current(&turn)?.status, "failed" | "interrupted"),
            "This turn cannot be retried"
        );
        let adapter = prepare_run(t, cfg, chats)?;
        let replaces = t.retry(&turn, now_ms())?;
        Ok(Run::begin(t, chats, adapter, Some(replaces)))
    })?;
    present_run(window.clone(), authority, id);
    tray(app);
    run.start(app);
    Ok(())
}

#[tauri::command]
pub fn chat_stop(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
    turn: String,
) -> Result<(), String> {
    let app = window.app_handle();
    let result = on_turn(&window, &authority, &id, &turn, |_, chats, t| {
        let activity = t
            .activity
            .as_mut()
            .context("This turn has already finished")?;
        let turn = t.view.turns.last_mut().unwrap();
        activity.stop(turn)?;
        for change in [
            Change::approvals(turn),
            Change::forms(turn),
            Change::status(turn),
        ] {
            chats.publish(&t.view.id, change);
        }
        Ok(())
    });
    tray(app);
    result
}

#[tauri::command]
pub fn chat_decide(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
    turn: String,
    request: String,
    option: Option<String>,
) -> Result<(), String> {
    let app = window.app_handle();
    let result = on_turn(&window, &authority, &id, &turn, |_, chats, t| {
        let activity = t.activity.as_mut().context("Permission request expired")?;
        let turn = t.view.turns.last_mut().unwrap();
        let result = activity
            .decide(turn, &t.policy, &request, option)
            .map(|decision| record_decisions(&chats.store, &id, [decision]));
        let change = Change::approvals(turn);
        chats.publish(&t.view.id, change);
        result
    });
    tray(app);
    result
}

#[tauri::command]
pub fn chat_elicit(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
    turn: String,
    request: String,
    answer: ElicitationAnswer,
) -> Result<(), String> {
    let app = window.app_handle();
    let result = on_turn(&window, &authority, &id, &turn, |_, chats, t| {
        let activity = t.activity.as_mut().context("Question expired")?;
        let turn = t.view.turns.last_mut().unwrap();
        let label = match &answer {
            ElicitationAnswer::Accept { .. } => "Answered",
            ElicitationAnswer::Decline => "Declined",
            ElicitationAnswer::Cancel => "Cancelled",
        };
        let result = activity.elicit(turn, &request, answer);
        let changes = [Change::forms(turn), Change::approvals(turn)];
        if result.is_ok() {
            chats.store.record(
                &id,
                Record::Elicitation {
                    id: request,
                    label: label.into(),
                },
            );
        }
        for change in changes {
            chats.publish(&t.view.id, change);
        }
        result
    });
    tray(app);
    result
}

fn completed_answer(
    window: &tauri::WebviewWindow,
    authority: &str,
    id: &str,
    turn: &str,
) -> Result<String, String> {
    with_input(window, authority, id, |_, _, _, state| {
        let value = state
            .book
            .thread(id)?
            .completed_answer()
            .filter(|value| value.id == turn)
            .context("Choose the latest completed answer")?;
        Ok(value.raw.clone())
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_copy(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
    turn: String,
) -> Result<String, String> {
    completed_answer(&window, &authority, &id, &turn)
}

#[tauri::command]
pub async fn save_answer(
    window: tauri::WebviewWindow,
    authority: String,
    id: String,
    turn: String,
) -> Result<String, String> {
    let raw = completed_answer(&window, &authority, &id, &turn)?;
    let app = window.app_handle().clone();
    let submitted_at = chrono::Local::now().naive_local();
    tauri::async_runtime::spawn_blocking(move || -> Result<String> {
        let cfg = app.state::<Runtime>().config();
        app.state::<order_app::notes::NoteService>()
            .save_answer(&cfg, &turn, &raw, submitted_at)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}
