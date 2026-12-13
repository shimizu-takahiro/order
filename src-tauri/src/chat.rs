pub(crate) mod bar;
mod execute;
mod history;
pub(crate) mod input;
pub(crate) mod popup;
use execute::Run;
use popup::{PopupProjection, ViewEvents};
mod visibility;
use crate::{
    intake::{Attachments, Batch},
    shell::{self, ChatContext, LauncherWindow, Notifications, Runtime, Summon},
    storage::{now_ms, Files},
    DesktopNative,
};
use anyhow::{ensure, Context, Result};
use history::{Header, Record, Store};
use order_agent::{
    AcpAdapter, AgentAdapter, AgentSession, CancellationToken, ElicitationAnswer, Event, Part,
    ProviderProfile, ResumeUnavailable,
};
use order_app::chat::restore::Restored;
use order_app::chat::{
    surfaces::{InputSurface, Surfaces},
    wire::{BarOpening, ChatBarChanged},
    Activity, Approval, Book, Change, Decision, PermissionDecision, Policy, ThreadView, Turn,
    TurnScope,
};
use order_app::presenter::{DisplayedThread, PresenterStream};
use order_app::workspace::WorkspaceId;
use order_core::settings::Settings;
use order_core::{markdown::Markdown, settings::PermissionPolicy};
use order_win::shell::Display;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{oneshot, Notify};
use uuid::Uuid;
use visibility::{auto_hide, showing};
pub(crate) use visibility::{mark_read, show};

type Thread = order_app::chat::Thread<Batch>;

#[derive(Default)]
struct DesktopThread {
    monitor: Option<Display>,
    arrival: Option<Instant>,
}

#[derive(Default)]
struct ConversationState {
    book: Book<Batch>,
    surfaces: Surfaces,
    desktop: HashMap<String, DesktopThread>,
    bar_opened: Option<BarOpening>,
}

impl ConversationState {
    fn insert_restored(
        &mut self,
        mut thread: Thread,
        cfg: &Settings,
        prefs: &crate::storage::Persisted,
        chats: &Chats,
    ) {
        let id = thread.view.id.clone();
        if self.book.thread(&id).is_ok() {
            return;
        }
        enforce(&mut thread, cfg, prefs, &chats.store);
        chats.open_presenter(&thread);
        self.book.threads.push(thread);
        self.evict(&id, chats);
        if self.surfaces.popup_thread().is_some() {
            self.present(chats);
        }
    }

    fn evict(&mut self, keep: &str, chats: &Chats) {
        for id in self.book.evict(keep) {
            self.desktop.remove(&id);
            chats.archive_presenter(&id);
        }
    }

    fn present(&self, chats: &Chats) {
        chats.presenters.display(DisplayedThread {
            thread: self.surfaces.popup_thread().map(str::to_owned),
            index: self.book.selected,
            count: self.book.threads.len(),
        });
    }
}

/// The policy configured now for a conversation's workspace and agent. A
/// workspace no longer configured falls back to the agent's own policy.
fn configured(
    cfg: &Settings,
    prefs: &crate::storage::Persisted,
    provider: &str,
    workspace_id: Option<WorkspaceId>,
    workspace: &str,
    cwd: &Path,
) -> PermissionPolicy {
    let Some(agent) = cfg.agents.get(provider) else {
        return PermissionPolicy::DenyRequests;
    };
    let fallback = Policy::new(PermissionPolicy::Ask, agent.permission).current();
    crate::workspaces::matching(cfg, prefs, workspace_id, workspace, cwd)
        .and_then(|w| crate::workspaces::for_agent(cfg, prefs, &w, provider).ok())
        .map_or(fallback, |w| w.permission)
}
fn enforce(
    thread: &mut Thread,
    cfg: &Settings,
    prefs: &crate::storage::Persisted,
    store: &Store,
) -> bool {
    let policy = configured(
        cfg,
        prefs,
        &thread.provider_id,
        thread.workspace_id,
        &thread.view.workspace,
        &thread.cwd,
    );
    let profile = thread
        .profile
        .as_ref()
        .and_then(|_| cfg.provider(&thread.provider_id).ok());
    let (changed, decisions) = thread.enforce(policy, profile.as_ref());
    record_decisions(store, &thread.view.id, decisions);
    changed
}

