use super::{with_launcher, Approved, Origin};
use crate::{intake::Batch, shell, storage::Files, DesktopNative};
use anyhow::{bail, ensure, Context, Result};
use order_app::notes::{CaptureTarget, NoteService};
use order_core::commands::CommandOutput;
use order_win::{
    registered::{ScriptEnd, ScriptOutput},
    text_target::TextTarget,
};
use std::time::Instant;
use tauri::{AppHandle, Manager};

pub(super) enum Delivery {
    Clipboard,
    Paste(Option<TextTarget>),
    Prompt,
    Note(Result<CaptureTarget, String>),
}

impl Delivery {
    pub(super) fn review(
        output: CommandOutput,
        notes: &NoteService,
        origin: &Origin,
    ) -> Option<Self> {
        Some(match output {
            CommandOutput::Clipboard => Self::Clipboard,
            CommandOutput::Paste => Self::Paste(origin.paste_target.clone()),
            CommandOutput::Prompt => Self::Prompt,
            CommandOutput::Note => Self::Note(
                notes
                    .capture_target(&origin.config, chrono::Local::now().naive_local())
                    .map_err(super::message),
            ),
            CommandOutput::Notice | CommandOutput::Panel => return None,
        })
    }

    pub(super) fn label(&self, origin: &Origin) -> String {
        match self {
            Self::Clipboard => "Windows clipboard".into(),
            Self::Paste(Some(target)) => target.label().into(),
            Self::Paste(None) => "Previous text field unavailable".into(),
            Self::Prompt => format!(
                "{} · {}",
                origin.config.provider_title(&origin.workspace.agent),
                origin.workspace.path.display()
            ),
            Self::Note(Ok(target)) => target.label().to_owned(),
            Self::Note(Err(error)) => error.clone(),
        }
    }

    pub(super) fn completed(&self, result: &ScriptOutput, sink: &impl OutputSink) -> Result<()> {
        if !matches!(result.end, ScriptEnd::Exited(status) if status.success())
            || result.cleanup.is_some()
        {
            return Ok(());
        }
        ensure!(!result.truncated, "Script output was truncated");
        ensure!(
            !result.stdout.trim().is_empty(),
            "There is no standard output to deliver"
        );
        let text = &result.stdout;
        match self {
            Self::Clipboard => sink.clipboard(text),
            Self::Paste(Some(target)) => sink.paste(target, text),
            Self::Paste(None) => bail!("No previous text field was available during review"),
            Self::Prompt => sink.prompt(text),
            Self::Note(Ok(target)) => sink.note(target, text),
            Self::Note(Err(error)) => bail!("{error}"),
        }
    }
}

pub(super) trait OutputSink {
    fn clipboard(&self, text: &str) -> Result<()>;
    fn paste(&self, target: &TextTarget, text: &str) -> Result<()>;
    fn prompt(&self, text: &str) -> Result<()>;
    fn note(&self, target: &CaptureTarget, text: &str) -> Result<()>;
}

pub(super) struct ShellOutput<'a> {
    pub(super) app: &'a AppHandle,
    pub(super) approved: &'a Approved,
    pub(super) run_id: &'a str,
}

fn check_current(app: &AppHandle, approved: &Approved, output: CommandOutput) -> Result<()> {
    ensure!(
        approved.origin.disk_revision(&app.state::<Files>())? == approved.config_revision,
        "Settings changed after the command was reviewed"
    );
    check_active(app, &approved.origin, &approved.request, output)
}

fn check_active(
    app: &AppHandle,
    origin: &Origin,
    request: &super::CommandRequest,
    output: CommandOutput,
) -> Result<()> {
    with_launcher(app, request, |current, _| {
        origin.require_current(&current)?;
        if output == CommandOutput::Paste {
            ensure!(
                origin.paste_target == current.paste_target,
                "The reviewed paste target changed"
            );
        }
        Ok(())
    })
}

impl OutputSink for ShellOutput<'_> {
    fn clipboard(&self, text: &str) -> Result<()> {
        check_current(self.app, self.approved, CommandOutput::Clipboard)?;
        let launcher = shell::window(self.app, "launcher");
        (self.app.state::<DesktopNative>().clipboard_text)(launcher.hwnd()?.0 as isize, text)
    }

    fn paste(&self, target: &TextTarget, text: &str) -> Result<()> {
        check_current(self.app, self.approved, CommandOutput::Paste)?;
        let origin = self.approved.origin.clone();
        let request = self.approved.request.clone();
        let target = target.clone();
        let text = text.to_owned();
        tauri::async_runtime::block_on(shell::on_ui(self.app, move |app| {
            check_active(app, &origin, &request, CommandOutput::Paste)?;
            let launcher = shell::window(app, "launcher");
            (app.state::<DesktopNative>().paste_text)(&target, launcher.hwnd()?.0 as isize, &text)?;
            shell::dismiss(app, Some(request.epoch), false);
            Ok(())
        }))?
    }

    fn prompt(&self, text: &str) -> Result<()> {
        check_current(self.app, self.approved, CommandOutput::Prompt)?;
        let origin = self.approved.origin.clone();
        let request = self.approved.request.clone();
        let text = text.to_owned();
        tauri::async_runtime::block_on(shell::on_ui(self.app, move |app| {
            check_active(app, &origin, &request, CommandOutput::Prompt)?;
            crate::chat::submit(
                app,
                &origin.config,
                origin.workspace,
                text,
                Batch::default(),
                false,
                Instant::now(),
            )
        }))?
    }

    fn note(&self, target: &CaptureTarget, text: &str) -> Result<()> {
        check_current(self.app, self.approved, CommandOutput::Note)?;
        let written = target.write(&self.approved.origin.config, self.run_id, text)?;
        // Preserve the note writer's warnings, including template fallback.
        if written.warning {
            let app = self.app.clone();
            self.app
                .run_on_main_thread(move || shell::notice(&app, written.message, true))
                .context("Show note warning")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
