use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub const DEFAULT_PROVIDER: &str = "copilot";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderProfile {
    pub id: String,
    pub title: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub permission_mode_key: String,
    pub ask_modes: Vec<String>,
    pub allow_all_modes: Vec<String>,
    pub login_hint: Option<String>,
    pub discovery: Option<Discovery>,
    pub env_remove: &'static [&'static str],
    pub copilot_session_events: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub executable: &'static str,
    pub npm_package: Option<&'static str>,
    pub local_app_data_executable: Option<&'static str>,
    pub ignored_path_component: Option<&'static str>,
    pub install_hint: &'static str,
}

struct Builtin {
    id: &'static str,
    title: &'static str,
    args: &'static [&'static str],
    permission_mode_key: &'static str,
    ask_modes: &'static [&'static str],
    allow_all_modes: &'static [&'static str],
    login_hint: &'static str,
    discovery: Discovery,
    env_remove: &'static [&'static str],
    copilot_session_events: bool,
}

const BUILTINS: [Builtin; 4] = [
    Builtin {
        id: DEFAULT_PROVIDER,
        title: "Copilot",
        args: &["--acp", "--no-auto-update", "--disable-builtin-mcps"],
        permission_mode_key: "allow_all",
        ask_modes: &["off"],
        allow_all_modes: &["on"],
        login_hint: "copilot login",
        discovery: Discovery {
            executable: "copilot",
            npm_package: Some("@github/copilot"),
            local_app_data_executable: Some("Microsoft/WinGet/Links/copilot.exe"),
            ignored_path_component: Some("copilot-shim"),
            install_hint: "GitHub Copilot CLI",
        },
        env_remove: &["COPILOT_ALLOW_ALL", "COPILOT_ASSISTED_APPROVAL"],
        copilot_session_events: true,
    },
    Builtin {
        id: "gemini",
        title: "Gemini",
        args: &["--acp"],
        permission_mode_key: "mode",
        ask_modes: &["default"],
        allow_all_modes: &["yolo"],
        login_hint: "gemini",
        discovery: Discovery {
            executable: "gemini",
            npm_package: Some("@google/gemini-cli"),
            local_app_data_executable: None,
            ignored_path_component: None,
            install_hint: "@google/gemini-cli",
        },
        env_remove: &[],
        copilot_session_events: false,
    },
    Builtin {
        id: "claude",
        title: "Claude",
        args: &[],
        permission_mode_key: "mode",
        ask_modes: &["default"],
        allow_all_modes: &["bypassPermissions"],
        login_hint: "claude auth login",
        discovery: Discovery {
            executable: "claude-agent-acp",
            npm_package: Some("@agentclientprotocol/claude-agent-acp"),
            local_app_data_executable: None,
            ignored_path_component: None,
            install_hint: "@agentclientprotocol/claude-agent-acp",
        },
        env_remove: &[],
        copilot_session_events: false,
    },
    Builtin {
        id: "codex",
        title: "Codex",
        args: &[],
        permission_mode_key: "mode",
        // The agent mode approves routine actions itself. Read-only asks before
        // edits. The TypeScript and Rust bridges use different full-access IDs.
        ask_modes: &["read-only"],
        allow_all_modes: &["agent-full-access", "full-access"],
        login_hint: "codex login",
        discovery: Discovery {
            executable: "codex-acp",
            npm_package: Some("@agentclientprotocol/codex-acp"),
            local_app_data_executable: None,
            ignored_path_component: None,
            install_hint: "@agentclientprotocol/codex-acp",
        },
        env_remove: &[],
        copilot_session_events: false,
    },
];

