//! A desktop presenter that subscribes to portable conversation updates.
mod render;

use super::*;
use order_app::{
    chat::wire::{Change, ThreadEvent},
    presenter::{Kind, Projection, Update},
};
use tokio::sync::broadcast::error::RecvError;

const VIEW_BACKLOG: usize = 128;

#[derive(Default)]
pub(super) struct ViewEvents {
    pub(super) events: VecDeque<ThreadEvent>,
    pub(super) snapshot: Option<&'static str>,
    pub(super) bar: bool,
}

impl ViewEvents {
    fn push(&mut self, event: ThreadEvent) {
        if self.events.len() >= VIEW_BACKLOG {
            self.events.clear();
            self.snapshot = Some("chat-resync");
        } else {
            self.events.push_back(event);
        }
    }
}

#[derive(Default)]
pub(super) struct PopupProjection {
    source: Projection,
    output: HashMap<String, ThreadOutput>,
}

#[derive(Default)]
struct ThreadOutput {
    turns: HashMap<String, render::TurnRender>,
    seq: u64,
}

impl PopupProjection {
    fn showing(&self, id: &str) -> bool {
        self.source.display.thread.as_deref() == Some(id)
    }

    fn resync(&mut self, source: Projection) {
        self.output.retain(|id, output| {
            let Some(thread) = source.threads.get(id) else {
                return false;
            };
            output
                .turns
                .retain(|id, _| thread.turns.iter().any(|turn| turn.turn.id == *id));
            output.seq += 1;
            true
        });
        self.source = source;
    }

    fn output(&mut self, chats: &Chats, id: &str, change: Change) {
        let shown = self.showing(id);
        let output = self.output.entry(id.into()).or_default();
        output.seq += 1;
        if shown {
            chats.view_events.lock().unwrap().push(ThreadEvent {
                thread: id.into(),
                seq: output.seq,
                change,
            });
            chats.wake_view.notify_one();
        }
    }
}

pub(super) fn start_presenter(app: &AppHandle) {
    let app = app.clone();
    let chats = app.state::<Chats>();
    let (source, mut events) = chats.presenters.subscribe();
    chats.popup.lock().unwrap().resync(source);
    tauri::async_runtime::spawn(async move {
        let chats = app.state::<Chats>();
        loop {
            let mut next = events.recv().await;
            // Apply a burst under one projection lock so snapshots observe it
            // consistently and only one browser drain is needed.
            let mut render = std::collections::HashSet::new();
            {
                let mut popup = chats.popup.lock().unwrap();
                for i in 0..VIEW_BACKLOG {
                    match next {
                        Ok(event) => {
                            popup.source.apply(&event);
                            match event.update {
                                Update::Display(_) => chats.snapshot_changed("chat-changed"),
                                Update::StorageChanged(_) => chats.snapshot_changed("chat-resync"),
                                Update::Archived => {
                                    popup.output.remove(&event.thread);
                                }
                                Update::Opened(_) | Update::Application(_) => {}
                                Update::Text => {
                                    if popup.showing(&event.thread) {
                                        render.insert(event.thread);
                                    }
                                }
                                Update::Turn(change) => {
                                    if let order_app::chat::Change::Turn {
                                        replaces: Some(old),
                                        ..
                                    } = &change
                                    {
                                        popup
                                            .output
                                            .entry(event.thread.clone())
                                            .or_default()
                                            .turns
                                            .remove(old);
                                    }
                                    if matches!(
                                        event.kind,
                                        Kind::Completed | Kind::Failed | Kind::Stopped
                                    ) && popup.showing(&event.thread)
                                    {
                                        render.insert(event.thread.clone());
                                    }
                                    popup.output(&chats, &event.thread, change.into());
                                }
                            }
                        }
                        Err(RecvError::Lagged(_)) => {
                            let (source, receiver) = chats.presenters.subscribe();
                            popup.resync(source);
                            chats.snapshot_changed("chat-resync");
                            events = receiver;
                            break;
                        }
                        Err(RecvError::Closed) => return,
                    }
                    if i + 1 == VIEW_BACKLOG {
                        break;
                    }
                    next = match events.try_recv() {
                        Ok(event) => Ok(event),
                        Err(tokio::sync::broadcast::error::TryRecvError::Empty) => break,
                        Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => {
                            Err(RecvError::Lagged(n))
                        }
                        Err(tokio::sync::broadcast::error::TryRecvError::Closed) => return,
                    };
                }
            }
            for id in render {
                render::schedule(&app, &id);
            }
        }
    });
}

