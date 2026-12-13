//! Bind a configured command to a typed execution plan.
use anyhow::{ensure, Context, Result};
use order_core::{
    catalog::ActionId,
    commands::{
        validate_app_arguments, validate_local_path, validate_script_paths, CommandArguments,
        CommandData, CommandOutput, CommandSettings, CompiledCommand, ExpandedCommand,
        ExpandedPrompt,
    },
    settings::Configuration,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};
use url::Url;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandInput {
    pub fields: BTreeMap<String, String>,
    pub attachment_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandRequest {
    pub epoch: u64,
    pub workspace_revision: String,
    pub action: ActionId,
    #[serde(default)]
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub continue_latest: Option<bool>,
    #[serde(flatten)]
    pub input: CommandInput,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CommandReview {
    App {
        target: String,
        args: Vec<String>,
        cwd: String,
    },
    Script {
        target: String,
        script: String,
        args: Vec<String>,
        cwd: String,
        output: CommandOutput,
        #[serde(rename = "deliveryTarget")]
        delivery_target: Option<String>,
    },
    Url {
        target: String,
    },
    Prompt {
        target: String,
        text: String,
        agent: String,
    },
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandConfirmation {
    pub confirmation_id: String,
    pub preview: CommandReview,
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandAccepted {
    pub run_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CommandRunState {
    Running,
    Exited,
    TimedOut,
    Cancelled,
    Failed,
    Launched,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandRun {
    pub run_id: String,
    pub title: String,
    pub state: CommandRunState,
    pub output: String,
    pub stderr: String,
    pub truncated: bool,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub destination: Option<CommandOutput>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct CommandActivity {
    pub revision: u64,
    pub run: CommandRun,
}

#[derive(Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct CommandActivitySnapshot {
    pub revision: u64,
    pub runs: Vec<CommandRun>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandTestDraft {
    pub epoch: u64,
    pub workspace_revision: String,
    pub action: ActionId,
    pub input: CommandInput,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CommandPlan {
    App {
        executable: PathBuf,
        args: Vec<String>,
        cwd: PathBuf,
    },
    Script {
        interpreter: PathBuf,
        script: PathBuf,
        // Includes the fixed interpreter options and the absolute script path.
        args: Vec<String>,
        cwd: PathBuf,
        output: CommandOutput,
    },
    Url(Url),
    Prompt(PromptPlan),
}

#[derive(Debug, PartialEq, Eq)]
pub struct PromptPlan {
    pub text: String,
    pub agent: Option<String>,
    pub follow: bool,
}

impl PromptPlan {
    pub fn new(text: String, agent: Option<String>, continue_latest: bool) -> Self {
        let follow = continue_latest && agent.is_none();
        Self {
            text,
            agent,
            follow,
        }
    }
}

pub struct Invocation<'a> {
    command: &'a CompiledCommand,
    input: &'a CommandInput,
    continue_latest: bool,
}

impl<'a> Invocation<'a> {
    pub fn configured(
        config: &'a Configuration,
        id: &str,
        input: &'a CommandInput,
        continue_latest: bool,
    ) -> Result<Self> {
        let command = config
            .commands
            .get(id)
            .context("Choose an enabled command")?;
        Self::new(command, input, continue_latest)
    }

    fn new(
        command: &'a CompiledCommand,
        input: &'a CommandInput,
        continue_latest: bool,
    ) -> Result<Self> {
        ensure!(
            command.is_prompt() || !continue_latest,
            "Only prompts can continue a conversation"
        );
        ensure!(
            input.attachment_ids.len() <= 32
                && input.attachment_ids.iter().collect::<HashSet<_>>().len()
                    == input.attachment_ids.len(),
            "Review up to 32 distinct attachments"
        );
        Ok(Self {
            command,
            input,
            continue_latest,
        })
    }

    pub fn command(&self) -> &CompiledCommand {
        self.command
    }

    pub fn requires_review(&self) -> bool {
        self.command.requires_review()
            || (!self.command.is_prompt() && !self.input.attachment_ids.is_empty())
    }

    pub fn bind(
        self,
        workspace: &Path,
        files: &[PathBuf],
        data: &CommandData,
    ) -> Result<CommandPlan> {
        let arguments = if self.command.uses_prompt_text() {
            ensure!(self.input.fields.is_empty(), "Unexpected command fields");
            CommandArguments::Text {
                text: self.input.text.as_deref().unwrap_or_default(),
                has_attachments: !self.input.attachment_ids.is_empty(),
            }
        } else {
            ensure!(
                self.input.text.as_deref().is_none_or(str::is_empty),
                "Use the command's named fields"
            );
            CommandArguments::Fields(&self.input.fields)
        };
        ensure!(
            self.command.is_prompt() || files.len() == self.input.attachment_ids.len(),
            "Review the command attachments"
        );
        let paths = files
            .iter()
            .map(|path| resolve(path, false))
            .collect::<Result<Vec<_>>>()?;
        let workspace = if self.command.uses_workspace() {
            resolve(workspace, true).context("Resolve the active workspace")?
        } else {
            workspace.to_owned()
        };
        resolve_plan(
            self.command.bind(arguments, &workspace, &paths, data)?,
            self.continue_latest,
        )
    }

    /// Settings checks a draft without reading private text from Windows.
    pub fn bind_sample(self, workspace: &Path) -> Result<CommandPlan> {
        let needs = self.command.data_needs();
        let data = CommandData {
            clipboard: needs.clipboard.then(|| "[Clipboard text]".into()),
            selection: needs.selection.then(|| "[Selected text]".into()),
        };
        self.bind(workspace, &[], &data)
    }
}

pub fn plan(
    config: &Configuration,
    id: &str,
    input: &CommandInput,
    workspace: &Path,
    files: &[PathBuf],
) -> Result<CommandPlan> {
    Invocation::configured(config, id, input, false)?.bind(
        workspace,
        files,
        &CommandData::default(),
    )
}

/// Resolve an unsaved definition using the same binding as launcher review.
pub fn sample(
    config: &Configuration,
    settings: &CommandSettings,
    fields: &BTreeMap<String, String>,
    workspace: &Path,
    agent: &str,
) -> Result<CommandReview> {
    let command = CompiledCommand::compile(settings)?;
    let mut input = CommandInput {
        fields: fields.clone(),
        ..CommandInput::default()
    };
    if command.uses_prompt_text() {
        ensure!(
            fields.is_empty() || (fields.len() == 1 && fields.contains_key("text")),
            "Unexpected command fields"
        );
        input.text = input.fields.remove("text");
    }
    Invocation::new(&command, &input, false)?
        .bind_sample(workspace)?
        .describe(agent, None, |id| Ok(config.provider_title(id).to_owned()))
}

pub fn resolve(path: &Path, directory: bool) -> Result<PathBuf> {
    validate_local_path(path)?;
    let resolved =
        dunce::canonicalize(path).with_context(|| format!("Resolve {}", path.display()))?;
    validate_local_path(&resolved)?;
    ensure!(
        if directory {
            resolved.is_dir()
        } else {
            resolved.is_file()
        },
        "Expected a {} at {}",
        if directory { "directory" } else { "file" },
        resolved.display()
    );
    Ok(resolved)
}

fn working_directory(cwd: Option<PathBuf>, target: &Path) -> Result<PathBuf> {
    let cwd = cwd
        .or_else(|| target.parent().map(Path::to_path_buf))
        .context("Choose a working directory")?;
    resolve(&cwd, true).context("Resolve working directory")
}

fn resolve_plan(command: ExpandedCommand, continue_latest: bool) -> Result<CommandPlan> {
    Ok(match command {
        ExpandedCommand::App {
            executable,
            args,
            cwd,
            dynamic_arguments,
        } => {
            let executable = resolve(&executable, false).context("Resolve executable")?;
            validate_app_arguments(&executable, dynamic_arguments)?;
            check_command_line(&executable, &args)?;
            let cwd = working_directory(cwd, &executable)?;
            CommandPlan::App {
                executable,
                args,
                cwd,
            }
        }
        ExpandedCommand::Script {
            interpreter,
            script,
            args,
            cwd,
            output,
        } => {
            let interpreter = resolve(&interpreter, false).context("Resolve interpreter")?;
            let script = resolve(&script, false).context("Resolve script")?;
            let flags = validate_script_paths(&interpreter, &script)?;
            let cwd = working_directory(cwd, &script)?;
            let argv = flags
                .iter()
                .map(|flag| (*flag).to_owned())
                .chain(std::iter::once(path_text(&script)?))
                .chain(args)
                .collect::<Vec<_>>();
            check_command_line(&interpreter, &argv)?;
            CommandPlan::Script {
                interpreter,
                script,
                args: argv,
                cwd,
                output,
            }
        }
        ExpandedCommand::Url(url) => CommandPlan::Url(url),
        ExpandedCommand::Prompt(ExpandedPrompt { text, agent }) => {
            CommandPlan::Prompt(PromptPlan::new(text, agent, continue_latest))
        }
    })
}

fn path_text(path: &Path) -> Result<String> {
    Ok(path.to_str().context("Path must be UTF-8")?.to_owned())
}

fn check_command_line(program: &Path, args: &[String]) -> Result<()> {
    // Bound the worst-case UTF-16 length after Windows argv quoting. Each
    // backslash or quote can double and a quoted argument needs a separator.
    let units = path_text(program)?.encode_utf16().count() * 2
        + 4
        + args
            .iter()
            .map(|arg| arg.encode_utf16().count() * 2 + 3)
            .sum::<usize>();
    ensure!(units < 32_767, "The expanded command line is too long");
    Ok(())
}

impl CommandPlan {
    pub fn review(
        &self,
        config: &Configuration,
        default_agent: &str,
        delivery_target: Option<String>,
    ) -> Result<CommandReview> {
        self.describe(default_agent, delivery_target, |agent| {
            config.provider(agent)?;
            Ok(config.provider_title(agent).to_owned())
        })
    }

    fn describe(
        &self,
        default_agent: &str,
        delivery_target: Option<String>,
        provider_title: impl FnOnce(&str) -> Result<String>,
    ) -> Result<CommandReview> {
        Ok(match self {
            Self::App {
                executable,
                args,
                cwd,
            } => CommandReview::App {
                target: path_text(executable)?,
                args: args.clone(),
                cwd: path_text(cwd)?,
            },
            Self::Script {
                interpreter,
                script,
                args,
                cwd,
                output,
            } => CommandReview::Script {
                target: path_text(interpreter)?,
                script: path_text(script)?,
                args: args.clone(),
                cwd: path_text(cwd)?,
                output: *output,
                delivery_target,
            },
            Self::Url(url) => CommandReview::Url {
                target: url.as_str().to_owned(),
            },
            Self::Prompt(prompt) => {
                let agent = prompt.agent.as_deref().unwrap_or(default_agent);
                CommandReview::Prompt {
                    target: provider_title(agent)?,
                    text: prompt.text.clone(),
                    agent: agent.to_owned(),
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::submission::Submission;
    use order_core::settings::Settings;

    #[test]
    fn preview_and_live_script_plan_share_exact_discrete_argv() {
        let temp = tempfile::tempdir().unwrap();
        let directory = dunce::canonicalize(temp.path()).unwrap();
        let interpreter = directory.join("python.exe");
        let script = directory.join("task script.py");
        std::fs::write(&interpreter, []).unwrap();
        std::fs::write(&script, []).unwrap();
        let source = format!("[commands.task]\ntitle = 'Task'\nenabled = true\n[commands.task.target]\nkind = 'script'\ninterpreter = '{}'\nscript = '{}'\nargs = ['{{workspace}}', '--literal']\noutput = 'panel'", interpreter.display(), script.display());
        let settings = Settings::parse(&source).unwrap();
        let config = Settings::compile(&source).unwrap();
        let input = CommandInput::default();
        let sample = sample(
            &config,
            &settings.commands["task"],
            &input.fields,
            &directory,
            "codex",
        )
        .unwrap();
        let plan = plan(&config, "task", &input, &directory, &[]).unwrap();
        let review = plan.review(&config, "codex", None).unwrap();
        assert_eq!(sample, review);
        let CommandReview::Script {
            cwd, target, args, ..
        } = review
        else {
            panic!("expected script review");
        };
        assert_eq!(cwd, directory.to_str().unwrap());
        assert_eq!(target, interpreter.to_str().unwrap());
        assert_eq!(
            args,
            [
                "-I",
                "-X",
                "utf8",
                script.to_str().unwrap(),
                directory.to_str().unwrap(),
                "--literal"
            ]
        );
        std::fs::remove_file(script).unwrap();
        assert!(super::plan(&config, "task", &input, &directory, &[]).is_err());
    }

    #[test]
    fn generic_submission_cannot_launch_either_command_action() {
        for kind in ["exec", "command", "runCommand"] {
            let wire = serde_json::json!({ "submissionId": "test", "filter": "", "action": { "kind": kind } });
            assert!(serde_json::from_value::<Submission>(wire).is_err());
        }
        let wire = serde_json::json!({
            "submissionId": "test",
            "filter": "",
            "action": { "kind": "ask", "id": { "custom": "link" },
                "content": { "text": "https://example.org/", "attachments": [] }, "continueLatest": false }
        });
        assert!(serde_json::from_value::<Submission>(wire).is_err());
    }

    #[test]
    fn launcher_wire_request_keeps_fields_and_attachments_at_top_level() {
        let request: CommandRequest = serde_json::from_value(serde_json::json!({
            "epoch": 42,
            "workspaceRevision": "revision",
            "action": {"custom": "link"},
            "fields": { "query": "日本語" },
            "attachmentIds": ["fixture-file"],
        }))
        .unwrap();
        assert_eq!(request.input.fields["query"], "日本語");
        assert_eq!(request.input.attachment_ids, ["fixture-file"]);
        assert_eq!(request.action, ActionId::Custom("link".into()));
    }
    #[test]
    fn named_prompt_review_and_plan_share_literal_expansion() {
        let settings = Settings::compile(
            r#"
[commands.translate]
enabled = true
title = "Translate"
fields = [
    { name = "text", label = "Text", kind = "text" },
    { name = "language", label = "Language", kind = "choice", choices = ["日本語", "English"] },
    { name = "item_count", label = "Count", kind = "integer" }
]
[commands.translate.target]
kind = "prompt"
template = 'Translate {text} to {language} ({item_count}). Repeat: {text}'
agent = "gemini"
"#,
        )
        .unwrap();
        let fields = BTreeMap::from([
            ("text".into(), "Bonjour {language}".into()),
            ("language".into(), "日本語".into()),
            ("item_count".into(), "+002".into()),
        ]);
        let input = CommandInput {
            fields: fields.clone(),
            attachment_ids: vec!["capture".into()],
            ..CommandInput::default()
        };
        let review = sample(
            &settings,
            &(*settings).commands["translate"],
            &fields,
            Path::new("."),
            "codex",
        )
        .unwrap();
        let CommandReview::Prompt { agent, text, .. } = &review else {
            panic!("expected prompt review");
        };
        assert_eq!(agent, "gemini");
        assert_eq!(
            text,
            "Translate Bonjour {language} to 日本語 (2). Repeat: Bonjour {language}"
        );
        let invocation = Invocation::configured(&settings, "translate", &input, true).unwrap();
        assert!(!invocation.requires_review());
        let planned = invocation
            .bind(Path::new("."), &[], &CommandData::default())
            .unwrap();
        assert!(matches!(&planned, CommandPlan::Prompt(prompt) if !prompt.follow));
        assert_eq!(planned.review(&settings, "codex", None).unwrap(), review);
        let mut invalid = input;
        invalid.fields.insert("language".into(), "French".into());
        assert!(plan(&settings, "translate", &invalid, Path::new("."), &[]).is_err());
    }

    #[test]
    fn settings_sample_can_expand_prompt_for_an_unsaved_agent() {
        let config = Configuration::default();
        let settings: CommandSettings = serde_json::from_value(serde_json::json!({
            "title": "Translate",
            "target": { "kind": "prompt", "template": "Translate {text}", "agent": "fixture-acp" }
        }))
        .unwrap();
        let fields = BTreeMap::from([("text".into(), "Bonjour".into())]);
        let review = sample(&config, &settings, &fields, Path::new("."), "codex").unwrap();
        assert_eq!(
            review,
            CommandReview::Prompt {
                target: "fixture-acp".into(),
                agent: "fixture-acp".into(),
                text: "Translate Bonjour".into(),
            }
        );
        let plan = CommandPlan::Prompt(PromptPlan::new(
            "Translate Bonjour".into(),
            Some("fixture-acp".into()),
            false,
        ));
        assert!(plan.review(&config, "codex", None).is_err());
    }

    #[test]
    fn powershell_receives_captured_data_as_one_argument_after_the_fixed_file() {
        let temp = tempfile::tempdir().unwrap();
        let directory = dunce::canonicalize(temp.path()).unwrap();
        let interpreter = directory.join("powershell.exe");
        let script = directory.join("test script.ps1");
        std::fs::write(&interpreter, []).unwrap();
        std::fs::write(&script, []).unwrap();
        let config = Settings::compile(&format!(
            "[commands.sample]\nenabled = true\ntitle = 'Sample'\n[commands.sample.target]\nkind = 'script'\ninterpreter = '{}'\nscript = '{}'\nargs = ['{{clipboard}}']\noutput = 'notice'",
            interpreter.display(), script.display()
        )).unwrap();
        let input = CommandInput::default();
        let invocation = Invocation::configured(&config, "sample", &input, false).unwrap();
        assert!(invocation.requires_review());
        assert!(invocation.command().data_needs().clipboard);
        let data = CommandData {
            clipboard: Some("Japanese: 日本語 & \"quoted\"\nline two".into()),
            selection: None,
        };
        let plan = invocation.bind(&directory, &[], &data).unwrap();
        let CommandPlan::Script { args, .. } = plan else {
            panic!("expected script plan");
        };
        assert_eq!(
            &args[..4],
            &["-NoLogo", "-NoProfile", "-NonInteractive", "-File"]
        );
        assert_eq!(args[4], script.to_str().unwrap());
        assert_eq!(args.get(5..).unwrap(), &[data.clipboard.unwrap()]);
    }

    #[test]
    fn free_text_prompt_binds_runtime_data_literally_without_exposing_unused_review_fields() {
        let config = Settings::compile(concat!(
            "[commands.detail]\nenabled = true\ntitle = 'Detail'\n",
            "[commands.detail.target]\nkind = 'prompt'\ntemplate = '{text}: {selection}'\n",
        ))
        .unwrap();
        let input = CommandInput {
            text: Some("Review {clipboard}".into()),
            ..CommandInput::default()
        };
        let invocation = Invocation::configured(&config, "detail", &input, true).unwrap();
        assert!(invocation.requires_review());
        let data = CommandData {
            selection: Some("notes {text}".into()),
            ..CommandData::default()
        };
        let plan = invocation.bind(Path::new(""), &[], &data).unwrap();
        assert!(matches!(&plan, CommandPlan::Prompt(prompt) if prompt.follow));
        let review = serde_json::to_value(plan.review(&config, "codex", None).unwrap()).unwrap();
        assert_eq!(review.as_object().unwrap().len(), 4);
        assert_eq!(review["kind"], "prompt");
        assert_eq!(review["text"], "Review {clipboard}: notes {text}");
    }
}