fn prepare_run(
    thread: &mut Thread,
    cfg: &Settings,
    chats: &Chats,
) -> Result<Arc<dyn AgentAdapter>> {
    let profile = cfg.provider(&thread.provider_id)?;
    let adapter = chats.profile_adapter(&profile);
    thread.profile = Some(profile);
    Ok(adapter)
}

fn record_decisions(
    store: &Store,
    thread: &str,
    decisions: impl IntoIterator<Item = PermissionDecision>,
) {
    for decision in decisions {
        store.record(
            thread,
            Record::Decision {
                id: decision.id,
                label: decision.label,
                automatic: decision.automatic,
            },
        );
    }
}
/// After a settings change, hold every open conversation to the new policies.
pub fn apply_policies(app: &AppHandle) {
    let Some(chats) = app.try_state::<Chats>() else {
        return;
    };
    let runtime = app.state::<Runtime>();
    let cfg = chats.with_runtime(&runtime, |context, book| {
        for t in &mut book.book.threads {
            if enforce(t, &context.config, &context.prefs, &chats.store) && t.activity.is_some() {
                if let Some(turn) = t.view.turns.last() {
                    let changes = [
                        Change::approvals(turn),
                        Change::forms(turn),
                        Change::status(turn),
                    ];
                    for change in changes {
                        chats.publish(&t.view.id, change);
                    }
                }
            }
        }
        context.config.clone()
    });
    chats
        .providers
        .lock()
        .unwrap()
        .retain(|id, (profile, _)| cfg.provider(id).as_ref().ok() == Some(profile));
    chats.refresh_bar();
    tray(app);
}
type ProviderCache = HashMap<String, (ProviderProfile, Arc<dyn AgentAdapter>)>;
pub struct Chats {
    pub store: Store,
    book: Mutex<ConversationState>,
    launcher_epoch: AtomicU64,
    presenters: Arc<PresenterStream>,
    popup: Mutex<PopupProjection>,
    render_sources: Mutex<HashMap<String, (PathBuf, Vec<Batch>)>>,
    view_events: Mutex<ViewEvents>,
    wake_view: Notify,
    /// One render runs at a time; streaming updates never wait for it.
    render: Mutex<()>,
    /// Threads with a render pass scheduled.
    rendering: Mutex<std::collections::HashSet<String>>,
    providers: Mutex<ProviderCache>,
}
impl Chats {
    pub fn new(
        root: PathBuf,
        presenters: Arc<PresenterStream>,
        warn: impl Fn(Option<String>) + Send + 'static,
    ) -> Self {
        Self {
            store: Store::new(root, warn),
            book: Default::default(),
            launcher_epoch: AtomicU64::new(0),
            presenters,
            popup: Mutex::default(),
            render_sources: Mutex::default(),
            view_events: Default::default(),
            wake_view: Notify::new(),
            render: Default::default(),
            rendering: Default::default(),
            providers: Default::default(),
        }
    }
    pub fn adapter(&self, cfg: &Settings, provider: &str) -> Result<Arc<dyn AgentAdapter>> {
        Ok(self.profile_adapter(&cfg.provider(provider)?))
    }
    fn profile_adapter(&self, provider: &ProviderProfile) -> Arc<dyn AgentAdapter> {
        let mut cache = self.providers.lock().unwrap();
        if let Some((cached, adapter)) = cache.get(&provider.id) {
            if cached == provider {
                return adapter.clone();
            }
        }
        let adapter: Arc<dyn AgentAdapter> = Arc::new(AcpAdapter::new(provider.clone()));
        cache.insert(provider.id.clone(), (provider.clone(), adapter.clone()));
        adapter
    }
    pub fn visible(&self) -> bool {
        self.book.lock().unwrap().surfaces.popup_thread().is_some()
    }

