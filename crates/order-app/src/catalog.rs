use crate::settings::wire::serialize_blur;
use crate::workspace::WorkspaceId;
use order_core::catalog::{Action, ActionId, Ranking};
use order_core::settings::BlurPolicy;
use serde::Serialize;

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WireCatalog {
    pub workspace: String,
    pub workspace_id: WorkspaceId,
    pub workspace_revision: String,
    pub model: Option<String>,
    pub actions: Vec<Action>,
    pub default_action: ActionId,
    pub pinned: Vec<ActionId>,
    pub ranking: Ranking,
    pub provider: String,
    pub draft_keep_seconds: u32,
    #[serde(serialize_with = "serialize_blur")]
    pub hide_on_blur: BlurPolicy,
    pub refraction: bool,
    pub tint_strength: u8,
    pub hotkey: String,
}
