//! Tauri authority and lifetimes for configured commands.
use crate::{
    intake::{Attachments, Batch},
    shell::{LauncherSession, Runtime},
    storage::Files,
    workspaces, DesktopNative,
};
use anyhow::{ensure, Context, Result};
use order_app::{
    commands::{
        CommandAccepted, CommandActivity, CommandConfirmation, CommandPlan, CommandRequest,
        Invocation,
    },
    workspace::Choice,
};
use order_core::{
    catalog::ActionId,
    commands::{CommandData, CommandOutput},
    settings::Configuration,
};
use order_win::registered::{self as windows, CheckedPath, Identity, ScriptEnd, ScriptOutput};
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, WebviewWindow};

pub(crate) mod activity;
mod output;
mod verified;
pub(crate) use activity::Runs;
use output::Delivery;

const SCRIPT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(crate) struct Reviews {
    latest: Option<String>,
    review: Option<Review>,
}

impl Reviews {
    pub(crate) fn clear(&mut self) {
        self.latest = None;
        self.review = None;
    }

    fn start(&mut self, id: String) {
        self.latest = Some(id);
        self.review = None;
    }

    fn is_latest(&self, id: &str) -> bool {
        self.latest.as_deref() == Some(id)
    }

    fn require_latest(&self, id: &str) -> Result<()> {
        ensure!(
            self.is_latest(id),
            "Review the command again before running it"
        );
        Ok(())
    }
}

struct Review {
    origin: Origin,
    request: CommandRequest,
    plan: CommandPlan,
    files: Vec<(PathBuf, Identity)>,
    data: CommandData,
    delivery: Option<Delivery>,
}

#[derive(Clone)]
struct Origin {
    config: Arc<Configuration>,
    workspace: Choice,
    paste_target: Option<order_win::text_target::TextTarget>,
    settings_test: bool,
}

impl Origin {
    fn invocation<'a>(&'a self, request: &'a CommandRequest) -> Result<Invocation<'a>> {
        let ActionId::Custom(id) = &request.action else {
            anyhow::bail!("Choose an enabled configured command");
        };
        Invocation::configured(
            &self.config,
            id,
            &request.input,
            request.continue_latest.unwrap_or_default(),
        )
    }

    fn require_current(&self, other: &Self) -> Result<()> {
        ensure!(
            Arc::ptr_eq(&self.config, &other.config)
                && self.workspace == other.workspace
                && self.settings_test == other.settings_test,
            "Workspace or settings changed. Review the command again."
        );
        Ok(())
    }

    fn disk_revision(&self, files: &Files) -> Result<String> {
        let (disk, revision) = files
            .settings()
            .context("Verify config.toml before execution")?;
        ensure!(
            **disk == **self.config,
            "Settings on disk changed. Reload them and review the command again."
        );
        Ok(revision)
    }
}

struct Approved {
    origin: Origin,
    request: CommandRequest,
    config_revision: String,
}

struct Verified {
    plan: CommandPlan,
    files: Vec<(PathBuf, CheckedPath)>,
    // Drop the path guards before releasing staged files.
    attachments: Batch,
}

struct Started {
    verified: Verified,
    event: CommandActivity,
    cancelled: Arc<AtomicBool>,
    config_revision: String,
    _prompt_slot: Option<crate::commands::SubmissionSlot>,
}

fn check_window(window: &WebviewWindow) -> Result<(), String> {
    (window.label() == "launcher")
        .then_some(())
        .context("Configured commands are available in the launcher")
        .map_err(message)
}

fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

fn with_launcher<T>(
    app: &AppHandle,
    request: &CommandRequest,
    use_origin: impl FnOnce(Origin, &mut LauncherSession) -> Result<T>,
) -> Result<T> {
    let chats = app.state::<crate::chat::Chats>();
    app.state::<Runtime>().update(|config, state, launcher| {
        ensure!(
            launcher.active(request.epoch)
                && !launcher.submission_in_flight()
                && !chats.launcher_conversation_active(request.epoch),
            "The launcher command is no longer active"
        );
        ensure!(
            state.workspace_revision.to_string() == request.workspace_revision,
            "Workspace or settings changed. Review the command again."
        );
        use_origin(
            Origin {
                config: config.clone(),
                workspace: workspaces::selected(config, state),
                paste_target: launcher.paste_target.clone(),
                settings_test: launcher
                    .command_test
                    .as_ref()
                    .is_some_and(|(epoch, action)| {
                        *epoch == request.epoch && action == &request.action
                    }),
            },
            launcher,
        )
    })
}

