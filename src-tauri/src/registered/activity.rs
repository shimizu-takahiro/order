//! Bounded launcher activity. A run keeps its slot through process cleanup and delivery.
use super::{check_window, message, RegisteredOutcome};
use crate::DesktopNative;
use anyhow::{ensure, Context, Result};
use order_app::commands::{CommandActivity, CommandActivitySnapshot, CommandRun, CommandRunState};
use order_app::presenter::{ApplicationEvent, Outcome};
use order_core::commands::CommandOutput;
use order_win::registered::ScriptEnd;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

const MAX_SCRIPTS: usize = 3;
const MAX_ACTIVE: usize = 8;
const MAX_FINISHED: usize = 8;

struct Active {
    run: CommandRun,
    started: u64,
    cancelled: Arc<AtomicBool>,
    delivering: bool,
}

#[derive(Default)]
pub(crate) struct Runs {
    active: BTreeMap<String, Active>,
    finished: VecDeque<CommandRun>,
    revision: u64,
    cleaning_scripts: usize,
}

impl Runs {
    pub(super) fn start(
        &mut self,
        title: String,
        destination: Option<CommandOutput>,
    ) -> Result<(CommandActivity, Arc<AtomicBool>)> {
        ensure!(
            self.active.len() < MAX_ACTIVE,
            "Too many commands are running"
        );
        if destination.is_some() {
            ensure!(
                self.cleaning_scripts
                    + self
                        .active
                        .values()
                        .filter(|active| active.run.destination.is_some())
                        .count()
                    < MAX_SCRIPTS,
                "Three scripts are already running"
            );
        }
        let run_id = uuid::Uuid::new_v4().to_string();
        let run = CommandRun {
            run_id: run_id.clone(),
            title,
            state: CommandRunState::Running,
            output: String::new(),
            stderr: String::new(),
            truncated: false,
            exit_code: None,
            error: None,
            destination,
        };
        self.revision += 1;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.active.insert(
            run_id,
            Active {
                run: run.clone(),
                started: self.revision,
                cancelled: cancelled.clone(),
                delivering: false,
            },
        );
        Ok((
            CommandActivity {
                revision: self.revision,
                run,
            },
            cancelled,
        ))
    }

    pub(super) fn begin_delivery(&mut self, id: &str) -> bool {
        let Some(active) = self.active.get_mut(id) else {
            return false;
        };
        active.delivering = true;
        !active.cancelled.load(Ordering::Acquire)
    }

    pub(super) fn finish(
        &mut self,
        id: &str,
        outcome: Result<RegisteredOutcome>,
        delivery_error: Option<anyhow::Error>,
    ) -> Option<CommandActivity> {
        let mut run = self.active.remove(id)?.run;
        match outcome {
            Ok(RegisteredOutcome::Launched) => run.state = CommandRunState::Launched,
            Ok(RegisteredOutcome::Script(result)) => {
                run.state = match result.end {
                    ScriptEnd::Exited(status) => {
                        run.exit_code = status.code();
                        CommandRunState::Exited
                    }
                    ScriptEnd::TimedOut => CommandRunState::TimedOut,
                    ScriptEnd::Cancelled => CommandRunState::Cancelled,
                    ScriptEnd::Failed(error) => {
                        run.error = Some(error);
                        CommandRunState::Failed
                    }
                };
                run.output = result.stdout;
                run.stderr = result.stderr;
                run.truncated = result.truncated;
                if let Some(error) = delivery_error {
                    run.error = Some(format!("Could not deliver output. {error:#}"));
                }
            }
            Err(error) => {
                run.state = CommandRunState::Failed;
                run.error = Some(message(error));
            }
        };
        self.finished.push_front(run.clone());
        self.finished.truncate(MAX_FINISHED);
        self.revision += 1;
        Some(CommandActivity {
            revision: self.revision,
            run,
        })
    }

    pub(super) fn begin_cleanup(
        &mut self,
        id: &str,
        outcome: Result<RegisteredOutcome>,
    ) -> Option<CommandActivity> {
        let event = self.finish(id, outcome, None)?;
        self.cleaning_scripts += 1;
        Some(event)
    }

    pub(super) fn finish_cleanup(&mut self) {
        self.cleaning_scripts -= 1;
    }

