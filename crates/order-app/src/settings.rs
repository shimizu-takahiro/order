pub(crate) mod wire;
pub use wire::WireSettings;

use order_core::{
    catalog::{Action, ActionId},
    commands::{CommandTarget, DiscoveredScript},
};
use serde::Serialize;
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshot {
    pub revision: String,
    pub writable: bool,
    #[cfg_attr(feature = "bindings", ts(as = "order_core::settings::Settings"))]
    pub settings: WireSettings,
    pub builtin_agents: BTreeMap<String, String>,
    pub actions: Vec<Action>,
    pub path: String,
    pub problem: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(
        feature = "bindings",
        ts(optional, as = "Option<Vec<DiscoveredCommand>>")
    )]
    pub discovered_commands: Vec<DiscoveredCommand>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "bindings", ts(optional, as = "Option<Vec<String>>"))]
    pub discovery_warnings: Vec<String>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredCommand {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub script: PathBuf,
    pub interpreter: PathBuf,
    pub aliases: Vec<String>,
}

impl DiscoveredCommand {
    pub fn from_script(script: &DiscoveredScript) -> Option<Self> {
        let CommandTarget::Script { interpreter, .. } = &script.command.target else {
            return None;
        };
        Some(Self {
            id: script.id.clone(),
            title: script.command.title.clone(),
            description: script.command.description.clone(),
            script: script.script.clone(),
            interpreter: interpreter.clone(),
            aliases: script.command.aliases.clone(),
        })
    }
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SettingsTestDraft {
    pub epoch: u64,
    pub action: ActionId,
    pub input: String,
    pub expanded: String,
    pub workspace_revision: String,
}
