//! User-owned launch definitions. Compilation validates the syntax without I/O.
mod prompt;
mod template;
#[cfg(test)]
mod tests;

use crate::{document, settings::Settings};
use anyhow::{bail, ensure, Context, Result};
use prompt::PromptTemplate;
pub use prompt::{expand_template, ExpandedPrompt};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use template::{collect_fields, parse_arguments, UrlTemplate};

pub(crate) const MAX_COMMANDS: usize = 128;

/// Native discovery produces these definitions from explicitly opted-in folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredScript {
    pub id: String,
    pub script: PathBuf,
    pub source_version: String,
    pub command: CommandSettings,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct CommandSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "bindings", ts(optional, as = "Option<bool>"))]
    pub confirm: bool,
    pub title: String,
    pub description: Option<String>,
    #[cfg_attr(feature = "bindings", ts(optional = nullable))]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub fields: Vec<CommandField>,
    pub cwd: Option<String>,
    pub target: CommandTarget,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct CommandField {
    pub name: String,
    pub label: String,
    pub kind: CommandFieldKind,
    #[serde(default)]
    pub choices: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum CommandFieldKind {
    Text,
    Integer,
    Choice,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub enum CommandTarget {
    App {
        executable: PathBuf,
        #[serde(default)]
        args: Vec<String>,
    },
    Script {
        interpreter: PathBuf,
        script: PathBuf,
        #[serde(default)]
        args: Vec<String>,
        output: CommandOutput,
    },
    Url {
        url: String,
    },
    Prompt {
        template: String,
        agent: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum CommandOutput {
    Notice,
    Panel,
    Clipboard,
    Paste,
    Prompt,
    Note,
}

impl CommandOutput {
    pub fn requires_review(self) -> bool {
        matches!(
            self,
            Self::Clipboard | Self::Paste | Self::Prompt | Self::Note
        )
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum CommandKind {
    App,
    Script,
    Url,
    Prompt,
}

/// The launcher receives field names and labels before any exact target review.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandDefinition {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub keywords: Vec<String>,
    pub kind: CommandKind,
    pub fields: Vec<CommandField>,
    pub accepts_files: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "bindings", ts(optional, as = "Option<bool>"))]
    pub requires_review: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "bindings", ts(optional, as = "Option<bool>"))]
    pub needs_clipboard: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "bindings", ts(optional, as = "Option<bool>"))]
    pub needs_selection: bool,
}

/// Values captured by the host for an explicit review, never from the draft fields.
#[derive(Debug, Default)]
pub struct CommandData {
    pub clipboard: Option<String>,
    pub selection: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandDataNeeds {
    pub clipboard: bool,
    pub selection: bool,
}

impl CommandDataNeeds {
    pub fn needs_data(self) -> bool {
        self.clipboard || self.selection
    }

    fn bind(self, data: &CommandData, values: &mut BTreeMap<String, String>) -> Result<()> {
        for (needed, name, value) in [
            (self.clipboard, "clipboard", &data.clipboard),
            (self.selection, "selection", &data.selection),
        ] {
            if needed {
                let value = value
                    .as_ref()
                    .with_context(|| format!("Review text from {name}"))?;
                ensure!(
                    !value.trim().is_empty() && value.len() <= 65536 && !value.contains('\0'),
                    "Use up to 64 KiB of text from {name}"
                );
                values.insert(name.into(), value.clone());
            }
        }
        Ok(())
    }
}

pub enum CommandArguments<'a> {
    Fields(&'a BTreeMap<String, String>),
    Text {
        text: &'a str,
        has_attachments: bool,
    },
}

#[derive(Default)]
pub struct CommandRegistry(BTreeMap<String, CompiledCommand>);

impl CommandRegistry {
    pub(crate) fn compile(settings: &Settings) -> Result<Self> {
        let mut commands = BTreeMap::new();
        ensure!(
            settings.commands.len() <= MAX_COMMANDS,
            "Use at most {MAX_COMMANDS} configured commands"
        );
        for (id, command) in &settings.commands {
            ensure!(identifier(id), "Invalid configured command ID: {id}");
            if let CommandTarget::Prompt {
                agent: Some(agent), ..
            } = &command.target
            {
                settings
                    .provider(agent)
                    .with_context(|| format!("commands.{id}.target.agent"))?;
            }
            let compiled =
                CompiledCommand::compile(command).with_context(|| format!("commands.{id}"))?;
            if command.enabled {
                commands.insert(id.clone(), compiled);
            }
        }
        Ok(Self(commands))
    }

