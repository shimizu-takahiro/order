//! Launcher-owned search results and bounded disk work for their queries and actions.
use crate::{
    commands,
    shell::{self, Runtime},
    workspaces, DesktopNative,
};
use anyhow::{ensure, Context, Result};
use order_app::{
    launch::NativeLauncher,
    search::{
        self, SearchBatch, SearchHit, SearchMode, SearchOutcome, SearchRequest, SearchSelection,
        SearchStatus, SearchTarget, SearchVerb,
    },
    NativeOperation,
};
use order_core::settings::Configuration;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::sync::oneshot;

#[derive(Default)]
pub(crate) struct SearchSession {
    generation: u64,
    active: Option<Active>,
}

impl SearchSession {
    pub(crate) fn clear(&mut self) {
        if let Some(active) = self.active.take() {
            active.run.cancelled.store(true, Ordering::Release);
        }
    }

    fn start(&mut self, run: Arc<Run>) -> Result<()> {
        ensure!(
            run.request.generation > self.generation,
            "A newer search replaced this query"
        );
        self.clear();
        self.generation = run.request.generation;
        self.active = Some(Active {
            run,
            rows: HashMap::new(),
            seq: 0,
            activating: false,
        });
        Ok(())
    }

    fn cancel(&mut self, generation: u64) {
        if generation >= self.generation {
            self.generation = generation;
            self.clear();
        }
    }

    fn active_mut(&mut self, run: &Arc<Run>) -> Result<&mut Active> {
        self.active
            .as_mut()
            .filter(|active| Arc::ptr_eq(&active.run, run))
            .context("This search is no longer active")
    }

    pub(crate) fn accepts(&self, selection: &SearchSelection, revision: u64) -> bool {
        self.active.as_ref().is_some_and(|active| {
            let request = &active.run.request;
            active.run.revision == revision
                && request.epoch == selection.epoch
                && request.generation == selection.generation
                && request.workspace_revision == selection.workspace_revision
                && active
                    .rows
                    .get(&selection.row_id)
                    .is_some_and(|row| row.verbs.contains(&selection.verb))
        })
    }
}

struct Active {
    run: Arc<Run>,
    rows: HashMap<String, BoundRow>,
    seq: u64,
    activating: bool,
}

struct BoundRow {
    target: Arc<SearchTarget>,
    verbs: Vec<SearchVerb>,
}

struct Run {
    request: SearchRequest,
    revision: u64,
    root: PathBuf,
    settings: Arc<Configuration>,
    cancelled: AtomicBool,
}

impl Run {
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

struct ScanJob {
    owner: AppHandle,
    run: Arc<Run>,
}

type ActionJob = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct PendingScan {
    job: Option<ScanJob>,
    shutdown: bool,
}

pub(crate) struct Workers {
    pending: Arc<(Mutex<PendingScan>, Condvar)>,
    actions: mpsc::SyncSender<ActionJob>,
}

impl Workers {
    pub(crate) fn start() -> Result<Self> {
        let (actions, jobs) = mpsc::sync_channel::<ActionJob>(1);
        let workers = Self {
            pending: Arc::default(),
            actions,
        };
        std::thread::Builder::new()
            .name("Order search actions".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    job();
                }
            })?;
        // One blocked filesystem call can outlive cancellation. The second
        // worker remains available, and waiting edits replace a single slot.
        for index in 1..=2 {
            let pending = workers.pending.clone();
            std::thread::Builder::new()
                .name(format!("Order search {index}"))
                .spawn(move || {
                    let (queue, ready) = &*pending;
                    loop {
                        let job = {
                            let queue = queue.lock().unwrap();
                            let mut queue = ready
                                .wait_while(queue, |queue| queue.job.is_none() && !queue.shutdown)
                                .unwrap();
                            if queue.shutdown {
                                return;
                            }
                            queue.job.take().unwrap()
                        };
                        if !job.run.cancelled() {
                            scan(job);
                        }
                    }
                })?;
        }
        Ok(workers)
    }

    fn enqueue(&self, job: ScanJob) {
        let (queue, ready) = &*self.pending;
        let mut queue = queue.lock().unwrap();
        if job.run.cancelled() {
            return;
        }
        queue.job = Some(job);
        ready.notify_one();
    }

    async fn action<T: Send + 'static>(
        app: &AppHandle,
        action: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (send, receive) = oneshot::channel();
        app.state::<Workers>()
            .actions
            .try_send(Box::new(move || {
                let _ = send.send(action());
            }))
            .map_err(|_| anyhow::anyhow!("Search file actions are busy. Try again."))?;
        receive.await?
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        let (queue, ready) = &*self.pending;
        let mut queue = queue.lock().unwrap();
        queue.shutdown = true;
        queue.job = None;
        ready.notify_all();
    }
}

