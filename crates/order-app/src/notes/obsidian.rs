use super::{
    CaptureTarget, NoteAction, NoteHandoff, NoteOpenTarget, NoteProvider, NoteRequest,
    NoteSubmission, RecentTasks, TaskScan, TaskSelection, Written,
};
use anyhow::{ensure, Context, Result};
use chrono::NaiveDateTime;
use order_core::{
    apply_with_publisher,
    assets::{receipt_path, AssetInput, AssetOptions},
    obsidian::{locate, ListedTask, RecentTasks as ObsidianTasks},
    settings::{NoteOpenWith, Settings},
    DailyNote, DailyNotes, Edit, ResolvedTaskStyle, ResolvedVaultKind,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

const RETAINED_ATTEMPTS: usize = 256;

fn fingerprint(request: &NoteRequest) -> [u8; 32] {
    let (kind, content, comment) = match &request.action {
        NoteAction::Todo(text) => ("todo", text, ""),
        NoteAction::LogDone(text) => ("log-done", text, ""),
        NoteAction::Complete { id, comment } => ("complete", id, comment.as_deref().unwrap_or("")),
        NoteAction::Capture(text) => ("capture", text, ""),
    };
    let mut hash = Sha256::new();
    for part in [kind, content, comment]
        .into_iter()
        .chain(request.attachments.iter().map(String::as_str))
    {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    hash.finalize().into()
}

struct BoundSubmission {
    request: NoteRequest,
    attempt: Arc<Attempt>,
}

#[derive(Clone)]
struct DailyTarget {
    vault: PathBuf,
    relative: PathBuf,
    heading: String,
    submitted_at: NaiveDateTime,
}

impl DailyTarget {
    fn label(&self) -> String {
        let path = self.vault.join(&self.relative);
        let display = path.to_string_lossy();
        let display = if let Some(unc) = display.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else {
            display.strip_prefix(r"\\?\").unwrap_or(&display).to_owned()
        };
        format!("{display} · {}", self.heading)
    }
}

struct Attempt {
    fingerprint: [u8; 32],
    submitted_at: NaiveDateTime,
    selected: Option<ListedTask>,
    prepared: Mutex<Option<Prepared>>,
    finished: AtomicBool,
}

impl Attempt {
    fn check(&self, fingerprint: [u8; 32]) -> Result<()> {
        ensure!(
            self.fingerprint == fingerprint,
            "This submission ID belongs to a different draft"
        );
        Ok(())
    }
}

type FilePublisher = dyn Fn(&Path, &Path, &Path, bool) -> Result<()> + Send + Sync;

#[derive(Default)]
struct Attempts(HashMap<String, (Instant, Arc<Attempt>)>);

impl Attempts {
    fn get(&mut self, id: &str) -> Option<Arc<Attempt>> {
        let (last_used, attempt) = self.0.get_mut(id)?;
        *last_used = Instant::now();
        Some(attempt.clone())
    }

    fn insert(&mut self, id: String, attempt: Arc<Attempt>) {
        while self.0.len() >= RETAINED_ATTEMPTS {
            let oldest = self
                .0
                .iter()
                .filter(|(_, (_, attempt))| Arc::strong_count(attempt) == 1)
                .min_by_key(|(_, (last_used, attempt))| {
                    (!attempt.finished.load(Ordering::Relaxed), *last_used)
                })
                .map(|(id, _)| id.clone());
            let Some(oldest) = oldest else {
                // A concurrent accepted operation still owns each entry.
                break;
            };
            self.0.remove(&oldest);
        }
        self.0.insert(id, (Instant::now(), attempt));
    }
}

struct Obsidian {
    registry: PathBuf,
    state: PathBuf,
    publish_file: Box<FilePublisher>,
    attempts: Mutex<Attempts>,
}

impl Obsidian {
    fn capture_target(
        &self,
        settings: &Settings,
        submitted_at: NaiveDateTime,
    ) -> Result<DailyTarget> {
        let vault = locate(&settings.vault, &self.registry)?;
        let note = DailyNotes::load(&vault, &settings.vault)?.note(submitted_at)?;
        Ok(DailyTarget {
            vault: note.vault,
            relative: note.relative,
            heading: note_heading(settings, &NoteAction::Capture(String::new())).to_owned(),
            submitted_at,
        })
    }

    fn write_capture(
        &self,
        settings: &Settings,
        target: &DailyTarget,
        id: &str,
        text: &str,
    ) -> Result<Written> {
        let submission = self.bind(
            NoteRequest {
                submission_id: id.to_owned(),
                attachments: vec![],
                handoff: NoteHandoff::Save,
                action: NoteAction::Capture(text.to_owned()),
            },
            target.submitted_at,
            |_| anyhow::bail!("Expected a capture"),
        )?;
        self.write_to(settings, submission, &[], Some(target))
    }

    fn new(
        registry: PathBuf,
        state: PathBuf,
        publish_file: impl Fn(&Path, &Path, &Path, bool) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            registry,
            state,
            publish_file: Box::new(publish_file),
            attempts: Mutex::default(),
        }
    }

    /// Capture the picker identity before releasing the current launcher session.
    /// A retry can still recover a journal after publication removed its open task.
    fn bind(
        &self,
        request: NoteRequest,
        submitted_at: NaiveDateTime,
        resolve_task: impl FnOnce(&str) -> Result<ListedTask>,
    ) -> Result<BoundSubmission> {
        let fingerprint = fingerprint(&request);
        let previous = self.attempts.lock().unwrap().get(&request.submission_id);
        if let Some(attempt) = previous {
            attempt.check(fingerprint)?;
            return Ok(BoundSubmission { request, attempt });
        }
        let selected = if let NoteAction::Complete { id, .. } = &request.action {
            Some(resolve_task(id)?)
        } else {
            None
        };
        let mut attempts = self.attempts.lock().unwrap();
        let attempt = if let Some(attempt) = attempts.get(&request.submission_id) {
            attempt.check(fingerprint)?;
            attempt
        } else {
            let attempt = Arc::new(Attempt {
                fingerprint,
                submitted_at,
                selected,
                prepared: Mutex::default(),
                finished: AtomicBool::new(false),
            });
            attempts.insert(request.submission_id.clone(), attempt.clone());
            attempt
        };
        Ok(BoundSubmission { request, attempt })
    }

    fn write_to(
        &self,
        settings: &Settings,
        submission: BoundSubmission,
        assets: &[AssetInput],
        target: Option<&DailyTarget>,
    ) -> Result<Written> {
        let BoundSubmission { request, attempt } = submission;
        ensure!(
            request
                .attachments
                .iter()
                .map(String::as_str)
                .eq(assets.iter().map(|a| a.id.as_str())),
            "The note attachments no longer match the draft"
        );
        // Serialize retries of this ID while other submissions can proceed. The
        // writer holds the per-vault lock only while planning and publishing.
        let mut prepared = attempt.prepared.lock().unwrap();
        let vault = locate(&settings.vault, &self.registry)?;
        let reuse = if let Some(previous) = prepared.as_ref() {
            let record = previous
                .note
                .submission_record(&self.state, &request.submission_id)?;
            let has_receipt = record.try_exists()? || receipt_path(&record).try_exists()?;
            ensure!(
                !has_receipt || previous.note.vault == vault,
                "The vault changed since submission. Edit the draft or reselect the task to use the new vault."
            );
            has_receipt
        } else {
            false
        };
        if !reuse {
            // Before a receipt exists, settings such as a broken template can be corrected.
            let next = Prepared::new(settings, &vault, &request.action, &attempt)?;
            if prepared.as_ref().is_none_or(|p| p.note.vault != vault) {
                ensure!(
                    !next.note.submission_recorded_in_other_vault(&self.state, &request.submission_id)?,
                    "The vault changed since submission. Restore the original vault to retry this draft."
                );
            }
            *prepared = Some(next);
        }
        let plan = prepared.as_ref().unwrap();
        if let Some(target) = target {
            ensure!(
                plan.note.vault == target.vault
                    && plan.note.relative == target.relative
                    && plan.heading == target.heading,
                "The reviewed daily note destination changed"
            );
        }
        let body;
        let edit = match &request.action {
            NoteAction::Todo(text) => {
                let title = task_title(text, assets);
                body = plan.todo_line.replace("{text}", &title);
                if assets.is_empty() {
                    Edit::Todo(&body)
                } else {
                    Edit::Attached {
                        text: &body,
                        checked: false,
                        assets,
                        options: &plan.assets,
                    }
                }
            }
            NoteAction::LogDone(text) => {
                body = format!("{}{}", task_title(text, assets), plan.stamp);
                if assets.is_empty() {
                    Edit::LogDone(&body)
                } else {
                    Edit::Attached {
                        text: &body,
                        checked: true,
                        assets,
                        options: &plan.assets,
                    }
                }
            }
            NoteAction::Complete { comment, .. } => {
                let selected = attempt.selected.as_ref().context("Select the task again")?;
                if selected.recurring {
                    plan.note.validate_task(&selected.task)?;
                    let open = resolve_open_target(&plan.note, settings.vault.open_with)?;
                    attempt.finished.store(true, Ordering::Relaxed);
                    return Ok(Written {
                        message: "Opened recurring task in note app".into(),
                        warning: false,
                        open: Some(open),
                        wrote: false,
                    });
                }
                match comment.as_deref().filter(|text| !text.trim().is_empty()) {
                    Some(comment) => Edit::CompleteWithComment {
                        task: &selected.task,
                        stamp: &plan.stamp,
                        comment,
                    },
                    None if !plan.stamp.is_empty() => {
                        Edit::CompleteStamped(&selected.task, &plan.stamp)
                    }
                    None => Edit::Complete(&selected.task),
                }
            }
            NoteAction::Capture(text) => {
                body = format_capture(
                    settings.vault.note_template.as_deref(),
                    attempt.submitted_at,
                    text,
                );
                if assets.is_empty() {
                    Edit::Markdown(&body)
                } else {
                    Edit::MarkdownWithAssets {
                        text: &body,
                        assets,
                        options: &plan.assets,
                    }
                }
            }
        };
        let open = (request.handoff == NoteHandoff::SaveAndOpen)
            .then(|| resolve_open_target(&plan.note, settings.vault.open_with))
            .transpose()?;
        let warning = self.publish(&plan.note, &request.submission_id, &plan.heading, edit)?;
        attempt.finished.store(true, Ordering::Relaxed);
        let name = plan.note.relative.file_stem().unwrap().to_string_lossy();
        let message = match request.action {
            NoteAction::Todo(_) => format!("Added to {name}"),
            NoteAction::LogDone(_) => format!("Logged in {name}"),
            NoteAction::Complete { .. } => format!("Completed in {name}"),
            NoteAction::Capture(_) => saved_message(&plan.note, &plan.heading),
        };
        Ok(Written {
            warning: warning.is_some(),
            message: with_warning(message, warning),
            open,
            wrote: true,
        })
    }

    fn save_answer(
        &self,
        settings: &Settings,
        turn: &str,
        raw: &str,
        submitted_at: NaiveDateTime,
    ) -> Result<String> {
        let vault = locate(&settings.vault, &self.registry)?;
        let note = DailyNotes::load(&vault, &settings.vault)?.note(submitted_at)?;
        let heading = settings
            .actions
            .ask
            .save_heading
            .as_deref()
            .unwrap_or("Captured");
        let id = format!("chat-{}-{}", turn, submitted_at.date().format("%Y%m%d"));
        let warning = self.publish(&note, &id, heading, Edit::Markdown(raw))?;
        Ok(with_warning(saved_message(&note, heading), warning))
    }

    fn publish(
        &self,
        note: &DailyNote,
        id: &str,
        heading: &str,
        edit: Edit<'_>,
    ) -> Result<Option<String>> {
        apply_with_publisher(note, &self.state, id, heading, edit, &self.publish_file)
            .with_context(|| format!("Save {}", note.relative.display()))
    }
}

struct Prepared {
    note: DailyNote,
    heading: String,
    stamp: String,
    todo_line: String,
    assets: AssetOptions,
}

impl Prepared {
    fn new(
        settings: &Settings,
        vault: &Path,
        action: &NoteAction,
        attempt: &Attempt,
    ) -> Result<Self> {
        let when = attempt.selected.as_ref().map_or(attempt.submitted_at, |s| {
            s.day.and_time(attempt.submitted_at.time())
        });
        let mut note = DailyNotes::load(vault, &settings.vault)?.note(when)?;
        if let Some(s) = &attempt.selected {
            ensure!(
                s.vault == note.vault
                    && s.task.note == note.relative
                    && s.recurring == note.recurring(&s.task),
                "The selected note or its task settings changed. Select the task again."
            );
        }
        let options = note_options(settings, action);
        let heading = note_heading(settings, action).into();
        let stamp = options
            .stamp
            .as_deref()
            .unwrap_or("")
            .replace("{time}", &attempt.submitted_at.format("%H:%M").to_string())
            .replace("{date}", &attempt.submitted_at.date().to_string());
        let todo_line = if matches!(action, NoteAction::Todo(_)) {
            if let Some(custom) = settings.actions.todo.line.as_deref() {
                if let Some(rest) = custom.strip_prefix("- TODO ") {
                    note.task_style = ResolvedTaskStyle::Logseq;
                    rest.to_owned()
                } else if let Some(rest) = custom.strip_prefix("- [ ] ") {
                    note.task_style = ResolvedTaskStyle::Checkbox;
                    rest.to_owned()
                } else {
                    anyhow::bail!("Invalid task line template");
                }
            } else {
                "{text}".to_owned()
            }
        } else {
            String::new()
        };
        Ok(Self {
            note,
            heading,
            stamp,
            todo_line,
            assets: AssetOptions {
                folder: settings.vault.attachment_folder.clone(),
                style: settings.vault.link_style,
                image_embed: settings.vault.image_embed,
            },
        })
    }
}

fn format_capture(template: Option<&str>, submitted_at: NaiveDateTime, text: &str) -> String {
    let timestamp = submitted_at.format("%Y-%m-%d %H:%M").to_string();
    let date = submitted_at.format("%Y-%m-%d").to_string();
    let time = submitted_at.format("%H:%M").to_string();
    let template = template.unwrap_or("{timestamp}\n\n{text}");
    let with_dates = template
        .replace("{timestamp}", &timestamp)
        .replace("{date}", &date)
        .replace("{time}", &time);
    if text.trim().is_empty() {
        let trimmed = with_dates.replace("{text}", "").trim().to_owned();
        if trimmed.is_empty() {
            timestamp
        } else {
            trimmed
        }
    } else {
        with_dates.replace("{text}", text)
    }
}

fn resolve_open_target(note: &DailyNote, mode: NoteOpenWith) -> Result<NoteOpenTarget> {
    match mode {
        NoteOpenWith::Auto => match note.kind {
            ResolvedVaultKind::Obsidian => Ok(NoteOpenTarget::Uri(note.uri()?.to_string())),
            ResolvedVaultKind::Foam => Ok(NoteOpenTarget::Code(note.simplified_path()?)),
            ResolvedVaultKind::Logseq
            | ResolvedVaultKind::Zettlr
            | ResolvedVaultKind::Markdown => Ok(NoteOpenTarget::Document(note.simplified_path()?)),
        },
        NoteOpenWith::Obsidian => Ok(NoteOpenTarget::Uri(note.uri()?.to_string())),
        NoteOpenWith::Logseq => Ok(NoteOpenTarget::Uri(note.logseq_uri()?.to_string())),
        NoteOpenWith::Code => Ok(NoteOpenTarget::Code(note.simplified_path()?)),
        NoteOpenWith::DefaultApp => Ok(NoteOpenTarget::Document(note.simplified_path()?)),
        NoteOpenWith::Reveal => Ok(NoteOpenTarget::Reveal(note.simplified_path()?)),
    }
}

fn note_heading<'a>(settings: &'a Settings, action: &NoteAction) -> &'a str {
    let default_heading = if matches!(action, NoteAction::Capture(_)) {
        "Captured"
    } else {
        "Tasks"
    };
    note_options(settings, action)
        .heading
        .as_deref()
        .unwrap_or(default_heading)
}

