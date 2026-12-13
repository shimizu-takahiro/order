//! Conversation payloads shared by the desktop host and its views.

use super::{restore::Restored, Approval, Decision, Question, Turn};
use crate::agent::Tool;
use serde::Serialize;

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct BarOpening {
    pub id: String,
    pub request: Option<String>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct ChatBarOpened {
    pub epoch: u64,
    #[serde(flatten)]
    pub opening: BarOpening,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct ChatBarChanged {
    pub epoch: u64,
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BarRequest {
    Permission(Approval),
    Form(Question),
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct BarThread {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub provider: String,
    pub model: String,
    pub turn: Option<String>,
    pub status: Option<&'static str>,
    pub savable: Option<String>,
    pub pending: Vec<BarRequest>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct ChatInputGrant {
    pub thread: String,
    pub token: String,
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatBarState {
    pub selected: Option<String>,
    pub threads: Vec<BarThread>,
    pub writer_error: Option<String>,
    pub shortcut: String,
    pub opened: Option<BarOpening>,
    pub authority: Option<ChatInputGrant>,
}

#[derive(Clone, Default, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct AnswerView {
    pub blocks: Vec<String>,
    pub tail: String,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct ViewTurn {
    #[serde(flatten)]
    turn: Turn,
    answer: AnswerView,
}

impl ViewTurn {
    pub fn new(turn: &Turn, answer: AnswerView) -> Self {
        Self {
            turn: turn.snapshot(),
            answer,
        }
    }

    pub fn empty(turn: &Turn) -> Self {
        Self::new(turn, AnswerView::default())
    }
}

/// A finished turn the popup already holds arrives as its ID only.
#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct CachedTurn {
    id: String,
    #[cfg_attr(feature = "bindings", ts(type = "true"))]
    cached: bool,
}

impl CachedTurn {
    pub fn new(id: String) -> Self {
        Self { id, cached: true }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum TurnOut {
    Full(Box<ViewTurn>),
    Cached(CachedTurn),
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct ThreadOut {
    pub id: String,
    pub workspace: String,
    pub provider: String,
    pub model: String,
    pub turns: Vec<TurnOut>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatSnapshot {
    pub visible: bool,
    pub thread: Option<ThreadOut>,
    pub writer_error: Option<String>,
    pub index: usize,
    pub count: usize,
    // The shown thread's change number. Later `thread-event`s continue from it.
    pub seq: u64,
    pub visibility: Option<String>,
}

/// One change to a thread, streamed to the popup as `thread-event`.
#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    /// A new turn, or a retry that replaces the failed one.
    Turn {
        turn: Box<ViewTurn>,
        replaces: Option<String>,
    },
    /// A committed Markdown block. Committed blocks never change.
    Block {
        turn: String,
        index: usize,
        html: String,
    },
    /// The unfinished end of the answer, replaced as it grows.
    Tail {
        turn: String,
        html: String,
    },
    Thought {
        turn: String,
        text: String,
    },
    Tool {
        turn: String,
        tool: Tool,
    },
    Approvals {
        turn: String,
        approvals: Vec<Approval>,
        decisions: Vec<Decision>,
    },
    Forms {
        turn: String,
        forms: Vec<Question>,
    },
    Status {
        turn: String,
        status: &'static str,
        error: Option<String>,
        ended: Option<u64>,
    },
    Model {
        model: String,
    },
    /// The turn went to a new agent session with the earlier turns restored.
    Restored {
        turn: String,
        restored: Restored,
    },
}

impl From<super::Change> for Change {
    fn from(change: super::Change) -> Self {
        use super::Change as Source;
        match change {
            Source::Turn { turn, replaces } => Self::Turn {
                turn: Box::new(ViewTurn::empty(&turn)),
                replaces,
            },
            Source::Thought { turn, text } => Self::Thought { turn, text },
            Source::Tool { turn, tool } => Self::Tool { turn, tool },
            Source::Approvals {
                turn,
                approvals,
                decisions,
            } => Self::Approvals {
                turn,
                approvals,
                decisions,
            },
            Source::Forms { turn, forms } => Self::Forms { turn, forms },
            Source::Status {
                turn,
                status,
                error,
                ended,
            } => Self::Status {
                turn,
                status,
                error,
                ended,
            },
            Source::Model { model } => Self::Model { model },
            Source::Restored { turn, restored } => Self::Restored { turn, restored },
        }
    }
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct ThreadEvent {
    pub thread: String,
    pub seq: u64,
    #[serde(flatten)]
    pub change: Change,
}
