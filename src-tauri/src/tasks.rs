use crate::shell::Runtime;
#[cfg(test)]
mod tests;
use anyhow::{ensure, Context, Result};
use chrono::Local;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use order_app::notes::{NoteService, RecentTasks, TaskSelection};
use order_core::catalog::TaskRow;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::{AppHandle, Emitter, Manager};

/// Case-insensitive form of a Windows path, for matching change events.
fn folded(p: &Path) -> PathBuf {
    PathBuf::from(dunce::simplified(p).to_string_lossy().to_lowercase())
}

/// Watch the provider's note and settings files. Saves can arrive in bursts, so
/// changes are coalesced into one refresh, sent only while the launcher shows.
fn watch(
    app: &AppHandle,
    epoch: u64,
    generation: u64,
    paths: &WatchPaths,
) -> Result<RecommendedWatcher> {
    let watched: Vec<_> = paths.files.iter().map(|f| folded(f)).collect();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if let Ok(e) = event {
            if !matches!(e.kind, EventKind::Access(_))
                && e.paths.iter().any(|p| {
                    let p = folded(p);
                    watched.iter().any(|f| f.starts_with(&p))
                })
            {
                let _ = tx.try_send(());
            }
        }
    })?;
    for d in &paths.dirs {
        watcher.watch(d, RecursiveMode::NonRecursive)?;
    }
    // Ends when the watcher, and with it the sender, is dropped.
    let owner = app.clone();
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            while rx
                .recv_timeout(std::time::Duration::from_millis(150))
                .is_ok()
            {}
            let scope = owner.state::<Runtime>().read(|_, _, launcher| {
                if launcher.active(epoch) {
                    launcher.task_picker.notification(generation)
                } else {
                    None
                }
            });
            if let Some(generation) = scope {
                let _ = owner.emit_to(
                    "launcher",
                    "order-tasks-changed",
                    serde_json::json!({ "epoch": epoch, "generation": generation }),
                );
            }
        }
    });
    Ok(watcher)
}
#[derive(PartialEq, Eq)]
struct WatchPaths {
    files: BTreeSet<PathBuf>,
    dirs: BTreeSet<PathBuf>,
}

struct TaskWatch<W> {
    generation: u64,
    paths: Arc<WatchPaths>,
    _watcher: W,
}

enum WatchUpdate<W> {
    Reuse,
    Replace(Option<TaskWatch<W>>),
}

/// The launcher session owns the picker so changing its epoch can retire all
/// of its rows and pending workers in the same critical section.
pub(crate) struct TaskPicker<W = RecommendedWatcher> {
    generation: u64,
    active: bool,
    selections: Option<(u64, BTreeMap<String, TaskSelection>)>,
    watch: Option<TaskWatch<W>>,
}

impl<W> Default for TaskPicker<W> {
    fn default() -> Self {
        Self {
            generation: 0,
            active: false,
            selections: None,
            watch: None,
        }
    }
}

impl<W> TaskPicker<W> {
    fn start(&mut self, generation: u64) -> Result<Option<Arc<WatchPaths>>> {
        ensure!(
            generation > self.generation,
            "Task list is no longer active"
        );
        self.generation = generation;
        self.active = true;
        Ok(self.watch.as_ref().map(|watch| watch.paths.clone()))
    }

    fn check_generation(&self, generation: u64) -> Result<()> {
        ensure!(
            self.active && self.generation == generation,
            "Task list is no longer active"
        );
        Ok(())
    }

    fn publish(
        &mut self,
        generation: u64,
        revision: u64,
        recent: &mut Result<RecentTasks>,
    ) -> Result<()> {
        self.check_generation(generation)?;
        self.selections = recent
            .as_mut()
            .ok()
            .map(|recent| (revision, std::mem::take(&mut recent.selections)));
        Ok(())
    }

    fn install(&mut self, generation: u64, watch: &mut WatchUpdate<W>) -> Result<()> {
        self.check_generation(generation)?;
        if let WatchUpdate::Replace(watch) = watch {
            // The caller drops the replaced watcher after unlocking the session.
            std::mem::swap(watch, &mut self.watch);
        }
        Ok(())
    }

    fn release(&mut self, generation: u64) -> Option<Self> {
        if generation < self.generation {
            return None;
        }
        // Keep the high-water mark even if release arrives before its list call.
        Some(std::mem::replace(
            self,
            Self {
                generation,
                ..Self::default()
            },
        ))
    }