    pub fn launcher_conversation_active(&self, epoch: u64) -> bool {
        self.launcher_epoch.load(Ordering::Acquire) == epoch
    }

    pub fn reset_launcher_input(&self, retired_epoch: u64) {
        let mut state = self.book.lock().unwrap();
        if self.launcher_epoch.load(Ordering::Relaxed) <= retired_epoch {
            state.surfaces.reset_launcher();
            state.bar_opened = None;
            self.launcher_epoch.store(0, Ordering::Release);
        }
    }

    fn with_runtime<T>(
        &self,
        runtime: &Runtime,
        use_book: impl FnOnce(&ChatContext, &mut ConversationState) -> T,
    ) -> T {
        loop {
            let context = runtime.chat_context();
            let mut book = self.book.lock().unwrap();
            // This is the acceptance point for an action that needs both the
            // current workspace and the conversation. Neither guard nests.
            if runtime.chat_context_current(&context) {
                return use_book(&context, &mut book);
            }
        }
    }

    pub fn start_view_worker(app: &AppHandle) {
        popup::start_presenter(app);
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let chats = app.state::<Chats>();
            loop {
                chats.wake_view.notified().await;
                let view = std::mem::take(&mut *chats.view_events.lock().unwrap());
                if let Some(invalidate) = view.snapshot {
                    let _ = app.emit_to("popup", invalidate, ());
                }
                for event in view.events {
                    if app.emit_to("popup", "thread-event", event).is_err() {
                        let _ = app.emit_to("popup", "chat-resync", ());
                        break;
                    }
                }
                if view.bar {
                    let epoch = app
                        .state::<Runtime>()
                        .read(|_, _, launcher| launcher.visible().then(|| launcher.epoch()));
                    if let Some(epoch) = epoch {
                        let _ =
                            app.emit_to("launcher", "chat-bar-changed", ChatBarChanged { epoch });
                    }
                }
            }
        });
    }

    fn snapshot_changed(&self, event: &'static str) {
        let mut view = self.view_events.lock().unwrap();
        view.events.clear();
        view.snapshot = Some(event);
        self.wake_view.notify_one();
    }

    pub fn refresh_bar(&self) {
        self.view_events.lock().unwrap().bar = true;
        self.wake_view.notify_one();
    }

    fn publish(&self, thread: &str, change: Change) {
        let bar = !matches!(change, Change::Thought { .. } | Change::Tool { .. });
        self.presenters.change(thread, change);
        if bar {
            self.refresh_bar();
        }
    }

    fn open_presenter(&self, thread: &Thread) {
        self.refresh_render_sources(thread);
        self.presenters.open(&thread.view);
    }

    fn archive_presenter(&self, id: &str) {
        self.render_sources.lock().unwrap().remove(id);
        self.presenters.archive(id);
    }

    fn refresh_render_sources(&self, thread: &Thread) {
        self.render_sources.lock().unwrap().insert(
            thread.view.id.clone(),
            (thread.cwd.clone(), thread.batches.clone()),
        );
    }

    pub fn refresh_storage_status(&self) {
        self.presenters.storage_changed(self.store.error());
        self.refresh_bar();
    }
}