    pub fn get(&self, id: &str) -> Option<&CompiledCommand> {
        self.0.get(id)
    }

    pub fn definitions(&self) -> Vec<CommandDefinition> {
        self.0
            .iter()
            .map(|(id, command)| command.definition(id))
            .collect()
    }
}

#[derive(Debug)]
pub struct CompiledCommand {
    title: String,
    description: Option<String>,
    keywords: Vec<String>,
    fields: Vec<CommandField>,
    cwd: Option<CommandDirectory>,
    target: CompiledTarget,
    requires_review: bool,
    data_needs: CommandDataNeeds,
}

#[derive(Debug)]
enum CommandDirectory {
    Workspace,
    Fixed(PathBuf),
}

#[derive(Debug)]
enum CompiledTarget {
    App {
        executable: PathBuf,
        args: Vec<Argument>,
    },
    Script {
        interpreter: PathBuf,
        script: PathBuf,
        args: Vec<Argument>,
        output: CommandOutput,
    },
    Url(UrlTemplate),
    Prompt {
        template: PromptTemplate,
        agent: Option<String>,
    },
}

#[derive(Debug)]
enum Argument {
    Literal(String),
    Field(String),
    Workspace,
    Files,
    Clipboard,
    Selection,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExpandedCommand {
    App {
        executable: PathBuf,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        dynamic_arguments: bool,
    },
    Script {
        interpreter: PathBuf,
        script: PathBuf,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        output: CommandOutput,
    },
    Url(url::Url),
    Prompt(ExpandedPrompt),
}

impl CompiledCommand {
    pub fn compile(command: &CommandSettings) -> Result<Self> {
        checked_text(&command.title, 160, "title")?;
        if let Some(description) = &command.description {
            checked_text(description, 512, "description")?;
        }
        ensure!(command.aliases.len() <= 16, "Use at most 16 aliases");
        let mut aliases = BTreeSet::new();
        for alias in &command.aliases {
            checked_text(alias, 64, "alias")?;
            ensure!(
                !alias.contains(char::is_whitespace) && aliases.insert(alias.to_lowercase()),
                "aliases contains a spaced or repeated alias"
            );
        }
        ensure!(command.keywords.len() <= 32, "Use at most 32 keywords");
        for keyword in &command.keywords {
            checked_text(keyword, 128, "keyword")?;
        }
        let fields = validate_fields(&command.fields)?;
        let cwd = match command.cwd.as_deref() {
            None => None,
            Some("{workspace}") => Some(CommandDirectory::Workspace),
            Some(path) => {
                validate_local_path(Path::new(path)).context("cwd")?;
                Some(CommandDirectory::Fixed(path.into()))
            }
        };
        let used;
        let target = match &command.target {
            CommandTarget::App { executable, args } => {
                let args = parse_arguments(args, &fields).context("target.args")?;
                validate_app_arguments(executable, dynamic_arguments(&args))
                    .context("target.executable")?;
                used = collect_fields(&args);
                CompiledTarget::App {
                    executable: executable.clone(),
                    args,
                }
            }
            CommandTarget::Script {
                interpreter,
                script,
                args,
                output,
            } => {
                validate_script_paths(interpreter, script)
                    .context("target script and interpreter")?;
                let args = parse_arguments(args, &fields).context("target.args")?;
                used = collect_fields(&args);
                CompiledTarget::Script {
                    interpreter: interpreter.clone(),
                    script: script.clone(),
                    args,
                    output: *output,
                }
            }
            CommandTarget::Url { url } => {
                ensure!(cwd.is_none(), "URL commands do not use a working directory");
                let template = UrlTemplate::parse(url, &fields).context("target.url")?;
                used = template.fields();
                CompiledTarget::Url(template)
            }
            CommandTarget::Prompt { template, agent } => {
                ensure!(
                    cwd.is_none(),
                    "Prompt commands do not use a working directory"
                );
                let template =
                    PromptTemplate::parse(template, &fields).context("target.template")?;
                used = template.fields();
                CompiledTarget::Prompt {
                    template,
                    agent: agent.clone(),
                }
            }
        };
        for name in fields {
            ensure!(
                used.contains(&name),
                "Field {name} has no placeholder in the target"
            );
        }
        let data_needs = CommandDataNeeds {
            clipboard: used.contains("clipboard"),
            selection: used.contains("selection"),
        };
        Ok(Self {
            title: command.title.clone(),
            description: command.description.clone(),
            keywords: command.keywords.clone(),
            fields: command.fields.clone(),
            cwd,
            requires_review: command.confirm
                || data_needs.needs_data()
                || matches!(&target, CompiledTarget::Script { output, .. } if output.requires_review()),
            data_needs,
            target,
        })
    }