fn note_options<'a>(
    settings: &'a Settings,
    action: &NoteAction,
) -> &'a order_core::settings::NoteOverrides {
    match action {
        NoteAction::Todo(_) => &settings.actions.todo.note,
        NoteAction::Complete { .. } | NoteAction::LogDone(_) => &settings.actions.done.note,
        NoteAction::Capture(_) => &settings.actions.note,
    }
}

fn task_title(text: &str, assets: &[AssetInput]) -> String {
    match assets.first() {
        Some(asset) if text.trim().is_empty() => asset.name.replace(['\r', '\n'], " "),
        _ => text.to_owned(),
    }
}

fn saved_message(note: &DailyNote, heading: &str) -> String {
    format!("Saved to {} · {heading}", note.relative.display())
}

fn with_warning(mut message: String, warning: Option<String>) -> String {
    if let Some(warning) = warning {
        message.push_str(". ");
        message.push_str(&warning);
    }
    message
}

/// Obsidian's daily notes, settings, task identity, and durable writer.
pub struct ObsidianNotes(Arc<Obsidian>);

impl ObsidianNotes {
    pub fn new(
        registry: PathBuf,
        state: PathBuf,
        publish_file: impl Fn(&Path, &Path, &Path, bool) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Obsidian::new(registry, state, publish_file)))
    }
}

