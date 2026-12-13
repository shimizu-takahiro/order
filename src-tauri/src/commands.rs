use crate::{
    intake::{Attachments, Batch},
    shell::{self, on_ui, LauncherSession, Runtime},
    storage::{Files, Persisted},
    workspaces, DesktopNative,
};
use anyhow::{ensure, Context, Result};
use order_app::{
    commands::PromptPlan,
    launch::{NativeCommand, NativeLauncher, NativeRequest, OpenInput, OpenTarget, PreviewKey},
    notes::NoteService,
    submission::{self, Execution, Submission, SubmissionOutcome},
    workspace::Choice,
    NativeOperation,
};
use order_core::settings::Configuration;
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

#[derive(Clone)]
pub(crate) struct InvocationContext {
    settings: Arc<Configuration>,
    workspace: Choice,
    revision: u64,
}

impl InvocationContext {
    pub(crate) fn new(settings: Arc<Configuration>, workspace: Choice, revision: u64) -> Self {
        Self {
            settings,
            workspace,
            revision,
        }
    }

    fn capture(app: &AppHandle, epoch: u64, request: &Submission) -> Result<Self> {
        app.state::<Runtime>().read(|settings, state, launcher| {
            check_epoch(launcher, epoch)?;
            let workspace = workspaces::selected(settings, state);
            let revision = state.workspace_revision;
            submission::check_workspace(request, &workspace.name, &revision.to_string())?;
            Ok(Self::new(settings.clone(), workspace, revision))
        })
    }

    fn is_current(&self, app: &AppHandle) -> bool {
        app.state::<Runtime>()
            .read(|settings, state, _| self.matches(settings, state))
    }

    fn matches(&self, settings: &Arc<Configuration>, state: &Persisted) -> bool {
        Arc::ptr_eq(settings, &self.settings) && state.workspace_revision == self.revision
    }

    fn accept(&self, app: &AppHandle, epoch: u64, id: &str) -> Result<()> {
        ensure!(
            self.is_current(app),
            "Workspace or settings changed. Review your draft and try again."
        );
        ensure!(
            shell::dismiss_submission(app, epoch, id, self.revision),
            "This draft is no longer active"
        );
        Ok(())
    }
}

/// Prevent repeated submit calls from each opening an executable picker
/// while allowing a later summon to take its own submission slot.
pub(crate) struct SubmissionSlot(AppHandle, u64);
impl SubmissionSlot {
    fn reserve(app: &AppHandle, epoch: u64) -> Result<Self> {
        app.state::<Runtime>().update(|_, _, launcher| {
            ensure!(
                launcher.refocusable(epoch),
                "This draft is no longer active"
            );
            Ok(Self::hold(app, epoch, launcher))
        })
    }

    pub(crate) fn hold(app: &AppHandle, epoch: u64, launcher: &mut LauncherSession) -> Self {
        launcher.reserve_submission(epoch);
        Self(app.clone(), epoch)
    }
}
impl Drop for SubmissionSlot {
    fn drop(&mut self) {
        self.0
            .state::<Runtime>()
            .update(|_, _, launcher| launcher.release_submission(self.1));
    }
}

pub async fn preview_open(app: AppHandle, epoch: u64, request: Submission) -> Result<String> {
    let context = InvocationContext::capture(&app, epoch, &request)?;
    let plan = submission::plan(&context.settings, request)?;
    let Execution::Native(NativeRequest::Open {
        input,
        confirmed_target: None,
    }) = plan.operation
    else {
        anyhow::bail!("Only OPEN can request a target preview");
    };
    let batch = app.state::<Attachments>().resolve(&plan.attachments)?;
    let runtime = app.state::<Runtime>();
    let generation = runtime.update(|_, _, launcher| {
        check_epoch(launcher, epoch)?;
        Ok::<_, anyhow::Error>(launcher.open_previews.start())
    })?;
    let key = PreviewKey {
        epoch,
        revision: context.revision,
        input: input.clone(),
        attachments: plan.attachments,
    };
    let workspace = context.workspace.path.clone();
    let target = resolve_open(input, workspace, batch).await?.display()?;
    runtime.update(|settings, state, launcher| {
        ensure!(
            context.matches(settings, state),
            "Workspace or settings changed. Preview the target again."
        );
        check_epoch(launcher, epoch)?;
        ensure!(
            launcher
                .open_previews
                .publish(generation, key, target.clone()),
            "A newer OPEN preview replaced this target"
        );
        Ok(())
    })?;
    Ok(target)
}

