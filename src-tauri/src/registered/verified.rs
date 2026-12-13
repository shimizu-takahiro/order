//! File and runtime data binding between review and execution.
use super::{CheckedPath, CommandPlan, CommandRequest, Origin, Verified};
use crate::{intake::Attachments, DesktopNative};
use anyhow::{Context, Result};
use order_core::commands::{CommandData, CommandDataNeeds};
use std::path::{Path, PathBuf};

impl Verified {
    pub(super) fn load(
        attachments: &Attachments,
        origin: &Origin,
        request: &CommandRequest,
        data: &CommandData,
    ) -> Result<Self> {
        let invocation = origin.invocation(request)?;
        let discovered = origin
            .config
            .discovered_scripts()
            .iter()
            .find(|script| script.id == request.action.name());
        let discovered_files = discovered
            .map(crate::settings::scripts::check_source)
            .transpose()?;
        let attachments = attachments.resolve(&request.input.attachment_ids)?;
        let paths: Vec<PathBuf> = if invocation.command().is_prompt() {
            Vec::new()
        } else {
            attachments
                .command_paths()?
                .into_iter()
                .map(|path| order_app::commands::resolve(&path, false))
                .collect::<Result<_>>()?
        };
        let plan = invocation.bind(&origin.workspace.path, &paths, data)?;
        if matches!(plan, CommandPlan::App { .. }) {
            attachments.require_original_files()?;
        }
        let mut files = paths
            .iter()
            .map(|path| check_path(path, false))
            .collect::<Result<Vec<_>>>()?;
        match &plan {
            CommandPlan::App {
                executable, cwd, ..
            } => {
                files.push(check_path(executable, false)?);
                files.push(check_path(cwd, true)?);
            }
            CommandPlan::Script {
                interpreter,
                script,
                cwd,
                ..
            } => {
                files.push(check_path(interpreter, false)?);
                if let Some(discovered_files) = discovered_files {
                    anyhow::ensure!(
                        order_app::workspace::same_path(script, &discovered_files[0].0)
                            && order_app::workspace::same_path(cwd, &discovered_files[1].0),
                        "The script folder changed. Reload Settings and review it again."
                    );
                    files.extend(discovered_files);
                } else {
                    files.push(check_path(script, false)?);
                    files.push(check_path(cwd, true)?);
                }
            }
            CommandPlan::Url(_) | CommandPlan::Prompt(_) => {}
        }
        Ok(Self {
            plan,
            files,
            attachments,
        })
    }
}

fn check_path(path: &Path, directory: bool) -> Result<(PathBuf, CheckedPath)> {
    Ok((path.to_owned(), CheckedPath::open(path, directory)?))
}

pub(super) fn capture_data(
    platform: &DesktopNative,
    origin: &Origin,
    needs: CommandDataNeeds,
) -> Result<CommandData> {
    Ok(CommandData {
        clipboard: needs.clipboard.then(platform.clipboard_input).transpose()?,
        selection: needs
            .selection
            .then(|| {
                let target = origin
                    .paste_target
                    .as_ref()
                    .context("The previous text field is unavailable")?;
                (platform.selection_input)(target)
            })
            .transpose()?,
    })
}
