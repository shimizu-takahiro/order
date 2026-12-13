use crate::{
    launch::{NativeRequest, OpenInput},
    notes::{NoteAction, NoteHandoff, NoteRequest},
};
use anyhow::{ensure, Context, Result};
use order_core::{
    catalog::{ActionId, ActionRoute, Verb},
    settings::Configuration,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Submission {
    pub submission_id: String,
    pub filter: String,
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub workspace: Option<String>,
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub workspace_revision: Option<String>,
    pub action: SubmissionAction,
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum SubmissionAction {
    Note {
        mutation: NoteMutation,
        handoff: NoteHandoff,
    },
    Ask {
        content: DraftContent,
        continue_latest: bool,
    },
    Show {},
    Code {},
    Open {
        target: OpenDraft,
        #[cfg_attr(feature = "bindings", ts(optional))]
        confirmed_target: Option<String>,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum NoteMutation {
    AddTask {
        content: DraftContent,
    },
    LogDone {
        content: DraftContent,
    },
    CompleteTask {
        task: String,
        #[cfg_attr(feature = "bindings", ts(optional))]
        comment: Option<String>,
    },
    Capture {
        content: DraftContent,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DraftContent {
    pub text: String,
    pub attachments: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum OpenDraft {
    Text { text: String },
    Attachment { attachment: String },
}

#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SubmissionOutcome {
    Completed,
    KeepEditing,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct PagePreview {
    pub source: String,
    pub text: String,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Hidden<'a> {
    pub epoch: u64,
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub submission_id: Option<&'a str>,
}

pub struct PlannedSubmission {
    pub id: String,
    pub action: ActionId,
    pub filter: String,
    pub attachments: Vec<String>,
    pub operation: Execution,
}

#[derive(Debug)]
pub enum Execution {
    Note(NoteRequest),
    Chat { text: String, follow: bool },
    Native(NativeRequest),
}

/// Match the settings and workspace snapshot before resolving a draft.
pub fn check_workspace(request: &Submission, name: &str, revision: &str) -> Result<()> {
    let native = matches!(
        request.action,
        SubmissionAction::Show {} | SubmissionAction::Code {} | SubmissionAction::Open { .. }
    );
    ensure!(
        (!native || (request.workspace.is_some() && request.workspace_revision.is_some()))
            && request
                .workspace
                .as_deref()
                .is_none_or(|expected| expected == name)
            && request
                .workspace_revision
                .as_deref()
                .is_none_or(|expected| expected == revision),
        "Workspace or settings changed. Review your draft and try again."
    );
    Ok(())
}

pub fn plan(cfg: &Configuration, request: Submission) -> Result<PlannedSubmission> {
    let (action, verb, attachments, operation) = match request.action {
        SubmissionAction::Note { mutation, handoff } => {
            let (id, verb, action, attachments) = mutation.bind()?;
            let verb = match handoff {
                NoteHandoff::Save => verb,
                NoteHandoff::SaveAndOpen => Verb::SaveAndOpen,
            };
            let note = NoteRequest {
                action,
                submission_id: request.submission_id.clone(),
                attachments: attachments.clone(),
                handoff,
            };
            (id, verb, attachments, Execution::Note(note))
        }
        SubmissionAction::Ask {
            content,
            continue_latest,
        } => {
            let (text, attachments) = content.bind()?;
            let verb = if continue_latest {
                Verb::ContinueLatest
            } else {
                Verb::Ask
            };
            (
                ActionId::Ask,
                verb,
                attachments,
                Execution::Chat {
                    text,
                    follow: continue_latest,
                },
            )
        }
        SubmissionAction::Show {} => (
            ActionId::Show,
            Verb::Show,
            Vec::new(),
            Execution::Native(NativeRequest::Show),
        ),
        SubmissionAction::Code {} => (
            ActionId::Code,
            Verb::Code,
            Vec::new(),
            Execution::Native(NativeRequest::Code),
        ),
        SubmissionAction::Open {
            target,
            confirmed_target,
        } => {
            let (input, attachments) = match target {
                OpenDraft::Text { text } => {
                    ensure!(
                        !text.trim().is_empty(),
                        "Enter a web URL or workspace file path, or attach one local document"
                    );
                    (OpenInput::Text(text), Vec::new())
                }
                OpenDraft::Attachment { attachment } => (OpenInput::Attachment, vec![attachment]),
            };
            (
                ActionId::Open,
                Verb::Open,
                attachments,
                Execution::Native(NativeRequest::Open {
                    input,
                    confirmed_target,
                }),
            )
        }
    };
    let descriptor = cfg
        .registry
        .get(&action)
        .context("Action changed or was removed. Choose the action again.")?;
    ensure!(
        descriptor.route == ActionRoute::Submit
            && (descriptor.primary.verb == verb
                || descriptor
                    .secondary
                    .as_ref()
                    .is_some_and(|operation| operation.verb == verb)),
        "This command is unavailable for the selected action"
    );
    Ok(PlannedSubmission {
        id: request.submission_id,
        action,
        filter: request.filter,
        attachments,
        operation,
    })
}

impl DraftContent {
    fn bind(self) -> Result<(String, Vec<String>)> {
        ensure!(
            !self.text.trim().is_empty() || !self.attachments.is_empty(),
            "Enter some text first"
        );
        ensure!(
            self.attachments.iter().collect::<HashSet<_>>().len() == self.attachments.len(),
            "Each attachment can only appear once in a draft"
        );
        Ok((self.text, self.attachments))
    }
}

impl NoteMutation {
    fn bind(self) -> Result<(ActionId, Verb, NoteAction, Vec<String>)> {
        Ok(match self {
            Self::AddTask { content } => {
                let (text, attachments) = content.bind()?;
                (
                    ActionId::Todo,
                    Verb::AddTask,
                    NoteAction::Todo(text),
                    attachments,
                )
            }
            Self::LogDone { content } => {
                let (text, attachments) = content.bind()?;
                (
                    ActionId::Done,
                    Verb::LogDone,
                    NoteAction::LogDone(text),
                    attachments,
                )
            }
            Self::CompleteTask { task, comment } => (
                ActionId::Done,
                Verb::LogDone,
                NoteAction::Complete {
                    id: task,
                    comment: comment.filter(|text| !text.trim().is_empty()),
                },
                Vec::new(),
            ),
            Self::Capture { content } => {
                let (text, attachments) = content.bind()?;
                (
                    ActionId::Note,
                    Verb::SaveNote,
                    NoteAction::Capture(text),
                    attachments,
                )
            }
        })
    }
}