pub fn builtin_agents() -> impl Iterator<Item = (&'static str, &'static str)> {
    BUILTINS.iter().map(|profile| (profile.id, profile.title))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct AgentConfig {
    pub model: String,
    pub permission: PermissionPolicy,
    pub command: PathBuf,
    pub title: Option<String>,
    pub args: Option<Vec<String>>,
    pub permission_mode_key: Option<String>,
    pub ask_modes: Option<Vec<String>>,
    pub allow_all_modes: Option<Vec<String>>,
    pub login_hint: Option<String>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            command: "auto".into(),
            model: String::new(),
            permission: PermissionPolicy::Ask,
            title: None,
            args: None,
            permission_mode_key: None,
            ask_modes: None,
            allow_all_modes: None,
            login_hint: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum PermissionPolicy {
    #[default]
    Ask,
    DenyRequests,
    AllowAll,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(transparent)]
pub struct Agents(BTreeMap<String, AgentConfig>);

impl Default for Agents {
    fn default() -> Self {
        Self(
            BUILTINS
                .iter()
                .map(|profile| (profile.id.to_owned(), AgentConfig::default()))
                .collect(),
        )
    }
}

impl<'de> Deserialize<'de> for Agents {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(Self::from)
    }
}

impl From<BTreeMap<String, AgentConfig>> for Agents {
    fn from(entries: BTreeMap<String, AgentConfig>) -> Self {
        let mut agents = Self::default();
        agents.0.extend(entries);
        agents
    }
}

impl Agents {
    pub fn iter(&self) -> impl Iterator<Item = (&String, &AgentConfig)> {
        self.0.iter()
    }

    pub fn get(&self, id: &str) -> Option<&AgentConfig> {
        self.0.get(id)
    }

    #[cfg(test)]
    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut AgentConfig> {
        self.0.get_mut(id)
    }

    pub fn title<'a>(&'a self, id: &'a str) -> &'a str {
        BUILTINS
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.title)
            .or_else(|| self.get(id)?.title.as_deref())
            .unwrap_or(id)
    }

    pub fn profile(&self, id: &str) -> Result<ProviderProfile> {
        let config = self
            .get(id)
            .with_context(|| format!("Agent '{id}' is no longer configured"))?;
        let strings = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect();
        if let Some(builtin) = BUILTINS.iter().find(|profile| profile.id == id) {
            return Ok(ProviderProfile {
                id: id.into(),
                title: builtin.title.into(),
                command: config.command.clone(),
                args: strings(builtin.args),
                permission_mode_key: builtin.permission_mode_key.into(),
                ask_modes: strings(builtin.ask_modes),
                allow_all_modes: strings(builtin.allow_all_modes),
                login_hint: Some(builtin.login_hint.into()),
                discovery: Some(builtin.discovery),
                env_remove: builtin.env_remove,
                copilot_session_events: builtin.copilot_session_events,
            });
        }
        Ok(ProviderProfile {
            id: id.into(),
            title: self.title(id).into(),
            command: config.command.clone(),
            args: config.args.clone().unwrap_or_default(),
            permission_mode_key: config
                .permission_mode_key
                .as_deref()
                .unwrap_or("mode")
                .into(),
            ask_modes: config
                .ask_modes
                .clone()
                .unwrap_or_else(|| vec!["default".into()]),
            allow_all_modes: config.allow_all_modes.clone().unwrap_or_default(),
            login_hint: config.login_hint.clone(),
            discovery: None,
            env_remove: &[],
            copilot_session_events: false,
        })
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (id, config) in &self.0 {
            ensure!(
                id.starts_with(|c: char| c.is_ascii_lowercase())
                    && id.bytes().all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, b'-' | b'_')),
                "Invalid agent ID: {id}"
            );
            if BUILTINS.iter().any(|profile| profile.id == id) {
                ensure!(
                    config.command == Path::new("auto") || config.command.is_absolute(),
                    "agents.{id}.command must be auto or an absolute executable or Node entry point"
                );
                ensure!(
                    config.title.is_none()
                        && config.args.is_none()
                        && config.permission_mode_key.is_none()
                        && config.ask_modes.is_none()
                        && config.allow_all_modes.is_none()
                        && config.login_hint.is_none(),
                    "Built-in agent {id} accepts only command, model and permission settings"
                );
                continue;
            }
            ensure!(
                config.command.is_absolute(),
                "agents.{id}.command must be an absolute executable or Node entry point"
            );
            ensure!(
                config.args.iter().flatten().all(|arg| !arg.contains('\0')),
                "agents.{id}.args contains a null character"
            );
            for (key, value) in [
                ("title", &config.title),
                ("permission_mode_key", &config.permission_mode_key),
                ("login_hint", &config.login_hint),
            ] {
                ensure!(
                    value
                        .as_ref()
                        .is_none_or(|s| !s.trim().is_empty() && !s.chars().any(char::is_control)),
                    "agents.{id}.{key} must be one non-blank line"
                );
            }
            let profile = self.profile(id)?;
            for (name, values) in [
                ("ask_modes", &profile.ask_modes),
                ("allow_all_modes", &profile.allow_all_modes),
            ] {
                ensure!(
                    values
                        .iter()
                        .all(|s| !s.trim().is_empty() && !s.chars().any(char::is_control)),
                    "agents.{id}.{name} contains a blank or invalid mode"
                );
            }
            ensure!(
                !profile.ask_modes.is_empty()
                    && profile.allow_all_modes.iter().all(|mode| mode != "plan" && !profile.ask_modes.contains(mode)),
                "agents.{id} must define an ask mode, and allow-all modes must differ from ask and plan"
            );
        }
        Ok(())
    }
}