#[tauri::command]
pub(crate) fn start_search(
    app: AppHandle,
    window: WebviewWindow,
    request: SearchRequest,
) -> Result<(), String> {
    (|| -> Result<()> {
        ensure!(window.label() == "launcher", "Only the launcher can search");
        search::validate_query(&request.text)?;
        let run = app.state::<Runtime>().update(|settings, state, launcher| {
            ensure!(
                launcher.active(request.epoch),
                "This search is no longer active"
            );
            ensure!(
                state.workspace_revision.to_string() == request.workspace_revision,
                "Workspace or settings changed. Start the search again."
            );
            let root = workspaces::selected(settings, state).path;
            let run = Arc::new(Run {
                request,
                revision: state.workspace_revision,
                root,
                settings: settings.clone(),
                cancelled: AtomicBool::new(false),
            });
            launcher.search.start(run.clone())?;
            Ok(run)
        })?;
        app.state::<Workers>().enqueue(ScanJob {
            owner: app.clone(),
            run,
        });
        Ok(())
    })()
    .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub(crate) fn cancel_search(app: AppHandle, window: WebviewWindow, epoch: u64, generation: u64) {
    if window.label() != "launcher" {
        return;
    }
    app.state::<Runtime>().update(|_, _, launcher| {
        if launcher.visible() && launcher.epoch() == epoch {
            launcher.search.cancel(generation);
        }
    });
}

fn scan(job: ScanJob) {
    let ScanJob { owner, run } = job;
    let summary = search::scan(
        &run.root,
        run.request.mode,
        &run.request.text,
        &run.settings.search,
        || run.cancelled(),
        |hits| publish(&owner, &run, hits, SearchStatus::Running, 0, None),
    );
    publish(
        &owner,
        &run,
        Vec::new(),
        summary.status,
        summary.skipped,
        summary.message,
    );
}

fn publish(
    app: &AppHandle,
    run: &Arc<Run>,
    hits: Vec<SearchHit>,
    status: SearchStatus,
    skipped: usize,
    message: Option<String>,
) {
    let batch = app.state::<Runtime>().update(|_, state, launcher| {
        if state.workspace_revision != run.revision || !launcher.active(run.request.epoch) {
            return None;
        }
        let active = launcher.search.active_mut(run).ok()?;
        let rows = if matches!(status, SearchStatus::Failed | SearchStatus::Cancelled) {
            active.rows.clear();
            Vec::new()
        } else {
            hits.into_iter()
                .map(|hit| {
                    active.rows.insert(
                        hit.row.id.clone(),
                        BoundRow {
                            target: Arc::new(hit.target),
                            verbs: hit.row.verbs.clone(),
                        },
                    );
                    hit.row
                })
                .collect()
        };
        active.seq += 1;
        Some(SearchBatch {
            epoch: run.request.epoch,
            generation: run.request.generation,
            workspace_revision: run.request.workspace_revision.clone(),
            seq: active.seq,
            rows,
            status,
            skipped,
            message,
        })
    });
    // A page that changes scope between this check and emission ignores the
    // batch. Its rows have already been removed from the old selection map.
    if let Some(batch) = batch.filter(|_| !run.cancelled()) {
        let _ = app.emit_to("launcher", "order-search-batch", batch);
    }
}

struct Attempt {
    app: AppHandle,
    run: Arc<Run>,
    target: Arc<SearchTarget>,
}

impl Attempt {
    fn reserve(app: &AppHandle, selection: &SearchSelection) -> Result<Self> {
        app.state::<Runtime>().update(|_, state, launcher| {
            ensure!(
                launcher.active(selection.epoch)
                    && launcher.search.accepts(selection, state.workspace_revision),
                "This search result is no longer selectable"
            );
            let active = launcher.search.active.as_mut().unwrap();
            ensure!(
                !active.activating,
                "A search file action is already in progress"
            );
            let target = active.rows[&selection.row_id].target.clone();
            active.activating = true;
            Ok(Self {
                app: app.clone(),
                run: active.run.clone(),
                target,
            })
        })
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.app.state::<Runtime>().update(|_, _, launcher| {
            if let Ok(active) = launcher.search.active_mut(&self.run) {
                active.activating = false;
            }
        });
    }
}

fn require_current(app: &AppHandle, selection: &SearchSelection) -> Result<()> {
    app.state::<Runtime>().read(|_, state, launcher| {
        ensure!(
            launcher.active(selection.epoch)
                && launcher.search.accepts(selection, state.workspace_revision),
            "This search result is no longer selectable"
        );
        Ok(())
    })
}

#[tauri::command]
pub(crate) async fn activate_search_result(
    app: AppHandle,
    window: WebviewWindow,
    request: SearchSelection,
) -> Result<SearchOutcome, String> {
    async {
        ensure!(
            window.label() == "launcher",
            "Only the launcher can open search results"
        );
        let attempt = Attempt::reserve(&app, &request)?;
        let executable = if request.verb == SearchVerb::Code {
            let Some(executable) = choose_code(&attempt, &request).await? else {
                return Ok(SearchOutcome::KeepEditing);
            };
            Some(executable)
        } else {
            None
        };
        let owner = app.clone();
        Workers::action(&app, move || execute(&owner, attempt, request, executable)).await
    }
    .await
    .map_err(|e: anyhow::Error| format!("{e:#}"))
}

async fn choose_code(attempt: &Attempt, selection: &SearchSelection) -> Result<Option<PathBuf>> {
    let app = &attempt.app;
    let platform = *app.state::<DesktopNative>();
    let configured = attempt.run.settings.editor.code.clone();
    let selection = selection.clone();
    let owner = app.clone();
    let discovered = Workers::action(app, {
        let selection = selection.clone();
        move || {
            require_current(&owner, &selection)?;
            let configured = (configured != Path::new("auto")).then_some(configured);
            Ok((platform.code_executable)(configured.as_deref()).ok())
        }
    })
    .await?;
    if discovered.is_some() {
        return Ok(discovered);
    }
    let for_picker = selection.clone();
    let receive = shell::on_ui(app, move |app| {
        require_current(app, &for_picker)?;
        let (send, receive) = oneshot::channel();
        commands::code_picker(app).pick_file(move |path| {
            let _ = send.send(path);
        });
        Ok::<_, anyhow::Error>(receive)
    })
    .await??;
    let Some(path) = receive.await? else {
        return Ok(None);
    };
    let path = path.into_path()?;
    let owner = app.clone();
    Workers::action(app, move || {
        require_current(&owner, &selection)?;
        (platform.code_executable)(Some(&path)).map(Some)
    })
    .await
}

fn execute(
    app: &AppHandle,
    attempt: Attempt,
    selection: SearchSelection,
    executable: Option<PathBuf>,
) -> Result<SearchOutcome> {
    require_current(app, &selection)?;
    let resolved = attempt.target.revalidate()?;
    require_current(app, &selection)?;
    let operation = match selection.verb {
        SearchVerb::Open => NativeOperation::OpenDocument(&resolved.path),
        SearchVerb::Reveal => NativeOperation::RevealFile(&resolved.path),
        SearchVerb::Code => NativeOperation::CodeFile {
            executable: executable.as_deref().context("VS Code is unavailable")?,
            path: &resolved.path,
            line: resolved.line,
        },
        SearchVerb::Copy => {
            let path = resolved.path.to_str().context("Unsupported file name")?;
            let location = resolved
                .line
                .map_or_else(|| path.to_owned(), |line| format!("{path}:{line}"));
            return Ok(SearchOutcome::Copied { location });
        }
        SearchVerb::Attach => {
            let attachments = app.state::<crate::intake::Attachments>();
            let attachment = attachments.search_file(resolved.path)?;
            if let Err(error) = require_current(app, &selection) {
                attachments.remove(&[attachment.id]);
                return Err(error);
            }
            return Ok(SearchOutcome::Attached { attachment });
        }
    };

    // Accept only on the UI thread and atomically with the current launcher
    // scope. No search lock is held while resolving or launching the file.
    let owner = app.clone();
    let (send, receive) = oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = send.send(shell::dismiss_search(&owner, &selection));
    })?;
    ensure!(
        receive.blocking_recv()?,
        "This search result is no longer selectable"
    );
    if let Err(error) = app.state::<DesktopNative>().launch(operation) {
        let owner = app.clone();
        let message = format!("{error:#}");
        let _ = app.run_on_main_thread(move || shell::notice(&owner, message, true));
        return Err(error);
    }
    let id = match attempt.run.request.mode {
        SearchMode::Find => "find",
        SearchMode::Grep => "grep",
    };
    commands::record_usage(app, "", id);
    Ok(SearchOutcome::Opened)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(generation: u64, root: &Path) -> Arc<Run> {
        Arc::new(Run {
            request: SearchRequest {
                epoch: 2,
                generation,
                workspace_revision: "3".into(),
                mode: SearchMode::Find,
                text: "result".into(),
            },
            revision: 3,
            root: root.to_owned(),
            settings: Arc::default(),
            cancelled: AtomicBool::new(false),
        })
    }

    #[test]
    fn retired_queries_cannot_publish_again_or_activate_rows() {
        let dir = tempfile::Builder::new()
            .prefix("order-search-")
            .tempdir()
            .unwrap();
        std::fs::write(dir.path().join("result.url"), "sample").unwrap();
        let first = run(1, dir.path());
        let next = run(2, dir.path());
        let mut session = SearchSession::default();
        session.start(first.clone()).unwrap();
        let mut hits = Vec::new();
        let summary = search::scan(
            &first.root,
            first.request.mode,
            &first.request.text,
            &first.settings.search,
            || false,
            |batch| hits.extend(batch),
        );
        assert_eq!(
            summary.status,
            SearchStatus::Complete,
            "{:?}",
            summary.message
        );
        assert_eq!(hits.len(), 1);
        let hit = hits.pop().unwrap();
        let mut selection = SearchSelection {
            epoch: 2,
            workspace_revision: "3".into(),
            generation: 1,
            row_id: hit.row.id.clone(),
            verb: SearchVerb::Reveal,
        };
        session.active_mut(&first).unwrap().rows.insert(
            hit.row.id,
            BoundRow {
                target: Arc::new(hit.target),
                verbs: hit.row.verbs,
            },
        );
        assert!(session.accepts(&selection, 3));
        assert!(!session.accepts(&selection, 4));
        selection.verb = SearchVerb::Open;
        assert!(!session.accepts(&selection, 3));
        selection.verb = SearchVerb::Reveal;

        session.start(next.clone()).unwrap();
        assert!(first.cancelled());
        assert!(session.active_mut(&first).is_err());
        assert!(!session.accepts(&selection, 3));
        selection.generation = 2;
        assert!(!session.accepts(&selection, 3));

        session.cancel(1);
        assert!(session.active_mut(&next).is_ok());
        session.clear();
        assert!(session.active_mut(&next).is_err());
        assert!(next.cancelled());
    }

    #[test]
    fn cancel_that_arrives_before_start_retires_the_generation() {
        let mut session = SearchSession::default();
        session.cancel(5);
        assert!(session.start(run(4, Path::new("unused"))).is_err());
        assert!(session.start(run(5, Path::new("unused"))).is_err());
        assert!(session.start(run(6, Path::new("unused"))).is_ok());
    }
}
