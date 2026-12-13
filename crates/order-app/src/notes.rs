use anyhow::Result;
use chrono::NaiveDateTime;
use order_core::{assets::AssetInput, catalog::TaskRow, settings::Settings};
use serde::Deserialize;
use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};

pub mod obsidian;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum NoteHandoff {
    Save,
    SaveAndOpen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteAction {
    Todo(String),
    LogDone(String),
    Complete { id: String, comment: Option<String> },
    Capture(String),
}

#[derive(Clone, Debug)]
pub struct NoteRequest {
    pub submission_id: String,
    pub attachments: Vec<String>,
    pub handoff: NoteHandoff,
    pub action: NoteAction,
}

/// Provider-owned identity for a row. The host binds it to the current picker
/// and workspace revision before handing it back to the provider.
#[derive(Clone)]
pub struct TaskSelection(Arc<dyn Any + Send + Sync>);

impl TaskSelection {
    pub fn new<T: Any + Send + Sync>(selection: T) -> Self {
        Self(Arc::new(selection))
    }

    pub fn get<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
}

pub struct RecentTasks {
    pub rows: Vec<TaskRow>,
    pub selections: BTreeMap<String, TaskSelection>,
}

/// Prepare the watcher scope separately so the host can subscribe before
/// reading rows. Providers without local change notifications can leave it empty.
pub struct TaskScan {
    pub watch_files: BTreeSet<PathBuf>,
    pub read: Box<dyn FnOnce() -> Result<RecentTasks> + Send>,
}

type WriteNote = dyn FnOnce(&Settings, &[AssetInput]) -> Result<Written> + Send;

pub struct NoteSubmission(Box<WriteNote>);

impl NoteSubmission {
    pub fn new(
        write: impl FnOnce(&Settings, &[AssetInput]) -> Result<Written> + Send + 'static,
    ) -> Self {
        Self(Box::new(write))
    }

    pub fn write(self, settings: &Settings, assets: &[AssetInput]) -> Result<Written> {
        (self.0)(settings, assets)
    }
}

type Capture = dyn Fn(&Settings, &str, &str) -> Result<Written> + Send + Sync;

#[derive(Clone)]
pub struct CaptureTarget {
    label: String,
    write: Arc<Capture>,
}

impl CaptureTarget {
    pub fn new(
        label: String,
        write: impl Fn(&Settings, &str, &str) -> Result<Written> + Send + Sync + 'static,
    ) -> Self {
        Self {
            label,
            write: Arc::new(write),
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn write(&self, settings: &Settings, id: &str, text: &str) -> Result<Written> {
        (self.write)(settings, id, text)
    }
}

pub trait NoteProvider: Send + Sync {
    /// Bind a submission and its picker selection, if needed. File and provider
    /// IO belongs in the returned write operation.
    fn bind(
        &self,
        request: NoteRequest,
        submitted_at: NaiveDateTime,
        resolve_task: &mut dyn FnMut(&str) -> Result<TaskSelection>,
    ) -> Result<NoteSubmission>;

    /// Return a reviewed destination that revalidates itself before writing.
    fn capture_target(
        &self,
        settings: &Settings,
        submitted_at: NaiveDateTime,
    ) -> Result<CaptureTarget>;

    fn save_answer(
        &self,
        settings: &Settings,
        turn: &str,
        raw: &str,
        submitted_at: NaiveDateTime,
    ) -> Result<String>;

    fn task_scan(&self, settings: &Settings, now: NaiveDateTime) -> Result<TaskScan>;
}

pub struct NoteService(Box<dyn NoteProvider>);

impl NoteService {
    pub fn new(provider: impl NoteProvider + 'static) -> Self {
        Self(Box::new(provider))
    }

    pub fn bind(
        &self,
        request: NoteRequest,
        submitted_at: NaiveDateTime,
        mut resolve_task: impl FnMut(&str) -> Result<TaskSelection>,
    ) -> Result<NoteSubmission> {
        self.0.bind(request, submitted_at, &mut resolve_task)
    }

    pub fn capture_target(
        &self,
        settings: &Settings,
        submitted_at: NaiveDateTime,
    ) -> Result<CaptureTarget> {
        self.0.capture_target(settings, submitted_at)
    }

    pub fn save_answer(
        &self,
        settings: &Settings,
        turn: &str,
        raw: &str,
        submitted_at: NaiveDateTime,
    ) -> Result<String> {
        self.0.save_answer(settings, turn, raw, submitted_at)
    }

    pub fn task_scan(&self, settings: &Settings, now: NaiveDateTime) -> Result<TaskScan> {
        self.0.task_scan(settings, now)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteOpenTarget {
    Uri(String),
    Document(PathBuf),
    Code(PathBuf),
    Reveal(PathBuf),
}

pub struct Written {
    pub message: String,
    pub warning: bool,
    pub open: Option<NoteOpenTarget>,
    pub wrote: bool,
}

impl Written {
    pub fn finish(self, open: impl FnOnce(NoteOpenTarget) -> Result<()>) -> Result<(String, bool)> {
        if let Some(target) = self.open {
            if let Err(error) = open(target) {
                if self.wrote {
                    return Ok((format!("{}. {error}", self.message), true));
                }
                return Err(error);
            }
        }
        Ok((self.message, self.warning))
    }
}
