use super::{
    actions::{
        ActionOverrides, ActionPresentation, AskOverrides, DoneOverrides, NoteOverrides,
        TodoOverrides,
    },
    Agents, Appearance, AttachmentSettings, BlurPolicy, Editor, Hotkeys, Launcher, MonitorChoice,
    Placement, Popup, ScriptFolder, SearchSettings, Settings, Vault, Workspace,
};
use crate::{
    catalog::{ActionId, BuiltinId},
    commands::CommandSettings,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ConfigFile {
    hotkeys: Hotkeys,
    launcher: ConfigLauncher,
    appearance: Appearance,
    popup: Popup,
    vault: Vault,
    attachments: AttachmentSettings,
    agents: Agents,
    editor: Editor,
    search: SearchSettings,
    workspaces: Vec<Workspace>,
    actions: ActionOverrides,
    commands: BTreeMap<String, CommandSettings>,
    script_folders: Vec<ScriptFolder>,
}

impl Default for ConfigFile {
    fn default() -> Self {
        let defaults = Settings::default();
        Self {
            hotkeys: defaults.hotkeys,
            launcher: ConfigLauncher::default(),
            appearance: defaults.appearance,
            popup: defaults.popup,
            vault: Vault::default(),
            attachments: defaults.attachments,
            agents: defaults.agents,
            editor: defaults.editor,
            search: defaults.search,
            workspaces: defaults.workspaces,
            actions: ActionOverrides::default(),
            commands: defaults.commands,
            script_folders: defaults.script_folders,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ConfigLauncher {
    monitor: MonitorChoice,
    top: Placement,
    hide_on_blur: BlurPolicy,
    draft_keep_seconds: u32,
    ime_off_on_summon: bool,
    default_action: ConfigId,
    pinned: Vec<ConfigId>,
}

impl Default for ConfigLauncher {
    fn default() -> Self {
        let defaults = Launcher::default();
        Self {
            monitor: defaults.monitor,
            top: defaults.top,
            hide_on_blur: defaults.hide_on_blur,
            draft_keep_seconds: defaults.draft_keep_seconds,
            ime_off_on_summon: defaults.ime_off_on_summon,
            default_action: ConfigId::Tagged(defaults.default_action),
            pinned: defaults.pinned.into_iter().map(ConfigId::Tagged).collect(),
        }
    }
}

/// A launcher reference: a plain name, or `{ builtin = "..." }` /
/// `{ custom = "..." }` when the name alone would select another action.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum ConfigId {
    Tagged(ActionId),
    Name(String),
}

impl ConfigId {
    pub(super) fn resolve(self, commands: &BTreeMap<String, CommandSettings>) -> ActionId {
        match self {
            Self::Tagged(id) => id,
            Self::Name(name) => ActionId::builtin(&name)
                .filter(|id| id.reserves_name() || !commands.contains_key(&name))
                .map_or(ActionId::Custom(name), ActionId::Builtin),
        }
    }
}

impl ConfigFile {
    pub(super) fn into_settings(self) -> Settings {
        let commands = self.commands;
        let launcher = Launcher {
            monitor: self.launcher.monitor,
            top: self.launcher.top,
            hide_on_blur: self.launcher.hide_on_blur,
            draft_keep_seconds: self.launcher.draft_keep_seconds,
            ime_off_on_summon: self.launcher.ime_off_on_summon,
            default_action: self.launcher.default_action.resolve(&commands),
            pinned: self
                .launcher
                .pinned
                .into_iter()
                .map(|id| id.resolve(&commands))
                .collect(),
        };
        Settings {
            hotkeys: self.hotkeys,
            appearance: self.appearance,
            popup: self.popup,
            vault: self.vault,
            attachments: self.attachments,
            agents: self.agents,
            editor: self.editor,
            search: self.search,
            workspaces: self.workspaces,
            actions: self.actions,
            commands,
            script_folders: self.script_folders,
            launcher,
        }
    }
}

/// Shared projection for config TOML and the sparse Settings editor form.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(rename_all = "camelCase"))]
#[serde(default, deny_unknown_fields)]
pub struct ActionSettings {
    enabled: bool,
    title: Option<String>,
    description: Option<String>,
    placeholder: Option<String>,
    keywords: Vec<String>,
    agent: Option<String>,
    save_heading: Option<String>,
    image_max_edge: Option<u32>,
    aliases: Option<Vec<String>>,
    heading: Option<String>,
    line: Option<String>,
    lookback_days: Option<u16>,
    stamp: Option<String>,
}

impl Default for ActionSettings {
    fn default() -> Self {
        Self::from(&ActionPresentation::default())
    }
}

impl From<&ActionPresentation> for ActionSettings {
    fn from(options: &ActionPresentation) -> Self {
        Self {
            enabled: options.enabled,
            title: options.title.clone(),
            description: options.description.clone(),
            placeholder: options.placeholder.clone(),
            keywords: options.keywords.clone(),
            agent: None,
            save_heading: None,
            image_max_edge: None,
            aliases: options.aliases.clone(),
            heading: None,
            line: None,
            lookback_days: None,
            stamp: None,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(transparent)]
pub(super) struct ActionTables(BTreeMap<String, ActionSettings>);

impl TryFrom<ActionTables> for ActionOverrides {
    type Error = anyhow::Error;

    fn try_from(tables: ActionTables) -> Result<Self> {
        let mut actions = Self::default();
        for (name, options) in tables.0 {
            let id = ActionId::builtin(&name)
                .with_context(|| format!("Unknown built-in action {name}"))?;
            let accepts_notes = matches!(id, BuiltinId::Todo | BuiltinId::Done | BuiltinId::Note);
            for (field, is_set, allowed) in [
                (
                    "save_heading",
                    options.save_heading.is_some(),
                    id == BuiltinId::Ask,
                ),
                (
                    "image_max_edge",
                    options.image_max_edge.is_some(),
                    id == BuiltinId::Ask,
                ),
                ("line", options.line.is_some(), id == BuiltinId::Todo),
                (
                    "lookback_days",
                    options.lookback_days.is_some(),
                    id == BuiltinId::Done,
                ),
                ("heading", options.heading.is_some(), accepts_notes),
                ("stamp", options.stamp.is_some(), accepts_notes),
            ] {
                ensure!(
                    !is_set || allowed,
                    "actions.{name}.{field} does not apply to this action"
                );
            }
            actions.insert(id, options)?;
        }
        Ok(actions)
    }
}

impl From<ActionOverrides> for ActionTables {
    fn from(actions: ActionOverrides) -> Self {
        let mut tables: BTreeMap<_, _> = actions
            .presentation
            .iter()
            .map(|(id, options)| (id.name().to_owned(), ActionSettings::from(options)))
            .collect();
        if actions.todo != TodoOverrides::default() {
            let options = tables.entry(BuiltinId::Todo.name().into()).or_default();
            options.heading = actions.todo.note.heading;
            options.stamp = actions.todo.note.stamp;
            options.line = actions.todo.line;
        }
        if actions.done != DoneOverrides::default() {
            let options = tables.entry(BuiltinId::Done.name().into()).or_default();
            options.heading = actions.done.note.heading;
            options.stamp = actions.done.note.stamp;
            options.lookback_days = actions.done.lookback_days;
        }
        if actions.note != NoteOverrides::default() {
            let options = tables.entry(BuiltinId::Note.name().into()).or_default();
            options.heading = actions.note.heading;
            options.stamp = actions.note.stamp;
        }
        if actions.ask != AskOverrides::default() {
            let options = tables.entry(BuiltinId::Ask.name().into()).or_default();
            options.agent = actions.ask.agent;
            options.save_heading = actions.ask.save_heading;
            options.image_max_edge = actions.ask.image_max_edge;
        }
        Self(tables)
    }
}

impl ActionOverrides {
    fn insert(&mut self, id: BuiltinId, options: ActionSettings) -> Result<()> {
        let name = id.name();
        ensure!(
            options.agent.is_none() || id == BuiltinId::Ask,
            "actions.{name}.agent applies only to Ask"
        );
        let note = NoteOverrides {
            heading: options.heading,
            stamp: options.stamp,
        };
        match id {
            BuiltinId::Todo => {
                self.todo = TodoOverrides {
                    note,
                    line: options.line,
                }
            }
            BuiltinId::Done => {
                self.done = DoneOverrides {
                    note,
                    lookback_days: options.lookback_days,
                }
            }
            BuiltinId::Note => self.note = note,
            BuiltinId::Ask => {
                self.ask = AskOverrides {
                    agent: options.agent,
                    save_heading: options.save_heading,
                    image_max_edge: options.image_max_edge,
                }
            }
            _ => (),
        }
        ensure!(
            self.presentation
                .insert(
                    id,
                    ActionPresentation {
                        enabled: options.enabled,
                        title: options.title,
                        description: options.description,
                        placeholder: options.placeholder,
                        aliases: options.aliases,
                        keywords: options.keywords,
                    }
                )
                .is_none(),
            "actions.{name} is configured more than once"
        );
        Ok(())
    }
}
