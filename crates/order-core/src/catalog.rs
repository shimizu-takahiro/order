use crate::{
    commands::{CommandDefinition, CommandRegistry},
    settings::Settings,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

mod builtins;
pub use builtins::BuiltinId;

/// Built-in identities and user-defined names are independent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ActionId {
    Builtin(BuiltinId),
    Custom(String),
}

impl ActionId {
    pub fn name(&self) -> &str {
        match self {
            Self::Builtin(id) => id.name(),
            Self::Custom(name) => name,
        }
    }

    pub fn builtin(name: &str) -> Option<BuiltinId> {
        BuiltinId::ALL.iter().copied().find(|id| id.name() == name)
    }

    pub fn rank_key(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Builtin(id) => id.name().into(),
            Self::Custom(name) => format!("custom:{name}").into(),
        }
    }

    pub(crate) fn default_aliases(&self) -> Vec<String> {
        match self {
            Self::Builtin(id) => words(id.descriptor().aliases),
            Self::Custom(name) => vec![name.clone()],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    Builtin,
    Prompt,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ActionInput {
    Content,
    Optional,
    Tasks,
    Picker,
    None,
    Open,
    Calculation,
    Search,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AttachmentPolicy {
    None,
    Any,
    OneFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Verb {
    AddTask,
    LogDone,
    Ask,
    Workspace,
    History,
    SaveAndOpen,
    SaveNote,
    ContinueLatest,
    Show,
    Code,
    Open,
    CopyResult,
    Find,
    Grep,
    Exec,
    RunCommand,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Operation {
    pub verb: Verb,
    pub label: String,
}

impl Operation {
    fn new(verb: Verb, label: impl Into<String>) -> Self {
        Self {
            verb,
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "bindings", ts(rename = "WireAction"))]
pub struct Action {
    pub id: ActionId,
    pub kind: ActionKind,
    pub icon: &'static str,
    pub title: String,
    pub description: String,
    pub placeholder: String,
    pub route: ActionRoute,
    pub input: ActionInput,
    pub attachment_policy: AttachmentPolicy,
    // None excludes this action from fallback selection.
    pub fallback_label: Option<String>,
    pub primary: Operation,
    pub secondary: Option<Operation>,
    pub aliases: Vec<String>,
    pub keywords: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub command: Option<CommandDefinition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ActionRoute {
    Submit,
    Command,
    Calculator,
    Search { mode: SearchMode },
    Chooser { chooser: ChooserKind },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SearchMode {
    Find,
    Grep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChooserKind {
    Workspace,
    History,
    Exec,
}

struct BuiltinDescriptor {
    title: &'static str,
    description: &'static str,
    placeholder: &'static str,
    route: ActionRoute,
    input: ActionInput,
    attachments: AttachmentPolicy,
    fallback: Option<&'static str>,
    primary: (Verb, &'static str),
    secondary: Option<(Verb, &'static str)>,
    aliases: &'static [&'static str],
    preferred_alias: Option<&'static str>,
    extra_alias: Option<&'static str>,
    keywords: &'static [&'static str],
}

impl BuiltinDescriptor {
    fn action(self, builtin: BuiltinId, cfg: &Settings) -> Action {
        let id = ActionId::Builtin(builtin);
        Action {
            aliases: cfg.aliases(&id),
            id,
            kind: ActionKind::Builtin,
            icon: builtin.name(),
            title: self.title.into(),
            description: self.description.into(),
            placeholder: self.placeholder.into(),
            route: self.route,
            input: self.input,
            attachment_policy: self.attachments,
            fallback_label: self.fallback.map(str::to_owned),
            primary: Operation::new(self.primary.0, self.primary.1),
            secondary: self
                .secondary
                .map(|(verb, label)| Operation::new(verb, label)),
            keywords: words(self.keywords),
            command: None,
        }
    }
}

/// Compile once for each configuration. Provider names are presentation data
/// resolved when the user switches workspace. Never expose prompt templates.
#[derive(Debug, Clone)]
pub struct ActionRegistry {
    actions: Vec<Action>,
}

impl ActionRegistry {
    pub(crate) fn compile(cfg: &Settings, commands: &CommandRegistry) -> Self {
        use ActionInput::{Content, Optional};
        use Verb::*;
        let mut actions: Vec<_> = BuiltinId::ALL
            .iter()
            .map(|&id| id.descriptor().action(id, cfg))
            .collect();
        let mut custom = Vec::new();
        for command in commands.definitions() {
            use crate::commands::CommandKind;
            let Some(options) = cfg.commands.get(&command.id) else {
                continue;
            };
            let compiled = commands
                .get(&command.id)
                .expect("configured command definition");
            let id = ActionId::Custom(command.id.clone());
            let aliases = cfg.aliases(&id);
            let is_prompt = command.kind == CommandKind::Prompt;
            let simple = compiled.uses_prompt_text();
            let input = if simple {
                if compiled.requires_prompt_content() {
                    Content
                } else {
                    Optional
                }
            } else {
                ActionInput::Command
            };
            custom.push(Action {
                id,
                kind: if is_prompt {
                    ActionKind::Prompt
                } else {
                    ActionKind::Command
                },
                icon: match command.kind {
                    CommandKind::App => "app",
                    CommandKind::Script => "script",
                    CommandKind::Url => "url",
                    CommandKind::Prompt => "prompt",
                },
                title: command.title.clone(),
                description: command.description.clone().unwrap_or_default(),
                placeholder: options.placeholder.clone().unwrap_or_else(|| {
                    if simple {
                        "Enter text or attach a file…".into()
                    } else {
                        options.title.clone()
                    }
                }),
                route: ActionRoute::Command,
                input,
                attachment_policy: if command.accepts_files {
                    AttachmentPolicy::Any
                } else {
                    AttachmentPolicy::None
                },
                fallback_label: simple.then(|| command.title.clone()),
                primary: if simple {
                    Operation::new(Ask, "Ask")
                } else {
                    Operation::new(
                        RunCommand,
                        match (is_prompt, command.requires_review) {
                            (true, true) => "Review prompt",
                            (true, false) => "Ask",
                            (false, true) => "Review command",
                            (false, false) => "Run command",
                        },
                    )
                },
                secondary: is_prompt.then(|| {
                    let (verb, label) = builtins::CONTINUE_LATEST;
                    Operation::new(verb, label)
                }),
                aliases,
                keywords: command.keywords.clone(),
                command: Some(command),
            });
        }
        let reserved = custom
            .iter()
            .map(|action| action.id.name())
            .collect::<std::collections::HashSet<_>>();
        actions.retain_mut(|action| {
            let ActionId::Builtin(builtin) = &action.id else {
                unreachable!("only built-in actions have presentation overrides")
            };
            let options = cfg.actions.presentation.get(builtin);
            if let Some(options) = options {
                if !options.enabled {
                    return false;
                }
                if let Some(title) = &options.title {
                    action.title.clone_from(title);
                    if action.fallback_label.is_some() {
                        action.fallback_label = Some(title.clone());
                    }
                }
                if let Some(description) = &options.description {
                    action.description.clone_from(description);
                }
                if let Some(placeholder) = &options.placeholder {
                    action.placeholder.clone_from(placeholder);
                }
                if !options.keywords.is_empty() {
                    action.keywords.clone_from(&options.keywords);
                }
            }
            if options.and_then(|action| action.aliases.as_ref()).is_none() {
                action
                    .aliases
                    .retain(|alias| !reserved.contains(alias.as_str()));
            }
            true
        });
        actions.extend(custom);
        for &builtin in BuiltinId::ALL {
            let Some(alias) = builtin.descriptor().preferred_alias else {
                continue;
            };
            let id = ActionId::Builtin(builtin);
            if alias_available(&actions, &id, alias) {
                if let Some(target) = actions
                    .iter_mut()
                    .find(|a| a.id == id && a.aliases == id.default_aliases())
                {
                    target.aliases.insert(0, alias.into());
                }
            }
        }
        for &builtin in BuiltinId::ALL {
            let Some(alias) = builtin.descriptor().extra_alias else {
                continue;
            };
            let id = ActionId::Builtin(builtin);
            if cfg.aliases(&id) == id.default_aliases() && alias_available(&actions, &id, alias) {
                if let Some(target) = actions.iter_mut().find(|a| a.id == id) {
                    target.aliases.push(alias.into());
                }
            }
        }
        Self { actions }
    }

    pub fn get(&self, id: &ActionId) -> Option<&Action> {
        self.actions.iter().find(|a| &a.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Action> {
        self.actions.iter()
    }

    pub fn for_settings(cfg: &crate::settings::Configuration, provider: &str) -> Vec<Action> {
        let mut defaults = (**cfg).clone();
        for action in defaults.actions.presentation.values_mut() {
            action.enabled = true;
            action.aliases = None;
        }
        Self::compile(&defaults, &cfg.commands).for_provider(&defaults, provider)
    }

    pub fn for_provider(&self, cfg: &Settings, provider: &str) -> Vec<Action> {
        let mut actions = self.actions.clone();
        for action in &mut actions {
            if action.primary.verb == Verb::Ask || action.kind == ActionKind::Prompt {
                let agent = cfg
                    .commands
                    .get(action.id.name())
                    .and_then(|command| match &command.target {
                        crate::commands::CommandTarget::Prompt { agent, .. } => agent.as_deref(),
                        _ => None,
                    })
                    .filter(|_| action.kind == ActionKind::Prompt);
                action.primary.label = if action
                    .command
                    .as_ref()
                    .is_some_and(|command| command.requires_review)
                {
                    "Review prompt".into()
                } else {
                    format!("Ask {}", cfg.provider_title(agent.unwrap_or(provider)))
                };
                if agent.is_some() {
                    action.secondary = Some(Operation::new(
                        Verb::ContinueLatest,
                        "Start a new conversation",
                    ));
                }
                if action.id == ActionId::Ask {
                    let options = cfg.actions.presentation.get(&BuiltinId::Ask);
                    if options.and_then(|opts| opts.description.as_ref()).is_none() {
                        action.description.clone_from(&action.primary.label);
                    }
                    if options.and_then(|opts| opts.title.as_ref()).is_none() {
                        action.fallback_label = Some(action.primary.label.clone());
                    }
                }
            }
        }
        actions
    }
}

fn alias_available(actions: &[Action], id: &ActionId, alias: &str) -> bool {
    !actions.iter().any(|action| {
        (&action.id != id && action.id.name() == alias)
            || action
                .aliases
                .iter()
                .any(|value| value.eq_ignore_ascii_case(alias))
    })
}

fn words(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(default)]
pub struct Usage {
    pub uses: u64,
    pub last: u64,
}
pub type Ranking = BTreeMap<String, BTreeMap<String, Usage>>;

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Notice {
    pub id: u64,
    pub warning: bool,
    pub text: String,
}
#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    pub ms: f64,
    pub p95: f64,
    pub count: usize,
    pub frame_ms: f64,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct TaskRow {
    pub id: String,
    pub text: String,
    pub date: String,
    pub line: usize,
    pub recurring: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub size: u64,
    pub thumbnail: Option<String>,
    pub directory: bool,
}