fn check_epoch(launcher: &LauncherSession, epoch: u64) -> Result<()> {
    ensure!(launcher.active(epoch), "This draft is no longer active");
    Ok(())
}

enum AcceptedOperation {
    Note(order_app::notes::NoteSubmission),
    Chat(PromptPlan),
    Native(NativeCommand),
}

pub async fn submit(app: AppHandle, epoch: u64, request: Submission) -> Result<SubmissionOutcome> {
    let start = Instant::now();
    let submitted_at = chrono::Local::now().naive_local();
    let _slot = SubmissionSlot::reserve(&app, epoch)?;
    let context = InvocationContext::capture(&app, epoch, &request)?;
    let plan = submission::plan(&context.settings, request)?;
    let runtime = app.state::<Runtime>();
    // Acquire leases before dismissing the draft. Clearing a chip after the
    // next summon cannot invalidate a submission that already owns a lease.
    let batch = app.state::<Attachments>().resolve(&plan.attachments)?;
    let platform = *app.state::<DesktopNative>();
    let operation = match plan.operation {
        Execution::Note(request) => AcceptedOperation::Note(app.state::<NoteService>().bind(
            request,
            submitted_at,
            |id| {
                runtime.read(|_, _, launcher| {
                    check_epoch(launcher, epoch)?;
                    launcher.task_picker.selection(context.revision, id)
                })
            },
        )?),
        Execution::Chat { text, follow } => {
            AcceptedOperation::Chat(PromptPlan::new(text, None, follow))
        }

        Execution::Native(NativeRequest::Show) => AcceptedOperation::Native(NativeCommand::Show),
        Execution::Native(NativeRequest::Code) => {
            let configured = context.settings.editor.code.clone();
            let Some(executable) =
                code_executable(&app, epoch, &context, platform, configured).await?
            else {
                return Ok(SubmissionOutcome::KeepEditing);
            };
            AcceptedOperation::Native(NativeCommand::Code(executable))
        }
        Execution::Native(NativeRequest::Open {
            input,
            confirmed_target,
        }) => {
            let expected = confirmed_target.context("Preview the OPEN target before confirming")?;
            runtime.update(|_, _, launcher| {
                check_epoch(launcher, epoch)?;
                launcher.open_previews.consume(
                    &PreviewKey {
                        epoch,
                        revision: context.revision,
                        input: input.clone(),
                        attachments: plan.attachments,
                    },
                    &expected,
                )
            })?;
            let target = resolve_open(input, context.workspace.path.clone(), batch.clone()).await?;
            target.confirm(&expected)?;
            AcceptedOperation::Native(NativeCommand::Open(target))
        }
    };
    let submission_id = plan.id;
    if !matches!(operation, AcceptedOperation::Chat(_)) {
        let context = context.clone();
        let id = submission_id.clone();
        on_ui(&app, move |app| context.accept(app, epoch, &id)).await??;
    }

    let activity = crate::presenter::begin_command(&app);
    let id = plan.action.name();
    match operation {
        AcceptedOperation::Note(note) => {
            let settings = context.settings;
            let name = id.to_owned();
            let owner = app.clone();
            let (message, warning) = tauri::async_runtime::spawn_blocking(move || {
                let write_start = Instant::now();
                let written = note.write(&settings, &batch.sources())?;
                if written.wrote {
                    let _ = owner.state::<Files>().log.send(json!({
                        "event": "note-written", "action": name,
                        "ms": start.elapsed().as_secs_f64() * 1000.,
                        "vault_ms": write_start.elapsed().as_secs_f64() * 1000.
                    }));
                }
                written.finish(|target| match target {
                    order_app::notes::NoteOpenTarget::Uri(uri) => {
                        platform.launch(NativeOperation::OpenNote(&uri))
                    }
                    order_app::notes::NoteOpenTarget::Document(path) => {
                        platform.launch(NativeOperation::OpenDocument(&path))
                    }
                    order_app::notes::NoteOpenTarget::Code(path) => {
                        let configured = (settings.editor.code != Path::new("auto"))
                            .then_some(settings.editor.code.as_path());
                        match (platform.code_executable)(configured) {
                            Ok(executable) => platform.launch(NativeOperation::CodeFile {
                                executable: &executable,
                                path: &path,
                                line: None,
                            }),
                            Err(_) => platform.launch(NativeOperation::OpenDocument(&path)),
                        }
                    }
                    order_app::notes::NoteOpenTarget::Reveal(path) => {
                        platform.launch(NativeOperation::RevealFile(&path))
                    }
                })
            })
            .await??;
            on_ui(&app, move |app| shell::notice(app, message, warning)).await?;
        }
        AcceptedOperation::Chat(prompt) => {
            send_prompt(&app, context, epoch, submission_id, prompt, batch, start).await?;
        }
        AcceptedOperation::Native(operation) => {
            let workspace = context.workspace;
            let result = tauri::async_runtime::spawn_blocking(move || {
                operation.execute(&platform, &workspace.path)
            })
            .await?;
            if let Err(error) = result {
                let message = format!("{error:#}");
                let _ = on_ui(&app, move |app| shell::notice(app, message, true)).await;
                return Err(error);
            }
        }
    }
    activity.complete();
    record_usage(&app, &plan.filter, &plan.action.rank_key());
    let _ = app
        .state::<Files>()
        .log
        .send(json!({"event":"action","action":id,"ms":start.elapsed().as_secs_f64()*1000.}));
    Ok(SubmissionOutcome::Completed)
}