    fn snapshot(&self) -> CommandActivitySnapshot {
        let mut active: Vec<_> = self.active.values().collect();
        active.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.started));
        let runs = active
            .into_iter()
            .map(|entry| &entry.run)
            .chain(&self.finished)
            .cloned()
            .collect();
        CommandActivitySnapshot {
            revision: self.revision,
            runs,
        }
    }

    fn get(&self, id: &str) -> Option<&CommandRun> {
        self.active
            .get(id)
            .map(|active| &active.run)
            .or_else(|| self.finished.iter().find(|run| run.run_id == id))
    }

    fn cancel(&self, id: &str) {
        if let Some(active) = self.active.get(id) {
            if active.run.destination.is_some() && !active.delivering {
                active.cancelled.store(true, Ordering::Release);
            }
        }
    }
}

pub(super) fn emit(app: &AppHandle, activity: CommandActivity) {
    if let Ok(id) = uuid::Uuid::parse_str(&activity.run.run_id) {
        let id = id.into();
        let outcome = match activity.run.state {
            CommandRunState::Running => None,
            CommandRunState::Launched => Some(Outcome::Succeeded),
            CommandRunState::Exited
                if activity.run.exit_code == Some(0) && activity.run.error.is_none() =>
            {
                Some(Outcome::Succeeded)
            }
            CommandRunState::Cancelled => Some(Outcome::Cancelled),
            _ => Some(Outcome::Failed),
        };
        crate::presenter::emit(
            app,
            match outcome {
                None => ApplicationEvent::CommandStarted(id),
                Some(outcome) => ApplicationEvent::CommandFinished(id, outcome),
            },
        );
    }
    let _ = app.emit_to("launcher", "order-command-activity", activity);
}

#[tauri::command]
pub(crate) fn command_activity_snapshot(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<CommandActivitySnapshot, String> {
    check_window(&window)?;
    let snapshot = app.state::<Mutex<Runs>>().lock().unwrap().snapshot();
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn command_run_status(
    app: AppHandle,
    window: WebviewWindow,
    run_id: String,
) -> Result<CommandRun, String> {
    check_window(&window)?;
    let state = app.state::<Mutex<Runs>>();
    let runs = state.lock().unwrap();
    runs.get(&run_id)
        .cloned()
        .context("Command result expired")
        .map_err(message)
}

#[tauri::command]
pub(crate) async fn copy_command_output(
    app: AppHandle,
    window: WebviewWindow,
    run_id: String,
) -> Result<(), String> {
    let run = command_run_status(app.clone(), window.clone(), run_id)?;
    let text = match (run.output.is_empty(), run.stderr.is_empty()) {
        (false, false) => format!("Output\n{}\n\nStandard error\n{}", run.output, run.stderr),
        (false, true) => run.output,
        (true, false) => run.stderr,
        (true, true) => return Err("There is no command output to copy".into()),
    };
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    let write = app.state::<DesktopNative>().clipboard_text;
    tauri::async_runtime::spawn_blocking(move || write(owner, &text))
        .await
        .map_err(|error| error.to_string())?
        .map_err(message)
}

#[tauri::command]
pub(crate) fn cancel_command(
    app: AppHandle,
    window: WebviewWindow,
    run_id: String,
) -> Result<(), String> {
    check_window(&window)?;
    app.state::<Mutex<Runs>>().lock().unwrap().cancel(&run_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_and_delivery_use_independent_run_slots() {
        let mut runs = Runs::default();
        let (a, stop_a) = runs.start("A".into(), Some(CommandOutput::Panel)).unwrap();
        let (b, stop_b) = runs
            .start("B".into(), Some(CommandOutput::Clipboard))
            .unwrap();
        let (c, _) = runs.start("C".into(), Some(CommandOutput::Notice)).unwrap();
        assert!(runs.start("D".into(), Some(CommandOutput::Panel)).is_err());
        assert!(runs.begin_delivery(&b.run.run_id));
        runs.cancel(&a.run.run_id);
        runs.cancel(&b.run.run_id);
        assert!(stop_a.load(Ordering::Acquire));
        assert!(!stop_b.load(Ordering::Acquire));
        assert!(!runs.begin_delivery(&a.run.run_id));
        let change = runs
            .finish(&a.run.run_id, Err(anyhow::anyhow!("A failed")), None)
            .unwrap();
        assert!(change.revision > c.revision);
        let snapshot = runs.snapshot();
        assert_eq!(snapshot.revision, change.revision);
        assert_eq!(snapshot.runs.len(), 3);
        assert_eq!(
            runs.get(&b.run.run_id).unwrap().state,
            CommandRunState::Running
        );
        assert_eq!(
            runs.get(&a.run.run_id).unwrap().state,
            CommandRunState::Failed
        );
        assert!(runs.start("D".into(), Some(CommandOutput::Panel)).is_ok());
    }
}
