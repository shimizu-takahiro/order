//! Desktop settings orchestration. The coordinator serializes GUI commits and
//! watcher reloads. File parsing and replacement stay off the UI thread.
mod disk;
pub(crate) mod scripts;

use crate::{
    shell::{self, on_ui, Runtime},
    storage::Files,
};
use anyhow::{ensure, Context, Result};
use order_app::{
    commands::{self, CommandInput, CommandReview, CommandTestDraft},
    settings::{DiscoveredCommand, SettingsSnapshot, SettingsTestDraft, WireSettings},
};
use order_core::{
    catalog::ActionId,
    commands::CommandSettings,
    settings::{edit, Configuration, Settings},
};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, process::Command, sync::Arc};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Mutex;

pub const LABEL: &str = "settings";
pub const CLOSE_REQUESTED: &str = "order-settings-close";

pub fn initial_revision(app: &AppHandle, revision: String) {
    let editor = app.state::<Editor>();
    let config = app.state::<Runtime>().config();
    if let Ok(mut observed) = editor.observed.try_lock() {
        *observed = Some(Observation {
            revision,
            problem: None,
            candidate: Some(config),
        });
    };
}

#[derive(Default)]
pub struct Editor {
    observed: Mutex<Option<Observation>>,
    opening: std::sync::Mutex<()>,
}

#[derive(Clone)]
struct Observation {
    revision: String,
    problem: Option<String>,
    candidate: Option<Arc<Configuration>>,
}

fn check_window(window: &WebviewWindow) -> Result<(), String> {
    (window.label() == LABEL)
        .then_some(())
        .ok_or_else(|| "Only the settings window can edit configuration".into())
}

fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

pub async fn open(app: AppHandle) -> Result<()> {
    // WebView2 creation can deadlock when called by a synchronous tray event
    // handler. Build on a blocking worker while the UI loop remains available.
    tauri::async_runtime::spawn_blocking(move || -> Result<()> {
        let editor = app.state::<Editor>();
        let _opening = editor.opening.lock().unwrap();
        let window = match app.get_webview_window(LABEL) {
            Some(window) => window,
            None => {
                let created = WebviewWindowBuilder::new(
                    &app,
                    LABEL,
                    WebviewUrl::App("settings.html".into()),
                )
                .title("Order Settings")
                .inner_size(1060.0, 760.0)
                .min_inner_size(600.0, 520.0)
                .center()
                .visible(false)
                .disable_drag_drop_handler()
                .browser_accelerator_keys(false)
                .build()
                .context("Create Order Settings window")?;
                shell::native(&created).set_window_theme();
                created
            }
        };
        window.show().context("Show Order Settings")?;
        if window.is_minimized()? {
            window.unminimize()?;
        }
        window.set_always_on_top(true)?;
        if let Err(error) = window.set_focus() {
            let _ = window.set_always_on_top(false);
            return Err(error).context("Focus Order Settings");
        }
        Ok(())
    })
    .await?
}

#[tauri::command]
pub async fn open_settings(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if window.label() != "launcher" {
        return Err("Open settings from the launcher or tray".into());
    }
    open(app).await.map_err(message)
}

pub fn open_from_tray(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = open(app.clone()).await {
            let _ = on_ui(&app, move |app| shell::notice(app, message(error), true)).await;
        }
    });
}

