//! Desktop lifecycle hooks and the opt-in external renderer connection.

use crate::shell::{self, Runtime};
use anyhow::ensure;
use order_app::presenter::{
    write_character_frames, ApplicationEvent, CommandId, Outcome, PresenterStream,
};
use serde::Deserialize;
use std::{fs::File, io::Write, sync::Arc};
use tauri::{AppHandle, Manager, WebviewWindow};

pub(crate) struct Output {
    file: File,
    with_text: bool,
}

impl Output {
    pub(crate) fn from_args() -> Option<Self> {
        let mut enabled = false;
        let mut with_text = false;
        for arg in std::env::args_os().skip(1) {
            enabled |= arg == "--presenter-stdout";
            with_text |= arg == "--presenter-text";
        }
        if !enabled {
            return None;
        }
        match order_win::presenter::take_renderer_output() {
            Ok(file) => Some(Self { file, with_text }),
            Err(error) => {
                let _ = writeln!(std::io::stderr(), "Order presenter: {error}");
                None
            }
        }
    }

    pub(crate) fn start(self, source: Arc<PresenterStream>) {
        let _ = std::thread::Builder::new()
            .name("Order presenter".into())
            .spawn(move || {
                let _ = write_character_frames(&source, self.file, self.with_text);
            });
    }
}

pub(crate) fn emit(app: &AppHandle, event: ApplicationEvent) {
    if let Some(source) = app.try_state::<Arc<PresenterStream>>() {
        source.application(event);
    }
}

pub(crate) struct CommandSpan {
    source: Option<Arc<PresenterStream>>,
    id: CommandId,
    outcome: Outcome,
}

impl CommandSpan {
    pub(crate) fn complete(mut self) {
        self.outcome = Outcome::Succeeded;
    }
}

impl Drop for CommandSpan {
    fn drop(&mut self) {
        if let Some(source) = &self.source {
            source.application(ApplicationEvent::CommandFinished(self.id, self.outcome));
        }
    }
}

pub(crate) fn begin_command(app: &AppHandle) -> CommandSpan {
    let source = app
        .try_state::<Arc<PresenterStream>>()
        .map(|state| state.inner().clone());
    let id = uuid::Uuid::new_v4().into();
    if let Some(source) = &source {
        source.application(ApplicationEvent::CommandStarted(id));
    }
    CommandSpan {
        source,
        id,
        outcome: Outcome::Failed,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum DragPhase {
    Entered,
    Left,
    Dropped,
}

#[tauri::command]
pub(crate) async fn presenter_drag(
    window: WebviewWindow,
    epoch: u64,
    phase: DragPhase,
) -> Result<(), String> {
    let app = window.app_handle();
    if window.label() != "launcher" {
        return Err("Only the launcher can report incoming drags".into());
    }
    shell::on_ui(app, move |app| {
        ensure!(
            app.state::<Runtime>()
                .read(|_, _, launcher| launcher.active(epoch)),
            "The drag surface is no longer current"
        );
        emit(
            app,
            match phase {
                DragPhase::Entered => ApplicationEvent::DragEntered,
                DragPhase::Left => ApplicationEvent::DragLeft,
                DragPhase::Dropped => ApplicationEvent::Dropped,
            },
        );
        Ok(())
    })
    .await
    .and_then(|result| result)
    .map_err(|error| error.to_string())
}
