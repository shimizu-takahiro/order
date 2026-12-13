//! Renderer state derived from conversation and application activity.

use super::{Kind, Projection};
use serde::Serialize;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub const PROTOCOL_VERSION: u8 = 1;
const CUE_DURATION: Duration = Duration::from_secs(2);
const DROP_DURATION: Duration = Duration::from_millis(700);
const ANSWER_BYTES: usize = 2_048;
const PROVIDER_BYTES: usize = 96;

#[cfg(test)]
mod tests;

/// An opaque correlation key for overlapping commands inside the app.
/// It never appears on the renderer connection.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CommandId(uuid::Uuid);

impl From<uuid::Uuid> for CommandId {
    fn from(id: uuid::Uuid) -> Self {
        Self(id)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeLevel {
    Information,
    Warning,
}

/// Application publishers can send only lifecycle information here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationEvent {
    LauncherShown,
    LauncherHidden,
    DragEntered,
    DragLeft,
    Dropped,
    CaptureStarted,
    CaptureFinished(Outcome),
    CommandStarted(CommandId),
    CommandFinished(CommandId, Outcome),
    Notice(Option<NoticeLevel>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Expression {
    Neutral,
    Attentive,
    Focused,
    Waiting,
    Concerned,
    Pleased,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Attention {
    None,
    Launcher,
    DropTarget,
    Screen,
    Conversation,
    Approval,
    Question,
    Command,
    Notice,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Behavior {
    Idle,
    Listening,
    ReceivingDrop,
    SelectingArea,
    AwaitingApproval,
    AwaitingAnswer,
    Thinking,
    Responding,
    Executing,
    Completed,
    Interrupted,
    ShowingNotice,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterState {
    pub expression: Expression,
    pub attention: Attention,
    pub behavior: Behavior,
    pub launcher_visible: bool,
    pub conversation_visible: bool,
    pub active_conversations: usize,
    pub active_commands: usize,
    pub pending_approvals: usize,
    pub pending_questions: usize,
    pub notice: Option<NoticeLevel>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AnswerPreview {
    /// A complete, bounded UTF-8 prefix of the currently displayed answer.
    pub text: String,
    pub provider: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CharacterFrame {
    pub version: u8,
    pub state: CharacterState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<AnswerPreview>,
}

pub struct Observation {
    pub revision: u64,
    pub frame: CharacterFrame,
    pub valid_for: Option<Duration>,
}

#[derive(Clone, Default)]
pub(super) struct Activity {
    launcher: bool,
    drag: Drag,
    capturing: bool,
    notice: Option<NoticeLevel>,
    commands: HashSet<CommandId>,
    outcome: Option<(Attention, Outcome, Instant)>,
}

#[derive(Clone, Copy, Default)]
enum Drag {
    #[default]
    Idle,
    Hovering,
    Dropped(Instant),
}

impl Activity {
    pub(super) fn apply(&mut self, event: ApplicationEvent, now: Instant) {
        match event {
            ApplicationEvent::LauncherShown => {
                self.launcher = true;
                self.drag = Drag::Idle;
            }
            ApplicationEvent::LauncherHidden => {
                self.launcher = false;
                self.drag = Drag::Idle;
            }
            ApplicationEvent::DragEntered if self.launcher && !self.capturing => {
                self.drag = Drag::Hovering;
            }
            ApplicationEvent::DragLeft if matches!(self.drag, Drag::Hovering) => {
                self.drag = Drag::Idle;
            }
            ApplicationEvent::Dropped if self.launcher && !self.capturing => {
                self.drag = Drag::Dropped(now + DROP_DURATION);
            }
            ApplicationEvent::CaptureStarted if self.launcher && !self.capturing => {
                self.drag = Drag::Idle;
                self.capturing = true;
            }
            ApplicationEvent::CaptureFinished(outcome) if self.capturing => {
                self.capturing = false;
                self.finish(Attention::Screen, outcome, now);
            }
            ApplicationEvent::DragEntered
            | ApplicationEvent::DragLeft
            | ApplicationEvent::Dropped
            | ApplicationEvent::CaptureStarted
            | ApplicationEvent::CaptureFinished(_) => {}
            ApplicationEvent::CommandStarted(id) => {
                self.commands.insert(id);
            }
            ApplicationEvent::CommandFinished(id, outcome) => {
                if self.commands.remove(&id) {
                    self.finish(Attention::Command, outcome, now);
                }
            }
            ApplicationEvent::Notice(level) => self.notice = level,
        }
    }

    pub(super) fn turn_changed(&mut self, kind: Kind, now: Instant) {
        let outcome = match kind {
            Kind::Completed => Outcome::Succeeded,
            Kind::Failed => Outcome::Failed,
            Kind::Stopped => Outcome::Cancelled,
            _ => return,
        };
        self.finish(Attention::Conversation, outcome, now);
    }

    fn finish(&mut self, attention: Attention, outcome: Outcome, now: Instant) {
        self.outcome = Some((attention, outcome, now + CUE_DURATION));
    }

    fn valid_for(&self, now: Instant) -> Option<Duration> {
        let drop_until = match self.drag {
            Drag::Dropped(until) => Some(until),
            _ => None,
        };
        [drop_until, self.outcome.map(|(_, _, until)| until)]
            .into_iter()
            .flatten()
            .filter(|&until| until > now)
            .min()
            .map(|until| until - now)
    }
}

#[derive(Clone, Copy, Default)]
struct Conversation {
    working: bool,
    responding: bool,
    approvals: usize,
    questions: usize,
}

impl Conversation {
    fn waiting(self) -> Option<(Expression, Attention, Behavior)> {
        if self.approvals > 0 {
            Some((
                Expression::Waiting,
                Attention::Approval,
                Behavior::AwaitingApproval,
            ))
        } else if self.questions > 0 {
            Some((
                Expression::Waiting,
                Attention::Question,
                Behavior::AwaitingAnswer,
            ))
        } else {
            None
        }
    }

    fn working(self) -> Option<(Expression, Attention, Behavior)> {
        self.working.then_some(if self.responding {
            (
                Expression::Focused,
                Attention::Conversation,
                Behavior::Responding,
            )
        } else {
            (
                Expression::Focused,
                Attention::Conversation,
                Behavior::Thinking,
            )
        })
    }
}

impl Projection {
    pub(super) fn observe_character(&self, now: Instant, include_answer: bool) -> Observation {
        let mut all = Conversation::default();
        let mut displayed = Conversation::default();
        let mut active_conversations = 0;
        for (id, thread) in &self.threads {
            let state = thread
                .turns
                .last()
                .map(|presented| {
                    let turn = &presented.turn;
                    let working = matches!(
                        turn.status,
                        "starting" | "working" | "finishing" | "stopping"
                    );
                    Conversation {
                        working,
                        responding: working && !presented.answer.is_empty(),
                        approvals: if working { turn.approvals.len() } else { 0 },
                        questions: if working { turn.forms.len() } else { 0 },
                    }
                })
                .unwrap_or_default();
            active_conversations += usize::from(state.working);
            all.working |= state.working;
            all.responding |= state.responding;
            all.approvals += state.approvals;
            all.questions += state.questions;
            if Some(id) == self.display.thread.as_ref() {
                displayed = state;
            }
        }
        let (expression, attention, behavior) = self.character_pose(now, all, displayed);
        let answer = (include_answer && !self.activity.capturing)
            .then(|| {
                let thread = self.threads.get(self.display.thread.as_ref()?)?;
                let answer = &thread.turns.last()?.answer;
                if answer.is_empty() {
                    return None;
                }
                Some(AnswerPreview {
                    text: answer.prefix(ANSWER_BYTES),
                    provider: prefix(&thread.provider, PROVIDER_BYTES).to_owned(),
                    truncated: answer.len() > ANSWER_BYTES,
                })
            })
            .flatten();
        Observation {
            revision: self.revision,
            valid_for: self.activity.valid_for(now),
            frame: CharacterFrame {
                version: PROTOCOL_VERSION,
                state: CharacterState {
                    expression,
                    attention,
                    behavior,
                    launcher_visible: self.activity.launcher && !self.activity.capturing,
                    conversation_visible: self.display.thread.is_some() && !self.activity.capturing,
                    active_conversations,
                    active_commands: self.activity.commands.len(),
                    pending_approvals: all.approvals,
                    pending_questions: all.questions,
                    notice: self.activity.notice,
                },
                answer,
            },
        }
    }

    fn character_pose(
        &self,
        now: Instant,
        all: Conversation,
        displayed: Conversation,
    ) -> (Expression, Attention, Behavior) {
        let activity = &self.activity;
        if activity.capturing {
            return (
                Expression::Focused,
                Attention::Screen,
                Behavior::SelectingArea,
            );
        }
        let drop_pose = (
            Expression::Attentive,
            Attention::DropTarget,
            Behavior::ReceivingDrop,
        );
        if matches!(activity.drag, Drag::Hovering) {
            return drop_pose;
        }
        if let Some(waiting) = displayed.waiting().or_else(|| all.waiting()) {
            return waiting;
        }
        if self.writer_error.is_some() || activity.notice == Some(NoticeLevel::Warning) {
            return (Expression::Concerned, Attention::Notice, Behavior::Error);
        }
        if let Some(working) = displayed.working() {
            return working;
        }
        if !activity.commands.is_empty() {
            return (Expression::Focused, Attention::Command, Behavior::Executing);
        }
        if let Some(working) = all.working() {
            return working;
        }
        if matches!(activity.drag, Drag::Dropped(until) if until > now) {
            return drop_pose;
        }
        if let Some((attention, outcome, _)) = activity.outcome.filter(|(_, _, until)| *until > now)
        {
            return match outcome {
                Outcome::Succeeded => (Expression::Pleased, attention, Behavior::Completed),
                Outcome::Failed => (Expression::Concerned, attention, Behavior::Error),
                Outcome::Cancelled => (Expression::Neutral, attention, Behavior::Interrupted),
            };
        }
        if activity.notice == Some(NoticeLevel::Information) {
            return (
                Expression::Attentive,
                Attention::Notice,
                Behavior::ShowingNotice,
            );
        }
        if activity.launcher {
            (
                Expression::Attentive,
                Attention::Launcher,
                Behavior::Listening,
            )
        } else {
            (Expression::Neutral, Attention::None, Behavior::Idle)
        }
    }
}

pub(super) fn prefix(text: &str, max_bytes: usize) -> &str {
    let mut end = text.len().min(max_bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