pub(crate) async fn send_prompt(
    app: &AppHandle,
    mut context: InvocationContext,
    epoch: u64,
    submission_id: String,
    prompt: PromptPlan,
    batch: Batch,
    started: Instant,
) -> Result<()> {
    if let Some(agent) = prompt.agent {
        context.workspace = app.state::<Runtime>().read(|_, state, _| {
            workspaces::for_agent(&context.settings, state, &context.workspace, &agent)
        })?;
    }
    if prompt.follow {
        let owner = app.clone();
        let workspace = context.workspace.clone();
        tauri::async_runtime::spawn_blocking(move || {
            crate::chat::restore_recent(&owner, &workspace)
        })
        .await??;
    }
    on_ui(app, move |app| {
        context.accept(app, epoch, &submission_id)?;
        crate::chat::submit(
            app,
            &context.settings,
            context.workspace,
            prompt.text,
            batch,
            prompt.follow,
            started,
        )
    })
    .await?
}

pub(crate) fn record_usage(app: &AppHandle, filter: &str, id: &str) {
    let files = app.state::<Files>();
    let result = app.state::<Runtime>().persist(&files, |_, prefs, _| {
        prefs.record(filter, id);
        Ok(())
    });
    if let Err(error) = result {
        let _ = files
            .log
            .send(json!({"event":"state-error","message":error.to_string()}));
    }
    let _ = app.emit_to("launcher", "order-catalog", shell::catalog(app));
}

async fn resolve_open(input: OpenInput, workspace: PathBuf, batch: Batch) -> Result<OpenTarget> {
    tauri::async_runtime::spawn_blocking(move || {
        OpenTarget::resolve(&input, &workspace, batch.local_document())
    })
    .await?
}

pub(crate) fn code_picker(app: &AppHandle) -> FileDialogBuilder<tauri::Wry> {
    app.dialog()
        .file()
        .set_parent(&shell::window(app, "launcher"))
        .set_title("Choose Code.exe for this launch")
        .add_filter("Visual Studio Code", &["exe"])
}

async fn code_executable(
    app: &AppHandle,
    epoch: u64,
    context: &InvocationContext,
    platform: DesktopNative,
    configured: PathBuf,
) -> Result<Option<PathBuf>> {
    let discovered = tauri::async_runtime::spawn_blocking(move || {
        let configured = (configured != Path::new("auto")).then_some(configured);
        (platform.code_executable)(configured.as_deref())
    })
    .await?;
    if let Ok(executable) = discovered {
        return Ok(Some(executable));
    }
    ensure!(
        context.is_current(app),
        "Workspace or settings changed. Review your draft and try again."
    );
    ensure!(
        app.state::<Runtime>()
            .read(|_, _, launcher| launcher.visible() && launcher.epoch() == epoch),
        "This draft is no longer active"
    );
    let owner = app.clone();
    let selected =
        tauri::async_runtime::spawn_blocking(move || code_picker(&owner).blocking_pick_file())
            .await?;
    let Some(path) = selected else {
        return Ok(None);
    };
    let path = path.into_path()?;
    let executable =
        tauri::async_runtime::spawn_blocking(move || (platform.code_executable)(Some(&path)))
            .await??;
    Ok(Some(executable))
}