    pub fn definition(&self, id: &str) -> CommandDefinition {
        let (kind, args) = match &self.target {
            CompiledTarget::App { args, .. } => (CommandKind::App, args.as_slice()),
            CompiledTarget::Script { args, .. } => (CommandKind::Script, args.as_slice()),
            CompiledTarget::Url(_) => (CommandKind::Url, &[][..]),
            CompiledTarget::Prompt { .. } => (CommandKind::Prompt, &[][..]),
        };
        CommandDefinition {
            id: id.to_owned(),
            title: self.title.clone(),
            description: self.description.clone(),
            keywords: self.keywords.clone(),
            kind,
            fields: self.fields.clone(),
            accepts_files: kind == CommandKind::Prompt
                || args.iter().any(|arg| matches!(arg, Argument::Files)),
            requires_review: self.requires_review,
            needs_clipboard: self.data_needs.clipboard,
            needs_selection: self.data_needs.selection,
        }
    }

    pub fn uses_workspace(&self) -> bool {
        matches!(self.cwd, Some(CommandDirectory::Workspace))
            || match &self.target {
                CompiledTarget::App { args, .. } | CompiledTarget::Script { args, .. } => {
                    args.iter().any(|arg| matches!(arg, Argument::Workspace))
                }
                CompiledTarget::Url(_) | CompiledTarget::Prompt { .. } => false,
            }
    }

    pub fn is_prompt(&self) -> bool {
        matches!(self.target, CompiledTarget::Prompt { .. })
    }

    pub fn uses_prompt_text(&self) -> bool {
        self.is_prompt() && self.fields.is_empty()
    }

    pub fn requires_prompt_content(&self) -> bool {
        matches!(&self.target, CompiledTarget::Prompt { template, .. } if template.requires_content())
    }

    pub fn requires_review(&self) -> bool {
        self.requires_review
    }

    pub fn data_needs(&self) -> CommandDataNeeds {
        self.data_needs
    }

    pub fn expand_prompt(&self, input: &str, has_attachments: bool) -> Result<ExpandedPrompt> {
        let ExpandedCommand::Prompt(prompt) = self.bind(
            CommandArguments::Text {
                text: input,
                has_attachments,
            },
            Path::new(""),
            &[],
            &CommandData::default(),
        )?
        else {
            bail!("Choose an enabled prompt");
        };
        Ok(prompt)
    }

    pub fn expand(
        &self,
        fields: &BTreeMap<String, String>,
        workspace: &Path,
        files: &[PathBuf],
    ) -> Result<ExpandedCommand> {
        self.bind(
            CommandArguments::Fields(fields),
            workspace,
            files,
            &CommandData::default(),
        )
    }