/// Finished turns the subscriber already shows can be returned by ID.
#[tauri::command]
pub async fn chat_snapshot(
    app: AppHandle,
    have: Option<Vec<String>>,
    have_seq: Option<u64>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        render::snapshot(&app, &have.unwrap_or_default(), have_seq)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_hide(app: AppHandle) {
    visibility::hide(&app);
}

/// The transcript is shown without taking focus. Only an explicit user action
/// on the visible transcript activates the window and creates an input grant.
#[tauri::command]
pub async fn chat_begin_popup_input(
    window: tauri::WebviewWindow,
    id: String,
    visibility: String,
) -> Result<String, String> {
    let app = window.app_handle().clone();
    shell::on_ui(&app, move |app| {
        ensure!(
            window.label() == "popup",
            "Only the popup can start this session"
        );
        ensure!(
            app.state::<Runtime>()
                .read(|_, _, launcher| !launcher.capturing()),
            "Finish capturing to interact"
        );
        let chats = app.state::<Chats>();
        ensure!(
            chats.book.lock().unwrap().surfaces.popup_visibility(&id) == Some(visibility.as_str()),
            "This conversation is no longer visible"
        );
        bar::focus_webview(&window).context("Could not focus the conversation")?;
        let token = chats
            .book
            .lock()
            .unwrap()
            .surfaces
            .begin_popup(&id, &visibility);
        token.context("This conversation is no longer visible")
    })
    .await
    .and_then(|result| result)
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_end_popup_input(window: tauri::WebviewWindow, id: String, authority: String) {
    if window.label() == "popup" {
        window.state::<Chats>().book.lock().unwrap().surfaces.leave(
            InputSurface::Popup,
            &authority,
            &id,
        );
    }
}

#[tauri::command]
pub fn chat_rendered(app: AppHandle, id: String) {
    visibility::rendered(&app, &id);
}

/// The latest displayed answer as Markdown, for Ctrl+C and text selection.
#[tauri::command]
pub fn chat_last_answer(app: AppHandle) -> Option<String> {
    app.state::<Chats>().presenters.displayed_answer()
}

#[tauri::command]
pub async fn chat_open_link(app: AppHandle, url: String) -> Result<(), String> {
    let platform = *app.state::<DesktopNative>();
    tauri::async_runtime::spawn_blocking(move || order_app::launch::chat_link(&platform, &url))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use order_app::chat::wire::ViewTurn;

    #[test]
    fn overflow_discards_the_backlog_and_requests_a_full_snapshot() {
        let mut queue = ViewEvents::default();
        for seq in 1..=VIEW_BACKLOG as u64 + 2 {
            queue.push(ThreadEvent {
                thread: "thread".into(),
                seq,
                change: Change::Model {
                    model: "scripted".into(),
                },
            });
            assert!(queue.events.len() <= VIEW_BACKLOG);
        }
        assert_eq!(queue.snapshot, Some("chat-resync"));
        assert_eq!(queue.events.front().unwrap().seq, VIEW_BACKLOG as u64 + 2);
    }

    #[test]
    fn queued_start_payload_keeps_its_own_answer_and_status() {
        let mut turn = Turn::new("Prompt".into(), Vec::new(), 1);
        let change = Change::Turn {
            turn: Box::new(ViewTurn::empty(&turn)),
            replaces: None,
        };
        turn.raw.push_str("A later answer");
        turn.status = "complete";
        let value = serde_json::to_value(ThreadEvent {
            thread: "thread".into(),
            seq: 1,
            change,
        })
        .unwrap();
        assert_eq!(value["thread"], "thread");
        assert_eq!(value["seq"], 1);
        assert_eq!(value["kind"], "turn");
        assert_eq!(value["turn"]["status"], "starting");
        assert_eq!(value["turn"]["answer"]["blocks"], serde_json::json!([]));
        assert_eq!(value["turn"]["answer"]["tail"], "");
        assert!(value["turn"].get("raw").is_none());
    }
}