#[tauri::command]
pub async fn settings_close(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    check_window(&window)?;
    on_ui(&app, move |app| {
        let owned_focus = shell::native(&window).foreground();
        // The settings UI handles unsaved changes for both in-page and
        // title-bar close. Destroy skips the title-bar CloseRequested event.
        window.destroy()?;
        if owned_focus {
            let epoch = app
                .state::<Runtime>()
                .read(|_, _, launcher| launcher.epoch());
            shell::refocus_after_drop(app, epoch);
        }
        Ok::<_, tauri::Error>(())
    })
    .await
    .map_err(message)?
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn settings_open_config(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    check_window(&window)?;
    let path = app.state::<Files>().config.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<()> {
        let windows = std::env::var_os("SystemRoot").context("Windows directory unavailable")?;
        Command::new(std::path::PathBuf::from(windows).join("System32/notepad.exe"))
            .arg(path)
            .spawn()
            .context("Open config.toml in Notepad")?;
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(message)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickerKind {
    Workspace,
    Vault,
    Editor,
    CommandExecutable,
    CommandInterpreter,
    CommandScript,
    CommandDirectory,
}

#[tauri::command]
pub async fn settings_pick_path(
    app: AppHandle,
    window: WebviewWindow,
    kind: PickerKind,
) -> Result<Option<String>, String> {
    check_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>> {
        let picker = app.dialog().file().set_parent(&window);
        let selected = match kind {
            PickerKind::Workspace => picker
                .set_title("Choose a workspace folder")
                .blocking_pick_folder(),
            PickerKind::Vault => picker
                .set_title("Choose your notes or vault folder")
                .blocking_pick_folder(),
            PickerKind::Editor => picker
                .set_title("Choose Code.exe")
                .add_filter("Visual Studio Code", &["exe"])
                .blocking_pick_file(),
            PickerKind::CommandExecutable => picker
                .set_title("Choose an application")
                .add_filter("Executable", &["exe"])
                .blocking_pick_file(),
            PickerKind::CommandInterpreter => picker
                .set_title("Choose Python, Node.js, Bun, Deno, or PowerShell")
                .add_filter("Interpreter", &["exe"])
                .blocking_pick_file(),
            PickerKind::CommandScript => picker
                .set_title("Choose a local script")
                .add_filter(
                    "Scripts",
                    &["js", "mjs", "cjs", "ts", "mts", "cts", "py", "ps1"],
                )
                .blocking_pick_file(),
            PickerKind::CommandDirectory => picker
                .set_title("Choose a working directory")
                .blocking_pick_folder(),
        };
        selected
            .map(|path| {
                path.into_path()?
                    .into_os_string()
                    .into_string()
                    .map_err(|_| {
                        anyhow::anyhow!("The selected path cannot be represented as UTF-8")
                    })
            })
            .transpose()
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(message)
}

pub fn queue_reload(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        reload(&app, false).await;
    });
}

/// An explicit reload completes only after the new settings and their
/// permission policies are active, or after the warning has been reported.
pub async fn reload(app: &AppHandle, retry: bool) {
    let editor = app.state::<Editor>();
    let mut observed = editor.observed.lock().await;
    let result = refresh(app, &mut observed, retry, true)
        .await
        .and_then(|result| {
            if retry {
                let config = app.state::<Runtime>().config();
                scripts::watch(app, &config.script_folders)?;
            }
            Ok(result)
        });
    if let Err(error) = result {
        let _ = on_ui(app, move |app| {
            shell::set_warning(app, Some(message(error)))
        })
        .await;
    }
}

async fn refresh(
    app: &AppHandle,
    observed: &mut Option<Observation>,
    retry: bool,
    notify: bool,
) -> Result<Observation> {
    let path = app.state::<Files>().config.clone();
    let (revision, config) =
        tauri::async_runtime::spawn_blocking(move || match disk::read(&path) {
            Ok(source) => (
                edit::revision(&source),
                edit::candidate(&source)
                    .and_then(scripts::load)
                    .map(Arc::new),
            ),
            Err(error) => (String::new(), Err(error)),
        })
        .await?;

    if let Some(previous) = observed.as_ref().filter(|entry| {
        !revision.is_empty()
            && entry.revision == revision
            && (!retry || entry.problem.is_none())
            && match (&entry.candidate, &config) {
                (Some(previous), Ok(current)) => previous.same_runtime_settings(current),
                (None, Err(_)) => true,
                _ => false,
            }
    }) {
        if retry && notify {
            on_ui(app, shell::retry_shortcut_cleanup).await?;
        }
        return Ok(previous.clone());
    }

    let (candidate, problem) = match config {
        Ok(config) => {
            let selected = config.clone();
            let applied = on_ui(app, move |app| shell::apply_settings(app, selected)).await?;
            (Some(config), applied.err().map(message))
        }
        Err(error) => (None, Some(message(error))),
    };
    let next = Observation {
        revision,
        problem,
        candidate,
    };
    if observed.as_ref().is_none_or(|previous| {
        previous.revision != next.revision
            || previous.problem != next.problem
            || match (&previous.candidate, &next.candidate) {
                (Some(a), Some(b)) => !a.same_runtime_settings(b),
                (None, None) => false,
                _ => true,
            }
    }) {
        if let Some(problem) = next.problem.clone() {
            on_ui(app, move |app| shell::set_warning(app, Some(problem))).await?;
        }
        if notify {
            let _ = app.emit_to(LABEL, "order-settings-changed", ());
        }
    }
    *observed = Some(next.clone());
    Ok(next)
}

fn snapshot(app: &AppHandle, observation: Observation) -> SettingsSnapshot {
    let writable = observation.candidate.is_some();
    let (config, workspace) = app.state::<Runtime>().read(|config, state, _| {
        let config = observation.candidate.unwrap_or_else(|| config.clone());
        let workspace = crate::workspaces::selected(&config, state);
        (config, workspace)
    });
    SettingsSnapshot {
        revision: observation.revision,
        writable,
        settings: WireSettings::from(&**config),
        builtin_agents: order_core::providers::builtin_agents()
            .map(|(id, title)| (id.to_owned(), title.to_owned()))
            .collect(),
        actions: order_core::catalog::ActionRegistry::for_settings(&config, &workspace.agent),
        path: app.state::<Files>().config.to_string_lossy().into_owned(),
        problem: observation.problem,
        discovered_commands: config
            .discovered_scripts()
            .iter()
            .filter_map(DiscoveredCommand::from_script)
            .collect(),
        discovery_warnings: config.discovery_warnings().to_vec(),
    }
}

#[tauri::command]
pub async fn settings_load(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<SettingsSnapshot, String> {
    check_window(&window)?;
    let editor = app.state::<Editor>();
    let mut observed = editor.observed.lock().await;
    let current = refresh(&app, &mut observed, true, false)
        .await
        .map_err(message)?;
    Ok(snapshot(&app, current))
}

/// The editor sends a complete typed snapshot. Reject accidental partial
/// objects before Serde's TOML defaults can reset omitted fields.
fn complete_edit(value: Value) -> Result<Settings> {
    fn complete(template: &Value, received: &Value) -> bool {
        match (template, received) {
            (Value::Object(template), Value::Object(received)) => {
                template.iter().all(|(key, value)| {
                    received
                        .get(key)
                        .is_some_and(|entry| complete(value, entry))
                })
            }
            (Value::Array(template), Value::Array(received)) => {
                template.len() == received.len()
                    && template
                        .iter()
                        .zip(received)
                        .all(|(left, right)| complete(left, right))
            }
            (Value::Object(_) | Value::Array(_), _) => false,
            _ => true,
        }
    }

    let wire = serde_json::from_value::<WireSettings>(value.clone())
        .context("Read settings from the editor")?;
    let wanted = Settings::from(wire);
    ensure!(
        complete(&serde_json::to_value(WireSettings::from(&wanted))?, &value),
        "Settings are incomplete. Reopen Settings and try again."
    );
    Ok(wanted)
}

#[tauri::command]
pub async fn settings_save(
    app: AppHandle,
    window: WebviewWindow,
    revision: String,
    settings: Value,
) -> Result<SettingsSnapshot, String> {
    check_window(&window)?;
    // Finishing the transaction is independent of the caller's webview.
    tauri::async_runtime::spawn(
        async move { save(&app, revision, settings).await.map_err(message) },
    )
    .await
    .map_err(|error| error.to_string())?
}

async fn save(app: &AppHandle, expected: String, wanted: Value) -> Result<SettingsSnapshot> {
    let editor = app.state::<Editor>();
    let mut observed = editor.observed.lock().await;
    let base = observed
        .as_ref()
        .context("Open Settings before saving a configuration")?;
    ensure!(
        base.revision == expected,
        "config.toml changed on disk. Reload before saving."
    );
    ensure!(
        base.candidate.is_some(),
        "Fix the configuration error in config.toml before saving"
    );
    let path = app.state::<Files>().config.clone();
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        disk::Prepared::new(path, &expected, complete_edit(wanted)?)
    })
    .await??;
    let revision = prepared.revision.clone();
    let config = prepared.config.clone();
    let hotkeys = config.hotkeys.clone();

    let staged = on_ui(app, move |app| {
        crate::shortcuts::Staged::stage(app, &hotkeys)
    })
    .await??;
    let committed = tauri::async_runtime::spawn_blocking(move || prepared.commit()).await;
    if let Err(error) = committed
        .map_err(anyhow::Error::from)
        .and_then(|result| result)
    {
        if let Err(rollback) = on_ui(app, move |app| staged.rollback(app)).await? {
            return Err(error.context(format!("Restore previous shortcuts: {rollback:#}")));
        }
        return Err(error);
    }
    let applied = config.clone();
    on_ui(app, move |app| {
        staged.select(app);
        shell::publish_settings(app, applied);
    })
    .await?;
    let current = Observation {
        revision,
        problem: None,
        candidate: Some(config),
    };
    *observed = Some(current.clone());
    Ok(snapshot(app, current))
}

#[tauri::command]
pub async fn settings_test_prompt(
    app: AppHandle,
    window: WebviewWindow,
    revision: String,
    id: String,
    input: String,
) -> Result<(), String> {
    check_window(&window)?;
    test_prompt(&app, revision, id, input)
        .await
        .map_err(message)
}

async fn test_prompt(app: &AppHandle, revision: String, id: String, input: String) -> Result<()> {
    let editor = app.state::<Editor>();
    let mut observed = editor.observed.lock().await;
    let current = refresh(app, &mut observed, false, true).await?;
    ensure!(
        current.revision == revision,
        "config.toml changed on disk. Reload the saved command before testing."
    );
    ensure!(
        current.problem.is_none(),
        "Fix the configuration error before testing"
    );
    on_ui(app, move |app| {
        let runtime = app.state::<Runtime>();
        let cfg = runtime.config();
        let action = ActionId::Custom(id);
        let sample = CommandInput {
            text: Some(input.clone()),
            ..CommandInput::default()
        };
        let invocation = commands::Invocation::configured(&cfg, action.name(), &sample, false)?;
        ensure!(
            invocation.command().uses_prompt_text(),
            "Save an enabled free-text prompt before testing"
        );
        let commands::CommandPlan::Prompt(prompt) = invocation.bind_sample(Path::new(""))? else {
            anyhow::bail!("Save an enabled free-text prompt before testing");
        };
        runtime.read(|_, _, launcher| {
            ensure!(launcher.is_ready(), "The launcher is still starting");
            ensure!(
                !launcher.capturing() && !launcher.submission_in_flight(),
                "Finish the launcher action before testing a prompt"
            );
            Ok(())
        })?;
        shell::summon_chat(app);
        let (epoch, workspace_revision) = mark_command_test(&runtime, &action);
        app.emit_to(
            "launcher",
            "order-settings-test",
            SettingsTestDraft {
                epoch,
                action,
                input,
                expanded: prompt.text,
                workspace_revision,
            },
        )?;
        Ok(())
    })
    .await?
}

#[tauri::command]
pub async fn settings_preview_command(
    app: AppHandle,
    window: WebviewWindow,
    command: CommandSettings,
    fields: BTreeMap<String, String>,
) -> Result<CommandReview, String> {
    check_window(&window)?;
    let (config, workspace) = app
        .state::<Runtime>()
        .read(|config, state, _| (config.clone(), crate::workspaces::selected(config, state)));
    tauri::async_runtime::spawn_blocking(move || {
        commands::sample(
            &config,
            &command,
            &fields,
            &workspace.path,
            &workspace.agent,
        )
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(message)
}

#[tauri::command]
pub async fn settings_test_command(
    app: AppHandle,
    window: WebviewWindow,
    revision: String,
    id: String,
    input: CommandInput,
) -> Result<(), String> {
    check_window(&window)?;
    test_command(&app, revision, id, input)
        .await
        .map_err(message)
}

async fn test_command(
    app: &AppHandle,
    revision: String,
    id: String,
    input: CommandInput,
) -> Result<()> {
    ensure!(
        input.attachment_ids.is_empty(),
        "Attach files in the launcher before reviewing"
    );
    let editor = app.state::<Editor>();
    let mut observed = editor.observed.lock().await;
    let current = refresh(app, &mut observed, true, true).await?;
    ensure!(
        current.revision == revision,
        "config.toml changed on disk. Reload the saved command before testing."
    );
    ensure!(
        current.problem.is_none(),
        "Fix the configuration error before testing"
    );
    let (config, workspace, workspace_revision) =
        app.state::<Runtime>().read(|config, state, _| {
            (
                config.clone(),
                crate::workspaces::selected(config, state),
                state.workspace_revision,
            )
        });
    tauri::async_runtime::spawn_blocking({
        let config = config.clone();
        let id = id.clone();
        let input = input.clone();
        move || {
            commands::Invocation::configured(&config, &id, &input, false)?
                .bind_sample(&workspace.path)
        }
    })
    .await??;
    on_ui(app, move |app| {
        let runtime = app.state::<Runtime>();
        runtime.read(|active, state, launcher| {
            ensure!(
                Arc::ptr_eq(active, &config) && state.workspace_revision == workspace_revision,
                "Workspace or settings changed. Test the command again."
            );
            ensure!(launcher.is_ready(), "The launcher is still starting");
            ensure!(
                !launcher.capturing() && !launcher.submission_in_flight(),
                "Finish the launcher action before testing a command"
            );
            Ok(())
        })?;
        shell::summon_chat(app);
        let action = ActionId::Custom(id);
        let (epoch, workspace_revision) = mark_command_test(&runtime, &action);
        app.emit_to(
            "launcher",
            "order-settings-test-command",
            CommandTestDraft {
                epoch,
                workspace_revision,
                action,
                input,
            },
        )?;
        Ok(())
    })
    .await?
}

fn mark_command_test(runtime: &Runtime, action: &ActionId) -> (u64, String) {
    runtime.update(|_, state, launcher| {
        let epoch = launcher.epoch();
        launcher.command_test = Some((epoch, action.clone()));
        (epoch, state.workspace_revision.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_camel_case_ipc_without_changing_toml() {
        let source = concat!(
            "# Launcher preferences\r\n",
            "[launcher]\r\n",
            "monitor = 'active-window'\r\n",
            "hide_on_blur = 'when-empty'\r\n",
            "draft_keep_seconds = 90 # Keep drafts for a minute and a half\r\n",
            "\r\n",
            "[appearance]\r\n",
            "backdrop = 'acrylic-accent'\r\n",
            "[popup]\r\n",
            "corner = 'top-left'\r\n",
            "auto_hide_seconds = 15\r\n",
            "[agents.codex]\r\n",
            "permission = 'deny-requests'\r\n",
            "[[workspaces]]\r\n",
            "name = 'Home'\r\n",
            "path = '~'\r\n",
            "permission = 'allow-all'\r\n",
        );
        let stored = Settings::parse(source).unwrap();
        let wire = serde_json::to_value(WireSettings::from(&stored)).unwrap();

        let launcher = &wire["launcher"];
        assert_eq!(launcher["monitor"], "activeWindow");
        assert_eq!(launcher["hideOnBlur"], "whenEmpty");
        assert_eq!(launcher["draftKeepSeconds"], 90);
        assert!(launcher.get("hide_on_blur").is_none());
        assert_eq!(wire["appearance"]["backdrop"], "acrylicAccent");
        assert_eq!(wire["popup"]["corner"], "topLeft");
        assert_eq!(wire["popup"]["autoHideSeconds"], 15);
        assert_eq!(wire["agents"]["codex"]["permission"], "denyRequests");
        assert_eq!(wire["workspaces"][0]["permission"], "allowAll");

        let wanted = complete_edit(wire).unwrap();
        assert_eq!(wanted, stored);
        let (rendered, _) = edit::apply(source, wanted).unwrap();
        assert_eq!(rendered.as_bytes(), source.as_bytes());
    }

    #[test]
    fn a_partial_editor_snapshot_cannot_reset_an_explicit_permission() {
        let settings = Settings::parse("[agents.codex]\npermission='deny-requests'").unwrap();
        let full = serde_json::to_value(WireSettings::from(&settings)).unwrap();
        assert_eq!(complete_edit(full.clone()).unwrap(), settings);
        let mut incomplete = full;
        incomplete["agents"]["codex"]
            .as_object_mut()
            .unwrap()
            .remove("permission");
        assert!(complete_edit(incomplete).is_err());
    }
}