    pub fn bind(
        &self,
        input: CommandArguments<'_>,
        workspace: &Path,
        files: &[PathBuf],
        data: &CommandData,
    ) -> Result<ExpandedCommand> {
        let (mut values, input_text) = match input {
            CommandArguments::Fields(fields) => (field_values(&self.fields, fields)?, ""),
            CommandArguments::Text {
                text,
                has_attachments,
            } => {
                ensure!(self.uses_prompt_text(), "This command uses named fields");
                ensure!(
                    !self.requires_prompt_content() || !text.trim().is_empty() || has_attachments,
                    "Enter some text first"
                );
                (BTreeMap::new(), text)
            }
        };
        self.data_needs.bind(data, &mut values)?;
        let cwd = self.cwd.as_ref().map(|cwd| match cwd {
            CommandDirectory::Workspace => workspace.to_owned(),
            CommandDirectory::Fixed(path) => path.clone(),
        });
        if let Some(cwd) = &cwd {
            validate_local_path(cwd).context("Working directory")?;
        }
        match &self.target {
            CompiledTarget::App { executable, args } => Ok(ExpandedCommand::App {
                executable: executable.clone(),
                args: expand_arguments(args, &values, workspace, files, true)?,
                cwd,
                dynamic_arguments: dynamic_arguments(args),
            }),
            CompiledTarget::Script {
                interpreter,
                script,
                args,
                output,
            } => Ok(ExpandedCommand::Script {
                interpreter: interpreter.clone(),
                script: script.clone(),
                args: expand_arguments(args, &values, workspace, files, false)?,
                cwd,
                output: *output,
            }),
            CompiledTarget::Url(template) => {
                ensure!(files.is_empty(), "This command does not accept files");
                Ok(ExpandedCommand::Url(template.expand(&values)?))
            }
            CompiledTarget::Prompt { template, agent } => {
                Ok(ExpandedCommand::Prompt(ExpandedPrompt {
                    text: template.expand(input_text, &values),
                    agent: agent.clone(),
                }))
            }
        }
    }
}

pub(crate) fn identifier(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn checked_text(value: &str, max: usize, label: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= max && !value.chars().any(hidden_control),
        "{label} must contain 1 to {max} bytes of visible text"
    );
    Ok(())
}

fn hidden_control(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn validate_fields(fields: &[CommandField]) -> Result<BTreeSet<String>> {
    ensure!(fields.len() <= 16, "Use at most 16 input fields");
    let mut names = BTreeSet::new();
    for field in fields {
        let name = &field.name;
        ensure!(
            identifier(name)
                && !matches!(
                    name.as_str(),
                    "files" | "workspace" | "clipboard" | "selection"
                )
                && names.insert(name.clone()),
            "Invalid, reserved or repeated field name: {name}"
        );
        checked_text(&field.label, 160, "field label")?;
        if field.kind == CommandFieldKind::Choice {
            ensure!(
                (1..=32).contains(&field.choices.len()),
                "Field {name} needs 1 to 32 choices"
            );
            let mut choices = BTreeSet::new();
            for choice in &field.choices {
                checked_text(choice, 256, "choice")?;
                ensure!(choices.insert(choice), "Field {name} repeats a choice");
            }
        } else {
            ensure!(
                field.choices.is_empty(),
                "Only choice fields can declare choices"
            );
        }
    }
    Ok(names)
}

fn field_values(
    declared: &[CommandField],
    received: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    ensure!(
        received.len() <= declared.len(),
        "Unexpected command fields"
    );
    let mut values = BTreeMap::new();
    for field in declared {
        let value = received
            .get(&field.name)
            .with_context(|| format!("Enter {}", field.label))?;
        checked_text(value, 2048, &field.label)?;
        let value = match field.kind {
            CommandFieldKind::Text => value.clone(),
            CommandFieldKind::Integer => value
                .parse::<i64>()
                .with_context(|| format!("{} must be a whole number", field.label))?
                .to_string(),
            CommandFieldKind::Choice => {
                ensure!(
                    field.choices.contains(value),
                    "Choose a value for {}",
                    field.label
                );
                value.clone()
            }
        };
        values.insert(field.name.clone(), value);
    }
    Ok(values)
}

fn expand_arguments(
    args: &[Argument],
    values: &BTreeMap<String, String>,
    workspace: &Path,
    files: &[PathBuf],
    app: bool,
) -> Result<Vec<String>> {
    ensure!(files.len() <= 32, "Use at most 32 files in one command");
    ensure!(
        files.is_empty() || args.iter().any(|arg| matches!(arg, Argument::Files)),
        "This command does not accept files"
    );
    let mut expanded = Vec::new();
    for arg in args {
        match arg {
            Argument::Literal(text) => expanded.push(text.clone()),
            Argument::Field(_) | Argument::Clipboard | Argument::Selection => {
                let name: &str = match arg {
                    Argument::Field(field) => field,
                    Argument::Clipboard => "clipboard",
                    Argument::Selection => "selection",
                    _ => unreachable!(),
                };
                let value = &values[name];
                // Protect programs that parse Windows switches and response files.
                if app {
                    ensure!(
                        !value.trim_start().starts_with(['-', '/', '@']),
                        "Field {name} cannot start with -, / or @ for an app command"
                    );
                }
                expanded.push(value.clone());
            }
            Argument::Workspace => expanded.push(path_argument(workspace)?),
            Argument::Files => {
                for path in files {
                    expanded.push(path_argument(path)?);
                }
            }
        }
    }
    Ok(expanded)
}

fn data_placeholder(name: &str) -> bool {
    matches!(name, "clipboard" | "selection")
}

fn dynamic_arguments(args: &[Argument]) -> bool {
    args.iter().any(|arg| !matches!(arg, Argument::Literal(_)))
}

fn path_argument(path: &Path) -> Result<String> {
    validate_local_path(path)?;
    Ok(path.to_str().context("Path must be UTF-8")?.to_owned())
}

pub fn validate_local_path(path: &Path) -> Result<()> {
    let text = path.to_str().context("Path must be UTF-8")?;
    checked_text(text, 4096, "Path")?;
    ensure!(path.is_absolute(), "Choose an absolute local path");
    ensure!(!text.contains('|'), "Invalid local path");
    document::check_syntax(path).context("Invalid local path")
}

pub fn validate_app_path(path: &Path) -> Result<()> {
    validate_local_path(path)?;
    ensure!(
        extension_is(path, &["exe"]),
        "Choose a Windows .exe application"
    );
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        !matches!(
            name.as_str(),
            "command"
                | "sh"
                | "bash"
                | "zsh"
                | "fish"
                | "dash"
                | "ash"
                | "ksh"
                | "tcsh"
                | "csh"
                | "busybox"
                | "wsl"
                | "wslhost"
                | "wslconfig"
                | "lxrun"
                | "wscript"
                | "cscript"
                | "mshta"
                | "rundll32"
                | "regsvr32"
                | "wmic"
                | "runas"
                | "forfiles"
                | "msiexec"
                | "conhost"
                | "schtasks"
                | "py"
                | "pyw"
                | "node"
                | "nodejs"
                | "java"
                | "javaw"
                | "php"
                | "perl"
                | "ruby"
                | "lua"
                | "luajit"
                | "r"
                | "rscript"
        ) && !name.starts_with("python"),
        "This interpreter or indirect process launcher cannot be registered as an app"
    );
    Ok(())
}

pub fn validate_app_arguments(path: &Path, dynamic: bool) -> Result<()> {
    validate_app_path(path)?;
    let name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let fixed_only = matches!(
        name.to_ascii_lowercase().as_str(),
        "cmd"
            | "powershell"
            | "powershell_ise"
            | "pwsh"
            | "wt"
            | "windowsterminal"
            | "explorer"
            | "git"
            | "uv"
            | "uvx"
            | "go"
            | "dotnet"
            | "bun"
            | "deno"
            | "npm"
            | "npx"
            | "pip"
    );
    ensure!(
        !fixed_only || !dynamic,
        "Use fixed arguments with {name}, or use a fixed script to receive dynamic input"
    );
    Ok(())
}

/// Return the fixed interpreter flags. The absolute script is the next argument.
pub fn validate_script_paths(interpreter: &Path, script: &Path) -> Result<&'static [&'static str]> {
    validate_local_path(interpreter)?;
    validate_local_path(script)?;
    let name = interpreter
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("python.exe") && extension_is(script, &["py"]) {
        return Ok(&["-I", "-X", "utf8"]);
    }
    if name.eq_ignore_ascii_case("node.exe") && extension_is(script, &["js", "mjs", "cjs"]) {
        return Ok(&[]);
    }
    if name.eq_ignore_ascii_case("bun.exe")
        && extension_is(script, &["js", "mjs", "cjs", "ts", "mts", "cts"])
    {
        return Ok(&["run"]);
    }
    if name.eq_ignore_ascii_case("deno.exe")
        && extension_is(script, &["js", "mjs", "cjs", "ts", "mts", "cts"])
    {
        return Ok(&["run", "--no-prompt"]);
    }
    if ["powershell.exe", "pwsh.exe"]
        .iter()
        .any(|shell| name.eq_ignore_ascii_case(shell))
        && extension_is(script, &["ps1"])
    {
        return Ok(&["-NoLogo", "-NoProfile", "-NonInteractive", "-File"]);
    }
    bail!("Choose a matching interpreter and script: Python (.py), Node (.js, .mjs, .cjs), Bun or Deno (JavaScript or TypeScript), or PowerShell (.ps1)")
}

pub fn validate_script_interpreter(path: &Path) -> Result<()> {
    validate_local_path(path)?;
    let allowed = [
        "python.exe",
        "node.exe",
        "bun.exe",
        "deno.exe",
        "powershell.exe",
        "pwsh.exe",
    ];
    ensure!(
        path.file_name().is_some_and(|name| allowed
            .iter()
            .any(|allowed| name.eq_ignore_ascii_case(allowed))),
        "Choose an absolute path to a supported script interpreter"
    );
    Ok(())
}

fn extension_is(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| allowed.iter().any(|value| ext.eq_ignore_ascii_case(value)))
}