fn marked_icon(color: [u8; 4]) -> tauri::image::Image<'static> {
    let icon = tauri::include_image!("./icons/order.png");
    let (w, h) = (icon.width(), icon.height());
    let mut rgba = icon.rgba().to_vec();
    for y in h * 2 / 3..h {
        for x in w * 2 / 3..w {
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&color)
        }
    }
    tauri::image::Image::new_owned(rgba, w, h)
}
pub(crate) fn tray(app: &AppHandle) {
    let state = app.state::<Chats>();
    let b = state.book.lock().unwrap();
    let label = if state.store.error().is_some() {
        "History needs attention"
    } else if b
        .book
        .threads
        .iter()
        .any(|t| t.activity.as_ref().is_some_and(Activity::has_requests))
    {
        "Response needed"
    } else if b.book.threads.iter().any(|t| {
        t.unread
            && t.view
                .turns
                .last()
                .is_some_and(|turn| matches!(turn.status, "failed" | "interrupted"))
    }) {
        "Failed"
    } else if b.book.threads.iter().any(|t| t.activity.is_some()) {
        "Working"
    } else if b.book.threads.iter().any(|t| t.unread) {
        "Unread answer"
    } else {
        ""
    };
    drop(b);
    let warning = app.state::<Notifications>().warning();
    if let Some(tray) = app.tray_by_id("order") {
        let icon = match (warning.is_some(), label) {
            (true, _) | (_, "Response needed" | "Failed" | "History needs attention") => {
                tauri::include_image!("./icons/warning.png")
            }
            (_, "Working") => marked_icon([83, 197, 152, 255]),
            (_, "Unread answer") => marked_icon([113, 179, 255, 255]),
            _ => tauri::include_image!("./icons/order.png"),
        };
        let _ = tray.set_icon(Some(icon));
        let title = warning.unwrap_or_else(|| {
            if label.is_empty() {
                "Order".into()
            } else {
                format!("Order · {label}")
            }
        });
        let _ = tray.set_tooltip(Some(title));
    }
}
pub fn submit(
    app: &AppHandle,
    cfg: &Settings,
    ws: crate::workspaces::Choice,
    text: String,
    batch: Batch,
    follow: bool,
    at: Instant,
) -> Result<()> {
    let chats = app.state::<Chats>();
    let cwd = ws.path.clone();
    let monitor = app.state::<LauncherWindow>().display();
    let prefs = app.state::<Runtime>().read(|_, prefs, _| prefs.clone());
    let mut b = chats.book.lock().unwrap();
    let i = follow
        .then(|| {
            b.book
                .threads
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    prefs.workspace_identities.matches_saved(
                        &ws,
                        t.workspace_id,
                        &t.view.workspace,
                        &t.cwd,
                    )
                })
                .max_by_key(|(_, t)| t.view.turns.last().map(|v| v.started))
                .map(|(i, _)| i)
        })
        .flatten();
    let (i, adapter) = if let Some(i) = i {
        // Continuing an open conversation follows the policy configured now.
        let t = &mut b.book.threads[i];
        chats.store.check_writable(&t.view.id)?;
        ensure!(
            t.activity.is_none(),
            "The last conversation is still working"
        );
        ensure!(
            t.view
                .turns
                .last()
                .is_none_or(|turn| turn.status != "interrupted"),
            "Retry the interrupted turn to continue"
        );
        enforce(t, cfg, &prefs, &chats.store);
        (i, prepare_run(t, cfg, &chats)?)
    } else {
        let profile = cfg.provider(&ws.agent)?;
        let adapter = chats.profile_adapter(&profile);
        let mut view = ThreadView {
            id: Uuid::new_v4().to_string(),
            title: String::new(),
            workspace: ws.name.clone(),
            provider: adapter.name().into(),
            model: String::new(),
            turns: vec![],
        };
        let edge = cfg.actions.ask.image_max_edge.unwrap_or(2000);
        let title = if text.trim().is_empty() {
            batch
                .chips()
                .first()
                .map_or_else(|| "Conversation".into(), |a| a.name.clone())
        } else {
            text.lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .chars()
                .take(100)
                .collect()
        };
        view.title = title;
        chats.store.create(Header {
            version: 1,
            id: view.id.clone(),
            title: view.title.clone(),
            workspace: ws.name,
            workspace_id: Some(ws.id),
            cwd: cwd.clone(),
            agent: ws.agent.clone(),
            provider_title: Some(view.provider.clone()),
            model: ws.model.clone(),
            permission: ws.permission,
            edge,
            created: now_ms(),
            updated: 0,
        })?;
        let mut thread = Thread::new(
            view,
            ws.agent,
            cwd,
            edge,
            ws.model,
            Policy::new(ws.permission, ws.permission),
        );
        thread.workspace_id = Some(ws.id);
        thread.profile = Some(profile);
        b.book.threads.push(thread);
        chats.open_presenter(b.book.threads.last().unwrap());
        (b.book.threads.len() - 1, adapter)
    };
    b.book.selected = i;
    let id = b.book.threads[i].view.id.clone();
    b.evict(&id, &chats);
    let i = b.book.selected;
    let desktop = b.desktop.entry(id).or_default();
    desktop.arrival = Some(at);
    if monitor.is_some() {
        desktop.monitor = monitor;
    }
    let t = &mut b.book.threads[i];
    ensure!(
        t.activity.is_none(),
        "The last conversation is still working"
    );
    t.push(text, batch.chips(), batch, now_ms());
    let run = Run::begin(t, &chats, adapter, None);
    drop(b);
    show(app);
    run.start(app);
    Ok(())
}
#[tauri::command]
pub async fn history_list(app: AppHandle) -> Result<Vec<history::HistoryRow>, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Chats>().store.list())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}
fn load_saved(app: &AppHandle, id: &str) -> Result<Option<Thread>> {
    let chats = app.state::<Chats>();
    if chats
        .book
        .lock()
        .unwrap()
        .book
        .threads
        .iter()
        .any(|t| t.view.id == id)
    {
        return Ok(None);
    }
    let (cfg, prefs) = app
        .state::<Runtime>()
        .read(|cfg, prefs, _| (cfg.clone(), prefs.clone()));
    let mut thread = chats.store.load(
        id,
        |h| cfg.provider_title(&h.agent).into(),
        |h| configured(&cfg, &prefs, &h.agent, h.workspace_id, &h.workspace, &h.cwd),
    )?;
    if thread.workspace_id.is_none() {
        thread.workspace_id =
            crate::workspaces::matching(&cfg, &prefs, None, &thread.view.workspace, &thread.cwd)
                .map(|w| w.id);
    }
    Ok(Some(thread))
}
/// Reopen the workspace's latest saved conversation, so Ctrl+Enter continues
/// it. If it cannot be read, the question starts a new conversation instead.
pub fn restore_recent(app: &AppHandle, ws: &crate::workspaces::Choice) -> Result<()> {
    let chats = app.state::<Chats>();
    let runtime = app.state::<Runtime>();
    let identities = runtime.read(|_, prefs, _| prefs.workspace_identities.clone());
    if let Some(id) = chats.store.recent(ws, &identities)? {
        match load_saved(app, &id) {
            Ok(Some(thread)) => {
                chats.with_runtime(&runtime, |context, book| {
                    book.insert_restored(thread, &context.config, &context.prefs, &chats)
                });
            }
            Ok(None) => {}
            Err(e) => {
                let _ = app.state::<Files>().log.send(
                    serde_json::json!({"event":"restore-error","thread":id,"message":format!("{e:#}")}),
                );
            }
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn history_open(app: AppHandle, id: String, epoch: u64) -> Result<(), String> {
    bar::validate_epoch(&app, epoch).map_err(|e| e.to_string())?;
    let owner = app.clone();
    let target = id.clone();
    let loaded = tauri::async_runtime::spawn_blocking(move || load_saved(&owner, &target))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    shell::on_ui(&app, move |app| bar::open_history(app, epoch, id, loaded))
        .await
        .and_then(|result| result)
        .map_err(|e| e.to_string())
}