    fn notification(&self, watcher_generation: u64) -> Option<u64> {
        self.watch
            .as_ref()
            .filter(|watch| watch.generation == watcher_generation)
            .map(|_| self.generation)
    }

    pub(crate) fn selection(&self, revision: u64, id: &str) -> Result<TaskSelection> {
        self.selections
            .as_ref()
            .filter(|(current, _)| *current == revision)
            .and_then(|(_, selections)| selections.get(id))
            .cloned()
            .context("Task changed. Select it again from the refreshed list.")
    }
}

impl WatchPaths {
    fn from_files(files: BTreeSet<PathBuf>) -> Self {
        // A new year's folder can be missing when the picker opens.
        let dirs = files
            .iter()
            .filter_map(|p| {
                p.ancestors()
                    .skip(1)
                    .find(|p| p.is_dir())
                    .map(Path::to_owned)
            })
            .collect();
        Self { files, dirs }
    }
}

/// DONE closed: stop watching the daily notes until it opens again.
#[tauri::command]
pub fn release_tasks(app: AppHandle, epoch: u64, generation: u64) {
    let retired = app.state::<Runtime>().update(|_, _, launcher| {
        if !launcher.visible() || launcher.epoch() != epoch {
            return None;
        }
        launcher.task_picker.release(generation)
    });
    drop(retired);
}

#[tauri::command]
pub async fn list_tasks(
    app: AppHandle,
    epoch: u64,
    generation: u64,
    workspace_revision: String,
) -> Result<Vec<TaskRow>, String> {
    list(&app, epoch, generation, &workspace_revision)
        .await
        .map_err(|e| format!("{e:#}"))
}

async fn list(
    app: &AppHandle,
    epoch: u64,
    generation: u64,
    workspace_revision: &str,
) -> Result<Vec<TaskRow>> {
    let (cfg, revision, paths) = app.state::<Runtime>().update(|cfg, state, launcher| {
        ensure!(
            state.workspace_revision.to_string() == workspace_revision,
            "Workspace or settings changed. Refresh the task list."
        );
        ensure!(launcher.active(epoch), "Task list is no longer active");
        Ok((
            cfg.clone(),
            state.workspace_revision,
            launcher.task_picker.start(generation)?,
        ))
    })?;
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<TaskRow>> {
        let runtime = app.state::<Runtime>();
        let check = |picker: &mut TaskPicker| picker.check_generation(generation);
        update_picker(&runtime, epoch, revision, check)?;
        let scan = app
            .state::<NoteService>()
            .task_scan(&cfg, Local::now().naive_local());
        update_picker(&runtime, epoch, revision, check)?;
        let mut watcher = WatchUpdate::Replace(None);
        let read = scan.map(|scan| {
            let current_paths = WatchPaths::from_files(scan.watch_files);
            watcher = if current_paths.files.is_empty() {
                WatchUpdate::Replace(None)
            } else if paths.as_deref() == Some(&current_paths) {
                WatchUpdate::Reuse
            } else {
                WatchUpdate::Replace(watch(&app, epoch, generation, &current_paths).ok().map(
                    |handle| TaskWatch {
                        generation,
                        paths: Arc::new(current_paths),
                        _watcher: handle,
                    },
                ))
            };
            scan.read
        });
        // Install before reading to observe concurrent saves. The session owns
        // the only watcher handle so release works even if this read blocks.
        update_picker(&runtime, epoch, revision, |picker| {
            picker.install(generation, &mut watcher)
        })?;
        drop(watcher);
        let mut recent = read.and_then(|read| read());
        update_picker(&runtime, epoch, revision, |picker| {
            picker.publish(generation, revision, &mut recent)
        })?;
        Ok(recent?.rows)
    })
    .await?
}

fn update_picker(
    runtime: &Runtime,
    epoch: u64,
    revision: u64,
    update: impl FnOnce(&mut TaskPicker) -> Result<()>,
) -> Result<()> {
    runtime.update(|_, state, launcher| {
        ensure!(launcher.active(epoch), "Task list is no longer active");
        ensure!(
            state.workspace_revision == revision,
            "Workspace or settings changed. Refresh the task list."
        );
        update(&mut launcher.task_picker)
    })
}