impl NoteProvider for ObsidianNotes {
    fn bind(
        &self,
        request: NoteRequest,
        submitted_at: NaiveDateTime,
        resolve_task: &mut dyn FnMut(&str) -> Result<TaskSelection>,
    ) -> Result<NoteSubmission> {
        let bound = self.0.bind(request, submitted_at, |id| {
            resolve_task(id)?
                .get::<ListedTask>()
                .cloned()
                .context("The task provider changed. Select the task again.")
        })?;
        let provider = Arc::clone(&self.0);
        Ok(NoteSubmission::new(move |settings, assets| {
            provider.write_to(settings, bound, assets, None)
        }))
    }

    fn capture_target(
        &self,
        settings: &Settings,
        submitted_at: NaiveDateTime,
    ) -> Result<CaptureTarget> {
        let target = self.0.capture_target(settings, submitted_at)?;
        let provider = Arc::clone(&self.0);
        Ok(CaptureTarget::new(
            target.label(),
            move |settings, id, text| provider.write_capture(settings, &target, id, text),
        ))
    }

    fn save_answer(
        &self,
        settings: &Settings,
        turn: &str,
        raw: &str,
        submitted_at: NaiveDateTime,
    ) -> Result<String> {
        self.0.save_answer(settings, turn, raw, submitted_at)
    }

    fn task_scan(&self, settings: &Settings, now: NaiveDateTime) -> Result<TaskScan> {
        let vault = locate(&settings.vault, &self.0.registry)?;
        let layout = DailyNotes::load(&vault, &settings.vault)?;
        let days = settings.actions.done.lookback_days.unwrap_or(7);
        let notes = layout.recent(now, days)?;
        let mut watch_files: BTreeSet<_> = notes.iter().map(|(_, note)| note.path()).collect();
        watch_files.extend(layout.watch_config_files());
        if settings.vault.path == "auto" {
            watch_files.insert(self.0.registry.clone());
        }
        let read = Box::new(move || {
            let recent = ObsidianTasks::read(notes)?;
            Ok(RecentTasks {
                rows: recent.rows,
                selections: recent
                    .selections
                    .into_iter()
                    .map(|(id, selection)| (id, TaskSelection::new(selection)))
                    .collect(),
            })
        });
        Ok(TaskScan { watch_files, read })
    }
}
