//! Provider-neutral conversation boundary. Only the adapter knows its wire protocol.
mod elicitation;
use anyhow::Result;
use async_trait::async_trait;
pub use elicitation::{
    ElicitationAnswer, ElicitationChoice, ElicitationField, ElicitationFieldKind, ElicitationForm,
    ElicitationStringRules,
};
pub use order_core::providers::ProviderProfile;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::oneshot;
pub use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Serialize)]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
}
pub enum Part {
    Text(String),
    Image {
        mime: String,
        bytes: Vec<u8>,
    },
    File {
        name: String,
        path: PathBuf,
        mime: String,
    },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Tool {
    pub kind: Option<String>,
    pub paths: Vec<String>,
    pub id: String,
    pub title: Option<String>,
    pub status: Option<String>,
    pub detail: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct OptionChoice {
    pub id: String,
    pub name: String,
    pub kind: String,
}
pub enum Event {
    Text(String),
    Thought(String),
    Tool(Tool),
    Idle,
    Permission {
        tool: Tool,
        options: Vec<OptionChoice>,
        answer: oneshot::Sender<Option<String>>,
        /// The decision is no longer live after this token is cancelled.
        closed: CancellationToken,
    },
    Elicitation {
        form: ElicitationForm,
        answer: oneshot::Sender<ElicitationAnswer>,
        /// The decision is no longer live after this token is cancelled.
        closed: CancellationToken,
    },
}
pub type Listener = Arc<dyn Fn(Event) + Send + Sync>;
/// The agent is running but cannot reopen a saved session: it does not offer
/// `session/load` or `session/resume`, or it refused the session. A new
/// session still works. Sign-in, launch, crash and timeout failures are other
/// errors, because the saved session may still open once they are fixed.
#[derive(Debug)]
pub struct ResumeUnavailable(pub String);
impl std::fmt::Display for ResumeUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ResumeUnavailable {}
#[async_trait]
pub trait AgentAdapter: Send + Sync {
    fn name(&self) -> &str;
    async fn warm_up(&self) -> Result<()>;
    async fn models(&self, cwd: &Path) -> Result<Vec<ModelChoice>>;
    async fn open(
        &self,
        cwd: &Path,
        resume: Option<&str>,
        model: Option<&str>,
        allow_all: bool,
    ) -> Result<Arc<dyn AgentSession>>;
}
#[async_trait]
pub trait AgentSession: Send + Sync {
    fn id(&self) -> &str;
    fn model(&self) -> &str;
    fn connected(&self) -> bool;
    /// Runs one turn and returns the agent's ACP `stopReason`
    /// (`end_turn`, `cancelled`, `refusal`, `max_tokens` or `max_turn_requests`).
    async fn prompt(
        &self,
        parts: Vec<Part>,
        listener: Listener,
        cancel: CancellationToken,
    ) -> Result<String>;
}
