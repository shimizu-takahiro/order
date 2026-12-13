use crate::catalog::{ActionId, ActionRegistry, BuiltinId};
pub use crate::commands::expand_template;
use crate::commands::{
    identifier, validate_local_path, validate_script_interpreter, CommandRegistry, CommandSettings,
    CommandTarget, CompiledCommand, DiscoveredScript, MAX_COMMANDS,
};
pub use crate::providers::{AgentConfig, Agents, PermissionPolicy};
use crate::providers::{ProviderProfile, DEFAULT_PROVIDER};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

mod actions;
pub mod edit;
mod file;
pub use actions::{ActionOverrides, AskOverrides, DoneOverrides, NoteOverrides, TodoOverrides};
#[cfg(feature = "bindings")]
pub use file::ActionSettings;

pub const DEFAULT_CONFIG: &str = include_str!("../config.default.toml");

/// Publish settings and their validated command definitions as one immutable
/// snapshot. Readers can keep it through a reload without copying templates.
pub struct Configuration {
    settings: Settings,
    pub registry: ActionRegistry,
    pub commands: CommandRegistry,
    discovered: Vec<DiscoveredScript>,
    discovery_warnings: Vec<String>,
}

impl Configuration {
    pub fn discovered_scripts(&self) -> &[DiscoveredScript] {
        &self.discovered
    }

    pub fn discovery_warnings(&self) -> &[String] {
        &self.discovery_warnings
    }

    pub fn same_runtime_settings(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.discovered == other.discovered
            && self.discovery_warnings == other.discovery_warnings
    }

    fn effective_settings(&self) -> Settings {
        let mut settings = self.settings.clone();
        settings.commands.extend(
            self.discovered
                .iter()
                .map(|script| (script.id.clone(), script.command.clone())),
        );
        settings
    }

    pub fn with_discovered_scripts(
        mut self,
        candidates: Vec<DiscoveredScript>,
        mut warnings: Vec<String>,
    ) -> Result<Self> {
        let mut names: HashSet<String> = ActionId::ALL
            .iter()
            .flat_map(|action| {
                std::iter::once(action.name().to_owned()).chain(action.default_aliases())
            })
            .collect();
        names.extend(self.registry.iter().flat_map(|action| {
            std::iter::once(action.id.name().to_lowercase())
                .chain(action.aliases.iter().map(|alias| alias.to_lowercase()))
        }));
        names.extend(self.settings.commands.keys().cloned());
        names.extend(
            self.settings
                .actions
                .presentation
                .values()
                .filter_map(|action| action.aliases.as_ref())
                .flatten()
                .map(|alias| alias.to_lowercase()),
        );
        for mut script in candidates {
            if self.settings.commands.len() + self.discovered.len() == MAX_COMMANDS {
                warnings.push(format!(
                    "Use at most {MAX_COMMANDS} configured and discovered commands together"
                ));
                break;
            }
            let id = &script.id;
            if !identifier(id)
                || names.contains(id)
                || script.command.aliases.iter().any(|alias| {
                    let alias = alias.to_lowercase();
                    alias != *id && names.contains(&alias)
                })
            {
                warnings.push(format!(
                    "{} conflicts with an existing command ID or alias",
                    script.script.display()
                ));
                continue;
            }
            if !matches!(&script.command.target, CommandTarget::Script { script: target, .. } if target == &script.script)
            {
                bail!("A discovered command must launch its fixed script");
            }
            script.command.enabled = true;
            script.command.confirm = true;
            CompiledCommand::compile(&script.command)
                .with_context(|| format!("Compile discovered command {id}"))?;
            names.insert(id.clone());
            names.extend(
                script
                    .command
                    .aliases
                    .iter()
                    .map(|alias| alias.to_lowercase()),
            );
            self.discovered.push(script);
        }
        if !self.discovered.is_empty() {
            let effective = self.effective_settings();
            self.commands = CommandRegistry::compile(&effective)?;
            self.registry = ActionRegistry::compile(&effective, &self.commands);
        }
        self.discovery_warnings = warnings;
        Ok(self)
    }
}

