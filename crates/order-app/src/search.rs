use anyhow::{ensure, Result};
use order_core::catalog::Attachment;
pub use order_core::catalog::SearchMode;
use serde::{Deserialize, Serialize};

mod target;
mod walk;

pub use target::{ResolvedSearchTarget, SearchTarget};
pub use walk::{scan, SearchHit, SearchSummary};

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchRequest {
    pub epoch: u64,
    pub generation: u64,
    pub workspace_revision: String,
    pub mode: SearchMode,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SearchVerb {
    Open,
    Reveal,
    Code,
    Copy,
    Attach,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SearchRow {
    pub id: String,
    pub path: String,
    pub line: Option<usize>,
    pub snippet: Option<String>,
    pub verbs: Vec<SearchVerb>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SearchStatus {
    Running,
    Complete,
    Truncated,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SearchBatch {
    pub epoch: u64,
    pub generation: u64,
    pub workspace_revision: String,
    pub seq: u64,
    pub rows: Vec<SearchRow>,
    pub status: SearchStatus,
    pub skipped: usize,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchSelection {
    pub epoch: u64,
    pub generation: u64,
    pub workspace_revision: String,
    pub row_id: String,
    pub verb: SearchVerb,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SearchOutcome {
    Opened,
    Copied { location: String },
    Attached { attachment: Attachment },
    KeepEditing,
}

pub fn validate_query(text: &str) -> Result<()> {
    ensure!(!text.trim().is_empty(), "Enter some search text");
    ensure!(text.len() <= 4096, "Limit search text to 4096 bytes");
    ensure!(
        !text.contains(['\r', '\n', '\0']),
        "Enter a single line of search text"
    );
    Ok(())
}