#[tauri::command]
pub(crate) async fn preview_command(
    app: AppHandle,
    window: WebviewWindow,
    request: CommandRequest,
) -> Result<CommandConfirmation, String> {
    check_window(&window)?;
    let confirmation_id = uuid::Uuid::new_v4().to_string();
    let origin = with_launcher(&app, &request, |origin, session| {
        session.command_reviews.start(confirmation_id.clone());
        Ok(origin)
    })
    .map_err(message)?;
    tauri::async_runtime::spawn_blocking(move || {
        let invocation = origin.invocation(&request)?;
        let data = verified::capture_data(
            &app.state::<DesktopNative>(),
            &origin,
            invocation.command().data_needs(),
        )?;
        let Verified { plan, files, .. } =
            Verified::load(&app.state::<Attachments>(), &origin, &request, &data)?;
        let delivery = destination(&plan).and_then(|output| {
            Delivery::review(
                output,
                &app.state::<order_app::notes::NoteService>(),
                &origin,
            )
        });
        let preview = plan.review(
            &origin.config,
            &origin.workspace.agent,
            delivery.as_ref().map(|delivery| delivery.label(&origin)),
        )?;
        let files = files
            .into_iter()
            .map(|(path, check)| (path, check.identity))
            .collect();
        let saved_request = request.clone();
        with_launcher(&app, &request, |current, session| {
            origin.require_current(&current)?;
            ensure!(
                session.command_reviews.is_latest(&confirmation_id),
                "A newer command review replaced this one"
            );
            session.command_reviews.review = Some(Review {
                origin,
                request: saved_request,
                plan,
                files,
                data,
                delivery,
            });
            Ok(())
        })?;
        Ok(CommandConfirmation {
            confirmation_id,
            preview,
        })
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(message)
}

#[tauri::command]
pub(crate) fn discard_command_preview(
    app: AppHandle,
    window: WebviewWindow,
    epoch: u64,
    confirmation_id: String,
) -> Result<(), String> {
    check_window(&window)?;
    app.state::<Runtime>().update(|_, _, launcher| {
        if launcher.epoch() == epoch && launcher.command_reviews.is_latest(&confirmation_id) {
            launcher.command_reviews.clear();
        }
    });
    Ok(())
}

#[tauri::command]
pub(crate) async fn run_command(
    app: AppHandle,
    window: WebviewWindow,
    request: CommandRequest,
) -> Result<CommandAccepted, String> {
    check_window(&window)?;
    let activation = uuid::Uuid::new_v4().to_string();
    let origin = with_launcher(&app, &request, |origin, session| {
        ensure!(
            !origin.settings_test && !origin.invocation(&request)?.requires_review(),
            "Review the command before running it"
        );
        session.command_reviews.start(activation.clone());
        Ok(origin)
    })
    .map_err(message)?;
    run(app, origin, request, activation, None).await
}

#[tauri::command]
pub(crate) async fn confirm_command(
    app: AppHandle,
    window: WebviewWindow,
    request: CommandRequest,
    confirmation_id: String,
) -> Result<CommandAccepted, String> {
    check_window(&window)?;
    let review = with_launcher(&app, &request, |current, session| {
        let reviews = &mut session.command_reviews;
        reviews.require_latest(&confirmation_id)?;
        // A mismatch consumes the review too.
        let review = reviews
            .review
            .take()
            .context("This command review was already used")?;
        review.origin.require_current(&current)?;
        ensure!(
            request == review.request,
            "Command inputs changed. Review them again."
        );
        Ok(review)
    })
    .map_err(message)?;
    run(
        app,
        review.origin.clone(),
        request,
        confirmation_id,
        Some(review),
    )
    .await
}

async fn run(
    app: AppHandle,
    origin: Origin,
    request: CommandRequest,
    activation: String,
    review: Option<Review>,
) -> Result<CommandAccepted, String> {
    let (notify, result) = tokio::sync::oneshot::channel();
    let _worker = tauri::async_runtime::spawn_blocking(move || {
        let started = authorize(&app, &origin, &request, &activation, review.as_ref());
        let Started {
            verified,
            event,
            cancelled,
            config_revision,
            _prompt_slot,
        } = match started {
            Ok(started) => started,
            Err(error) => {
                let _ = notify.send(Err(message(error)));
                return;
            }
        };
        let run_id = event.run.run_id.clone();
        let id = request.action.rank_key().into_owned();
        let delivery = review.and_then(|review| review.delivery);
        let approved = Approved {
            origin,
            request,
            config_revision,
        };
        activity::emit(&app, event);
        let _ = notify.send(Ok(CommandAccepted {
            run_id: run_id.clone(),
        }));
        if execute(&app, approved, verified, delivery, &run_id, &cancelled) {
            crate::commands::record_usage(&app, "", &id);
        }
    });
    result.await.map_err(|error| error.to_string())?
}

fn authorize(
    app: &AppHandle,
    origin: &Origin,
    request: &CommandRequest,
    activation: &str,
    review: Option<&Review>,
) -> Result<Started> {
    let attachments = app.state::<Attachments>();
    let empty = CommandData::default();
    let data = review.map_or(&empty, |review| &review.data);
    let verified = Verified::load(&attachments, origin, request, data)?;
    if let Some(review) = review {
        ensure!(
            verified.plan == review.plan
                && verified
                    .files
                    .iter()
                    .map(|(path, check)| (path, &check.identity))
                    .eq(review.files.iter().map(|(path, identity)| (path, identity))),
            "A reviewed path or file changed. Review the command again."
        );
    }
    let config_revision = origin.disk_revision(&app.state::<Files>())?;
    // A chip removed while file verification was in flight is no longer authorized.
    let _current_attachments = attachments.resolve(&request.input.attachment_ids)?;
    let output = destination(&verified.plan);
    let prompt_slot = with_launcher(app, request, |current, session| {
        origin.require_current(&current)?;
        session.command_reviews.require_latest(activation)?;
        session.command_reviews.clear();
        if output == Some(CommandOutput::Paste) {
            ensure!(
                origin.paste_target == current.paste_target,
                "The reviewed paste target changed"
            );
        }
        Ok(matches!(verified.plan, CommandPlan::Prompt(_))
            .then(|| crate::commands::SubmissionSlot::hold(app, request.epoch, session)))
    })?;
    let action = origin
        .config
        .registry
        .get(&request.action)
        .context("Choose an enabled command")?;
    let (event, cancelled) = app
        .state::<Mutex<Runs>>()
        .lock()
        .unwrap()
        .start(action.title.clone(), output)?;
    Ok(Started {
        verified,
        event,
        cancelled,
        config_revision,
        _prompt_slot: prompt_slot,
    })
}

fn destination(plan: &CommandPlan) -> Option<CommandOutput> {
    match plan {
        CommandPlan::Script { output, .. } => Some(*output),
        _ => None,
    }
}

pub enum RegisteredOutcome {
    Launched,
    Script(ScriptOutput),
}

pub fn launch_registered(plan: &CommandPlan, cancelled: &AtomicBool) -> Result<RegisteredOutcome> {
    match plan {
        CommandPlan::App {
            executable,
            args,
            cwd,
        } => {
            windows::launch_app(executable, args, Some(cwd))?;
            Ok(RegisteredOutcome::Launched)
        }
        CommandPlan::Script {
            interpreter,
            args,
            cwd,
            ..
        } => {
            let result =
                windows::run_script(interpreter, args, Some(cwd), SCRIPT_TIMEOUT, cancelled)?;
            Ok(RegisteredOutcome::Script(result))
        }
        CommandPlan::Url(url) => {
            order_win::launch::open_web(url)?;
            Ok(RegisteredOutcome::Launched)
        }
        CommandPlan::Prompt(_) => anyhow::bail!("Prompt commands use the conversation service"),
    }
}

fn execute(
    app: &AppHandle,
    approved: Approved,
    verified: Verified,
    delivery: Option<Delivery>,
    run_id: &str,
    cancelled: &AtomicBool,
) -> bool {
    let runs = app.state::<Mutex<Runs>>();
    let mut outcome = if let CommandPlan::Prompt(prompt) = verified.plan {
        let revision = approved.request.workspace_revision.parse();
        let context = revision.map(|revision| {
            crate::commands::InvocationContext::new(
                approved.origin.config.clone(),
                approved.origin.workspace.clone(),
                revision,
            )
        });
        let result = context.map_err(anyhow::Error::from).and_then(|context| {
            tauri::async_runtime::block_on(crate::commands::send_prompt(
                app,
                context,
                approved.request.epoch,
                run_id.to_owned(),
                prompt,
                verified.attachments,
                Instant::now(),
            ))
        });
        result.map(|()| RegisteredOutcome::Launched)
    } else {
        let mut result = (app.state::<DesktopNative>().registered)(&verified.plan, cancelled);
        if let Ok(RegisteredOutcome::Script(output)) = &mut result {
            if let Some(cleanup) = output.cleanup.take() {
                let event = runs.lock().unwrap().begin_cleanup(run_id, result);
                if let Some(event) = event {
                    activity::emit(app, event);
                }
                cleanup.reap();
                drop(verified);
                runs.lock().unwrap().finish_cleanup();
                return false;
            }
        }
        drop(verified);
        result
    };
    let mut delivery_error = None;
    if let Ok(RegisteredOutcome::Script(result)) = &mut outcome {
        if !runs.lock().unwrap().begin_delivery(run_id)
            && matches!(result.end, ScriptEnd::Exited(_))
        {
            result.end = ScriptEnd::Cancelled;
        }
        if let Some(delivery) = delivery {
            delivery_error = delivery
                .completed(
                    result,
                    &output::ShellOutput {
                        app,
                        approved: &approved,
                        run_id,
                    },
                )
                .err();
        }
    }
    let succeeded = match &outcome {
        Ok(RegisteredOutcome::Launched) => true,
        Ok(RegisteredOutcome::Script(result)) => {
            matches!(result.end, ScriptEnd::Exited(status) if status.success())
        }
        Err(_) => false,
    };
    let event = runs.lock().unwrap().finish(run_id, outcome, delivery_error);
    if let Some(event) = event {
        activity::emit(app, event);
    }
    succeeded
}