impl std::ops::Deref for Configuration {
    type Target = Settings;
    fn deref(&self) -> &Settings {
        &self.settings
    }
}

impl Default for Configuration {
    fn default() -> Self {
        let settings = Settings::default();
        let commands = CommandRegistry::default();
        Self {
            registry: ActionRegistry::compile(&settings, &commands),
            settings,
            commands,
            discovered: Vec::new(),
            discovery_warnings: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Default, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub hotkeys: Hotkeys,
    pub launcher: Launcher,
    pub appearance: Appearance,
    pub popup: Popup,
    pub vault: Vault,
    pub attachments: AttachmentSettings,
    #[cfg_attr(feature = "bindings", ts(as = "BTreeMap<String, AgentConfig>"))]
    pub agents: Agents,
    pub editor: Editor,
    pub search: SearchSettings,
    pub workspaces: Vec<Workspace>,
    #[cfg_attr(feature = "bindings", ts(as = "BTreeMap<String, ActionSettings>"))]
    pub actions: ActionOverrides,
    pub commands: BTreeMap<String, CommandSettings>,
    #[cfg_attr(feature = "bindings", ts(optional, as = "Option<Vec<ScriptFolder>>"))]
    pub script_folders: Vec<ScriptFolder>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct ScriptFolder {
    pub path: PathBuf,
    pub interpreter: PathBuf,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct AttachmentSettings {
    pub image_name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(default, deny_unknown_fields)]
pub struct Editor {
    pub code: PathBuf,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            code: "auto".into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct SearchSettings {
    pub batch_size: usize,
    pub max_hits: usize,
    pub time_budget_ms: u64,
    pub max_entries: usize,
    pub max_total_bytes: u64,
    pub max_file_bytes: u64,
    pub max_line_bytes: usize,
    pub snippet_chars: usize,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            batch_size: 20,
            max_hits: 100,
            time_budget_ms: 2_000,
            max_entries: 100_000,
            max_total_bytes: 32 * 1024 * 1024,
            max_file_bytes: 1024 * 1024,
            max_line_bytes: 64 * 1024,
            snippet_chars: 160,
        }
    }
}

impl SearchSettings {
    pub fn validate(&self) -> Result<()> {
        for (key, value, max) in [
            ("batch_size", self.batch_size as u64, 100),
            ("max_hits", self.max_hits as u64, 1_000),
            ("time_budget_ms", self.time_budget_ms, 10_000),
            ("max_entries", self.max_entries as u64, 1_000_000),
            ("max_total_bytes", self.max_total_bytes, 256 * 1024 * 1024),
            ("max_file_bytes", self.max_file_bytes, 8 * 1024 * 1024),
            ("max_line_bytes", self.max_line_bytes as u64, 1024 * 1024),
            ("snippet_chars", self.snippet_chars as u64, 500),
        ] {
            ensure!(
                (1..=max).contains(&value),
                "search.{key} must be between 1 and {max}"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub permission: Option<PermissionPolicy>,
    pub name: String,
    pub path: std::path::PathBuf,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum VaultKind {
    #[default]
    Auto,
    Obsidian,
    Logseq,
    Zettlr,
    Foam,
    Markdown,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum ImageEmbed {
    #[default]
    File,
    Base64,
}

impl ImageEmbed {
    pub fn is_file(&self) -> bool {
        matches!(self, Self::File)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum TaskStyle {
    #[default]
    Auto,
    Checkbox,
    Logseq,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum NoteOpenWith {
    #[default]
    Auto,
    Obsidian,
    Logseq,
    Code,
    DefaultApp,
    Reveal,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct Vault {
    pub kind: VaultKind,
    pub path: String,
    pub daily_folder: Option<String>,
    pub daily_format: Option<String>,
    pub daily_template: Option<String>,
    pub attachment_folder: Option<String>,
    pub link_style: Option<LinkStyle>,
    pub image_embed: ImageEmbed,
    pub task_style: TaskStyle,
    pub note_template: Option<String>,
    pub open_with: NoteOpenWith,
}

impl Default for Vault {
    fn default() -> Self {
        Self {
            kind: VaultKind::Auto,
            path: "auto".into(),
            daily_folder: None,
            daily_format: None,
            daily_template: None,
            attachment_folder: None,
            link_style: None,
            image_embed: ImageEmbed::File,
            task_style: TaskStyle::Auto,
            note_template: None,
            open_with: NoteOpenWith::Auto,
        }
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum LinkStyle {
    Wikilink,
    Markdown,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(default, deny_unknown_fields)]
pub struct Hotkeys {
    pub launcher: String,
    // Shows and focuses the popup. Empty disables it.
    pub popup: String,
}
impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            launcher: "Alt+Space".into(),
            popup: "Alt+Shift+Space".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum MonitorChoice {
    #[default]
    ActiveWindow,
    Cursor,
    Primary,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum Placement {
    Center(Center),
    Fraction(f64),
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Center {
    Center,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum BlurPolicy {
    #[default]
    WhenEmpty,
    Always,
    Never,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct Launcher {
    pub monitor: MonitorChoice,
    pub top: Placement,
    pub hide_on_blur: BlurPolicy,
    pub draft_keep_seconds: u32,
    pub ime_off_on_summon: bool,
    pub default_action: ActionId,
    pub pinned: Vec<ActionId>,
}
impl Default for Launcher {
    fn default() -> Self {
        Self {
            monitor: MonitorChoice::default(),
            top: Placement::Center(Center::Center),
            hide_on_blur: BlurPolicy::default(),
            draft_keep_seconds: 120,
            ime_off_on_summon: false,
            default_action: ActionId::Ask,
            pinned: vec![ActionId::Todo, ActionId::Done, ActionId::Ask],
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum Backdrop {
    #[default]
    Acrylic,
    AcrylicAccent,
    Clear,
    None,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    pub backdrop: Backdrop,
    pub refraction: bool,
    pub tint_strength: u8,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            backdrop: Backdrop::Acrylic,
            refraction: true,
            tint_strength: 35,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    #[default]
    BottomRight,
    TopRight,
    BottomLeft,
    TopLeft,
}
#[derive(Clone, Debug, Deserialize, Serialize, Default, PartialEq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct Popup {
    pub corner: Corner,
    // Hide the popup this many seconds after an answer finishes. 0 = never.
    pub auto_hide_seconds: u32,
}

impl Settings {
    pub fn default_agent(&self) -> &str {
        self.actions
            .ask
            .agent
            .as_deref()
            .unwrap_or(DEFAULT_PROVIDER)
    }

    pub fn provider(&self, id: &str) -> Result<ProviderProfile> {
        self.agents.profile(id)
    }

    pub fn provider_title<'a>(&'a self, id: &'a str) -> &'a str {
        self.agents.title(id)
    }

    pub fn image_name(&self) -> &str {
        self.attachments
            .image_name
            .as_deref()
            .unwrap_or("Pasted image {timestamp}")
    }

    pub fn aliases(&self, action: &ActionId) -> Vec<String> {
        match action {
            ActionId::Builtin(id) => self
                .actions
                .presentation
                .get(id)
                .and_then(|options| options.aliases.clone())
                .unwrap_or_else(|| action.default_aliases()),
            ActionId::Custom(name) => {
                let mut aliases = self
                    .commands
                    .get(name)
                    .map(|command| command.aliases.clone())
                    .unwrap_or_default();
                if !aliases.iter().any(|alias| alias.eq_ignore_ascii_case(name)) {
                    aliases.insert(0, name.clone());
                }
                aliases
            }
        }
    }

    pub fn expand_prompt(&self, id: &str, input: &str) -> Result<String> {
        let command = self
            .commands
            .get(id)
            .filter(|command| command.enabled)
            .ok_or_else(|| {
                anyhow!("Prompt action '{id}' changed or was removed. Choose the action again.")
            })?;
        Ok(CompiledCommand::compile(command)?
            .expand_prompt(input, true)?
            .text)
    }

    pub fn parse(source: &str) -> Result<Self> {
        Ok(Self::compile(source)?.settings)
    }
    pub fn compile(source: &str) -> Result<Configuration> {
        let settings = Self::decode(source)?;
        settings.validate_hotkey_fields()?;
        settings.validate()
    }

    fn decode(source: &str) -> Result<Self> {
        let file: file::ConfigFile = toml::from_str(source).map_err(|err: toml::de::Error| {
            let line = err
                .span()
                .map(|r| {
                    source.as_bytes()[..r.start.min(source.len())]
                        .iter()
                        .filter(|&&b| b == b'\n')
                        .count()
                        + 1
                })
                .unwrap_or(1);
            anyhow!("config.toml line {line}: {}", err.message())
        })?;
        Ok(file.into_settings())
    }

    fn validate_hotkey_fields(&self) -> Result<()> {
        ensure!(
            !self.hotkeys.launcher.trim().is_empty(),
            "hotkeys.launcher needs a shortcut"
        );
        ensure!(
            !self
                .hotkeys
                .launcher
                .trim()
                .eq_ignore_ascii_case(self.hotkeys.popup.trim()),
            "hotkeys.launcher and hotkeys.popup must differ"
        );
        Ok(())
    }

    fn validate(self) -> Result<Configuration> {
        let settings = self;
        settings.search.validate()?;
        ensure!(
            settings.script_folders.len() <= 8,
            "Use at most eight script folders"
        );
        let mut script_folders = HashSet::new();
        for folder in &settings.script_folders {
            validate_local_path(&folder.path).context("script_folders.path")?;
            validate_script_interpreter(&folder.interpreter)
                .context("script_folders.interpreter")?;
            ensure!(
                script_folders.insert(folder.path.to_string_lossy().to_lowercase()),
                "Script folders contains a repeated path"
            );
        }
        ensure!(
            settings.appearance.tint_strength <= 100,
            "appearance.tint_strength must be between 0 and 100"
        );
        if let Placement::Fraction(f) = settings.launcher.top {
            ensure!(
                (0.0..=1.0).contains(&f),
                "launcher.top must be center or between 0 and 1"
            )
        }
        settings.agents.validate()?;
        let code = &settings.editor.code;
        ensure!(
            code == Path::new("auto")
                || (code.is_absolute()
                    && code
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("Code.exe"))),
            "editor.code must be auto or an absolute path to Code.exe"
        );
        let mut names = HashSet::new();
        if let Some(heading) = &settings.actions.ask.save_heading {
            ensure!(
                !heading.trim().is_empty() && !heading.contains(['\r', '\n']),
                "actions.ask.save_heading must be one heading name"
            );
        }
        for ws in &settings.workspaces {
            if let Some(id) = ws.agent.as_deref() {
                ensure!(
                    settings.agents.get(id).is_some(),
                    "Workspace '{}' refers to unknown agent '{id}'",
                    ws.name
                );
            }
            ensure!(
                names.insert(ws.name.to_lowercase()),
                "Duplicate workspace name: {}",
                ws.name
            );
            ensure!(
                !ws.name.trim().is_empty()
                    && (ws.path == std::path::Path::new("~") || ws.path.is_absolute()),
                "A workspace needs a name and an absolute path or ~"
            );
        }
        if let Some(edge) = settings.actions.ask.image_max_edge {
            ensure!(
                (1..=8192).contains(&edge),
                "actions.ask.image_max_edge must be between 1 and 8192"
            );
        }
        let mut seen = HashSet::new();
        for id in &settings.launcher.pinned {
            ensure!(
                seen.insert(id),
                "launcher.pinned contains a repeated action"
            );
        }
        ensure!(
            settings.popup.auto_hide_seconds <= 86_400,
            "popup.auto_hide_seconds must be between 0 and 86400"
        );
        if let Some(name) = settings.attachments.image_name.as_deref() {
            let sample = name.replace("{timestamp}", "20261231235959");
            ensure!(
                !sample.trim().is_empty()
                    && sample.len() <= 200
                    && !sample.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
                    && !sample.chars().any(char::is_control),
                "attachments.image_name must be a file name without \\ / : * ? \" < > |"
            );
        }
        let v = &settings.vault;
        for (key, value) in [
            ("daily_folder", &v.daily_folder),
            ("daily_template", &v.daily_template),
            ("attachment_folder", &v.attachment_folder),
        ] {
            if let Some(val) = value {
                ensure!(
                    !val.chars().any(char::is_control)
                        && !val.contains([':', '*', '?', '"', '<', '>', '|'])
                        && !val.split(['/', '\\']).any(|part| part == ".."),
                    "vault.{key} must be a folder inside the vault"
                );
            }
        }
        if let Some(format) = &v.daily_format {
            let sample = chrono::NaiveDate::from_ymd_opt(2026, 12, 31)
                .and_then(|d| d.and_hms_opt(23, 59, 59))
                .unwrap();
            ensure!(
                !format.trim().is_empty()
                    && crate::vault::moment(format, sample).is_ok_and(|n| !n.trim().is_empty()),
                "vault.daily_format uses a date token Order cannot write (day and month names are locale-dependent)"
            );
        }
        if let Some(template) = &v.note_template {
            ensure!(
                !template.trim().is_empty() && template.contains("{text}"),
                "vault.note_template must include {{text}}"
            );
        }
        let mut aliases = HashSet::new();
        let vault_path = v.path.trim();
        ensure!(
            vault_path.is_empty()
                || vault_path == "auto"
                || vault_path == "~"
                || vault_path.starts_with("~/")
                || vault_path.starts_with("~\\")
                || std::path::Path::new(vault_path).is_absolute(),
            "vault.path must be auto, empty, ~, or an absolute folder path"
        );
        for (id, note) in [
            (BuiltinId::Todo, &settings.actions.todo.note),
            (BuiltinId::Done, &settings.actions.done.note),
            (BuiltinId::Note, &settings.actions.note),
        ] {
            let name = id.name();
            if let Some(heading) = &note.heading {
                ensure!(
                    !heading.trim().is_empty() && !heading.contains(['\r', '\n']),
                    "actions.{name}.heading must be one heading name"
                );
            }
            if let Some(stamp) = &note.stamp {
                ensure!(
                    !stamp.contains(['\r', '\n']),
                    "actions.{name}.stamp must fit on one line"
                );
            }
        }
        if let Some(line) = &settings.actions.todo.line {
            ensure!(
                (line.starts_with("- [ ] ") || line.starts_with("- TODO "))
                    && line.matches("{text}").count() == 1
                    && !line.contains(['\r', '\n']),
                "actions.todo.line must start with - [ ] or - TODO and contain one {{text}} placeholder"
            );
        }
        if let Some(agent) = settings.actions.ask.agent.as_deref() {
            settings.provider(agent).context("actions.ask.agent")?;
        }
        for (id, action) in &settings.actions.presentation {
            let name = id.name();
            if let Some(configured) = &action.aliases {
                let mut unique = HashSet::new();
                for alias in configured {
                    ensure!(
                        !alias.is_empty()
                            && !alias.contains(char::is_whitespace)
                            && unique.insert(alias.to_lowercase()),
                        "actions.{name}.aliases contains a blank, spaced or repeated alias"
                    );
                }
            }
        }
        let commands = CommandRegistry::compile(&settings)?;
        let registry = ActionRegistry::compile(&settings, &commands);
        ensure!(
            registry
                .get(&settings.launcher.default_action)
                .is_some_and(|a| a.fallback_label.is_some()),
            "launcher.default_action must be ask, todo, done or an enabled prompt"
        );
        for pinned in &settings.launcher.pinned {
            ensure!(
                registry.get(pinned).is_some(),
                "launcher.pinned contains an unavailable action: {}",
                pinned.name()
            );
        }
        let ids: HashSet<_> = registry
            .iter()
            .filter_map(|action| match &action.id {
                ActionId::Builtin(id) if !id.reserves_name() => None,
                _ => Some(action.id.name()),
            })
            .collect();
        for action in registry.iter() {
            let id = &action.id;
            for alias in &action.aliases {
                if alias.is_empty()
                    || alias.contains(char::is_whitespace)
                    || (!id.name().eq_ignore_ascii_case(alias)
                        && ids.contains(alias.to_ascii_lowercase().as_str()))
                    || !aliases.insert(alias.to_lowercase())
                {
                    let table = if matches!(id, ActionId::Custom(_)) {
                        "commands"
                    } else {
                        "actions"
                    };
                    bail!(
                        "{table}.{}.aliases contains a blank, spaced or conflicting alias",
                        id.name()
                    )
                }
            }
        }
        Ok(Configuration {
            settings,
            registry,
            commands,
            discovered: Vec::new(),
            discovery_warnings: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_equality_ignores_comments_but_detects_behavior_changes() {
        let original = Settings::compile(
            "[actions.ask]\nagent = 'copilot'\n[agents.copilot]\npermission = 'ask'\n\
             [commands.brief]\ntitle='brief'\nenabled=true\ntarget={kind='prompt', template='Summarize {text}'}",
        )
        .unwrap();
        let edited = Settings::compile(
            "# User comment\n[actions.ask]\nagent = 'copilot'\n[agents.copilot]\npermission = 'ask'\n\
             [commands.brief]\ntitle='brief'\nenabled=true\ntarget={kind='prompt', template='Summarize {text}'}",
        )
        .unwrap();
        assert_eq!(*original, *edited);
        for settings in [
            "[actions.ask]\nagent = 'copilot'\n[agents.copilot]\npermission = 'deny-requests'\n\
             [commands.brief]\ntitle='brief'\nenabled=true\ntarget={kind='prompt', template='Summarize {text}'}",
            "[actions.ask]\nagent = 'codex'\n[agents.copilot]\npermission = 'ask'\n\
             [commands.brief]\ntitle='brief'\nenabled=true\ntarget={kind='prompt', template='Summarize {text}'}",
            "[actions.ask]\nagent = 'copilot'\n[agents.copilot]\npermission = 'ask'\n\
             [commands.brief]\ntitle='brief'\nenabled=true\ntarget={kind='prompt', template='Translate {text}'}",
        ] {
            assert_ne!(*original, *Settings::compile(settings).unwrap());
        }
    }

    #[test]
    fn defaults_and_overrides() {
        let defaults = Settings::parse(DEFAULT_CONFIG).unwrap();
        assert_eq!(defaults.hotkeys.launcher, "Alt+Space");
        assert_eq!(defaults.aliases(&ActionId::Todo), ["todo", "t"]);
        let configured =
            Settings::parse("[actions.todo]\naliases=['task']\n[vault]\npath='auto'").unwrap();
        assert_eq!(configured.aliases(&ActionId::Todo), ["task"]);
        assert_eq!(configured.launcher.draft_keep_seconds, 120);
    }
    #[test]
    fn code_editor_accepts_auto_or_an_absolute_code_executable() {
        assert_eq!(Settings::parse("").unwrap().editor.code, Path::new("auto"));
        let path = if cfg!(windows) {
            r"C:\Program Files\Microsoft VS Code\code.exe"
        } else {
            "/Applications/VS Code/code.exe"
        };
        let configured = Settings::parse(&format!("[editor]\ncode='{path}'")).unwrap();
        assert_eq!(configured.editor.code, Path::new(path));
        for value in [
            "Code.exe",
            "C:Code.exe",
            "",
            r"C:\Editors\script.cmd",
            "/opt/editor",
        ] {
            assert!(
                Settings::parse(&format!("[editor]\ncode='{value}'")).is_err(),
                "{value}"
            );
        }
    }
    #[test]
    fn attachment_image_name_is_configured_under_attachments() {
        let configured = "[attachments]\nimage_name = 'Capture {timestamp}'";
        assert_eq!(
            Settings::parse(configured).unwrap().image_name(),
            "Capture {timestamp}"
        );
        assert!(Settings::parse("[actions.todo]\nimage_name = 'Old {timestamp}'").is_err());
        assert_eq!(Settings::default().image_name(), "Pasted image {timestamp}");
        assert!(Settings::parse("[attachments]\nimage_name = 'bad/name.png'").is_err());
    }
    #[test]
    fn workspace_search_defaults_and_overrides_are_bounded() {
        assert_eq!(
            Settings::parse(DEFAULT_CONFIG).unwrap().search,
            SearchSettings::default()
        );
        let config =
            Settings::parse("[search]\nbatch_size=7\nmax_hits=25\nmax_line_bytes=2048").unwrap();
        assert_eq!(
            (
                config.search.batch_size,
                config.search.max_hits,
                config.search.max_line_bytes
            ),
            (7, 25, 2048)
        );
        for (field, value) in [
            ("batch_size", 0),
            ("max_hits", 1001),
            ("time_budget_ms", 10001),
            ("max_entries", 0),
            ("max_file_bytes", 8_388_609),
            ("max_total_bytes", 268_435_457),
            ("max_line_bytes", 1_048_577),
            ("snippet_chars", 501),
        ] {
            let error = Settings::parse(&format!("[search]\n{field}={value}")).unwrap_err();
            assert!(error.to_string().contains(field), "{error}");
        }
    }
    #[test]
    fn prompt_commands_validate_and_expand_as_literal_text() {
        let cfg=Settings::parse("[commands.brief]\ntitle='brief'\nenabled=true\ntarget={kind='prompt', template='Summarize {text}'}\naliases=['b']\n[commands.check]\ntitle='check'\nenabled=true\ntarget={kind='prompt', template='Check the file'}\n[launcher]\ndefault_action='brief'\npinned=['brief','todo']").unwrap();
        assert_eq!(
            cfg.expand_prompt("brief", "$HOME {text} 日本語").unwrap(),
            "Summarize $HOME {text} 日本語"
        );
        assert_eq!(
            cfg.expand_prompt("check", "notes").unwrap(),
            "Check the file\n\nnotes"
        );
        assert_eq!(cfg.expand_prompt("check", "").unwrap(), "Check the file");
        for source in [
            "[actions.brief]\ntitle='Brief'",
            "[commands.bad]\ntitle='bad'\nenabled=true\ntarget={kind='prompt', template=' '}\n",
            "[commands.bad]\ntitle='bad'\nenabled=true\ntarget={kind='prompt', template='x'}\naliases=['todo']",
            "[launcher]\npinned=['missing']",
        ] {
            assert!(Settings::parse(source).is_err(), "{source}");
        }
        assert!(cfg.expand_prompt("deleted", "x").is_err());
    }
    #[test]
    fn reports_line_and_conflicts() {
        assert!(Settings::parse("# first\n[broken\n")
            .unwrap_err()
            .to_string()
            .contains("line 2"));
        assert!(Settings::parse("[actions.todo]\naliases=['A']").is_err());
    }
    #[test]
    fn unknown_keys_and_unwritable_overrides_are_reported() {
        let err = Settings::parse("[launcher]\nhide_on_blurr = 'never'").unwrap_err();
        assert!(err.to_string().contains("line 2"), "{err}");
        assert!(Settings::parse("[popup]\nauto_hide = 3").is_err());
        let cfg =
            Settings::parse("[popup]\nauto_hide_seconds = 5\n[hotkeys]\npopup = 'Alt+Q'").unwrap();
        assert_eq!(
            (cfg.popup.auto_hide_seconds, cfg.hotkeys.popup.as_str()),
            (5, "Alt+Q")
        );
        assert_eq!(Settings::default().hotkeys.popup, "Alt+Shift+Space");
        for bad in [
            "[attachments]\nimage_name = 'a/b {timestamp}'",
            "[vault]\ndaily_folder = '../outside'",
            "[vault]\ndaily_format = 'dddd'",
            "[hotkeys]\npopup = 'alt+space'",
        ] {
            assert!(Settings::parse(bad).is_err(), "{bad}");
        }
        assert!(Settings::parse("[vault]\ndaily_format = 'GGGG/[W]WW'").is_ok());
    }
}
