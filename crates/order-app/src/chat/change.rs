use super::{restore::Restored, Approval, Decision, Question, Turn};
use crate::agent::Tool;

/// Conversation changes shared by presenters. Answer text is streamed separately.
#[derive(Clone)]
pub enum Change {
    Turn {
        turn: Box<Turn>,
        replaces: Option<String>,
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
    Restored {
        turn: String,
        restored: Restored,
    },
}

impl Change {
    pub fn status(turn: &Turn) -> Self {
        Self::Status {
            turn: turn.id.clone(),
            status: turn.status,
            error: turn.error.clone(),
            ended: turn.ended,
        }
    }

    pub fn approvals(turn: &Turn) -> Self {
        Self::Approvals {
            turn: turn.id.clone(),
            approvals: turn.approvals.clone(),
            decisions: turn.decisions.clone(),
        }
    }

    pub fn forms(turn: &Turn) -> Self {
        Self::Forms {
            turn: turn.id.clone(),
            forms: turn.forms.clone(),
        }
    }
}
