use crate::{
    chat::Chats,
    shell::{self, LauncherSession, Runtime},
    storage::{now_ms, Files, Persisted},
};
use anyhow::{ensure, Context, Result};
pub use order_app::workspace::Choice;
use order_app::workspace::{self, Registration, Resolver, WorkspaceId};
use order_core::settings::Settings;
use std::path::{Path, PathBuf};
use tauri::{
    menu::{MenuItem, Submenu},
    AppHandle, Emitter, Manager,
};
use tauri_plugin_dialog::DialogExt;

fn resolver<'a>(cfg: &'a Settings, state: &'a Persisted, home: Option<&'a Path>) -> Resolver<'a> {
    Resolver {
        config: cfg,
        added: &state.added_workspaces,
        identities: &state.workspace_identities,
        models: &state.model_preferences,
        home,
    }
}

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn choices(cfg: &Settings, state: &Persisted) -> Vec<Choice> {
    resolver(cfg, state, home().as_deref()).choices()
}

pub fn selected(cfg: &Settings, state: &Persisted) -> Choice {
    resolver(cfg, state, home().as_deref()).selected(state.selected_workspace)
}

pub fn matching(
    cfg: &Settings,
    state: &Persisted,
    id: Option<WorkspaceId>,
    name: &str,
    path: &Path,
) -> Option<Choice> {
    resolver(cfg, state, home().as_deref()).matching(id, name, path)
}

pub fn for_agent(
    cfg: &Settings,
    state: &Persisted,
    workspace: &Choice,
    agent: &str,
) -> Result<Choice> {
    resolver(cfg, state, home().as_deref()).for_agent(workspace, agent)
}

#[tauri::command]
pub fn workspace_list(app: AppHandle) -> Vec<Choice> {
    app.state::<Runtime>().read(|cfg, state, _| {
        let mut list = choices(cfg, state);
        list.sort_by_key(|w| {
            std::cmp::Reverse(state.recent_workspaces.get(&w.id).copied().unwrap_or(0))
        });
        list
    })
}
pub struct WorkspaceMenu(pub Submenu<tauri::Wry>);
pub fn refresh_menu(app: &AppHandle) -> Result<()> {
    let Some(menu) = app.try_state::<WorkspaceMenu>() else {
        return Ok(());
    };
    for m in menu.0.items()? {
        menu.0.remove(&m)?;
    }
    let selected = shell::catalog(app).workspace_id;
    for w in workspace_list(app.clone()) {
        let prefix = if selected == w.id { "✓ " } else { "" };
        menu.0.append(&MenuItem::with_id(
            app,
            format!("ws:{}", w.id),
            format!("{prefix}{}", w.name.replace('&', "&&")),
            true,
            None::<&str>,
        )?)?;
    }
    Ok(())
}
fn changed(app: &AppHandle) -> Result<()> {
    app.emit_to("launcher", "order-catalog", shell::catalog(app))?;
    refresh_menu(app)
}

#[derive(Clone, Copy)]
struct PickerOrigin {
    epoch: u64,
    revision: u64,
}

impl PickerOrigin {
    fn new(epoch: u64, workspace_revision: &str) -> Result<Self> {
        Ok(Self {
            epoch,
            revision: workspace_revision
                .parse()
                .context("Invalid workspace revision")?,
        })
    }

    fn check(self, state: &Persisted, session: &LauncherSession) -> Result<()> {
        ensure!(
            session.active(self.epoch),
            "This picker is no longer active"
        );
        ensure!(
            state.workspace_revision == self.revision,
            "Workspace or settings changed. Reopen the picker."
        );
        Ok(())
    }
}

fn workspace_choice(
    app: &AppHandle,
    id: Option<WorkspaceId>,
    name: Option<&str>,
    origin: Option<PickerOrigin>,
) -> Result<Choice> {
    app.state::<Runtime>().read(|cfg, state, launcher| {
        if let Some(origin) = origin {
            origin.check(state, launcher)?;
        }
        let mut choices = choices(cfg, state)
            .into_iter()
            .filter(|w| id.map_or_else(|| Some(w.name.as_str()) == name, |id| w.id == id));
        let choice = choices
            .next()
            .context("Workspace changed. Reopen the picker.")?;
        ensure!(
            choices.next().is_none(),
            "Workspace changed. Reopen the picker."
        );
        Ok(choice)
    })
}

#[tauri::command]
pub async fn select_workspace(
    app: AppHandle,
    id: Option<WorkspaceId>,
    name: Option<String>,
    epoch: u64,
    workspace_revision: String,
) -> Result<(), String> {
    let origin = PickerOrigin::new(epoch, &workspace_revision).map_err(|e| e.to_string())?;
    let choice =
        workspace_choice(&app, id, name.as_deref(), Some(origin)).map_err(|e| e.to_string())?;
    choose_workspace(&app, choice, Some(origin))
        .await
        .map_err(|e| e.to_string())
}

pub async fn select_tray_workspace(app: &AppHandle, id: &str) -> Result<()> {
    let choice = workspace_choice(app, Some(id.parse()?), None, None)?;
    choose_workspace(app, choice, None).await
}

/// The directory check can wait on a sleeping network drive: it runs off the
/// UI thread, so the tray menu and windows stay responsive.
async fn choose_workspace(
    app: &AppHandle,
    choice: Choice,
    origin: Option<PickerOrigin>,
) -> Result<()> {
    let Choice { id, path, .. } = choice;
    let probe = path.clone();
    let exists = tauri::async_runtime::spawn_blocking(move || probe.is_dir()).await?;
    ensure!(
        exists,
        "Workspace directory is unavailable: {}",
        path.display()
    );
    app.state::<Runtime>()
        .persist(&app.state::<Files>(), |cfg, state, launcher| {
            if let Some(origin) = origin {
                origin.check(state, launcher)?;
            }
            ensure!(
                choices(cfg, state)
                    .iter()
                    .any(|w| w.id == id && w.path == path),
                "Workspace changed. Reopen the picker."
            );
            let previous_revision = state.workspace_revision;
            record_selection(state, id);
            if state.workspace_revision != previous_revision {
                launcher.search.clear();
            }
            Ok(())
        })?;
    changed(app)
}

fn record_selection(state: &mut Persisted, id: WorkspaceId) {
    if state.selected_workspace != Some(id) {
        state.workspace_revision += 1;
    }
    state.selected_workspace = Some(id);
    state.recent_workspaces.insert(id, now_ms());
}

#[tauri::command]
pub async fn add_workspace(
    app: AppHandle,
    epoch: u64,
    workspace_revision: String,
) -> Result<Option<String>, String> {
    async {
        let origin = PickerOrigin::new(epoch, &workspace_revision)?;
        app.state::<Runtime>()
            .read(|_, state, launcher| origin.check(state, launcher))?;
        let window = shell::window(&app, "launcher");
        let owner = app.clone();
        let path = tauri::async_runtime::spawn_blocking(move || {
            owner
                .dialog()
                .file()
                .set_parent(&window)
                .set_title("Add workspace")
                .blocking_pick_folder()
        })
        .await?;
        let Some(path) = path else { return Ok(None) };
        let path = path.into_path()?;
        let owner = app.clone();
        let name =
            tauri::async_runtime::spawn_blocking(move || register_folder(&owner, path, origin))
                .await??;
        changed(&app)?;
        Ok(Some(name))
    }
    .await
    .map_err(|e: anyhow::Error| e.to_string())
}
/// Runs on a worker thread. Resolving paths can wait on a network drive, so
/// it happens before the settings and state locks are taken.
fn register_folder(app: &AppHandle, path: PathBuf, origin: PickerOrigin) -> Result<String> {
    let runtime = app.state::<Runtime>();
    let entries = runtime.read(|cfg, state, launcher| {
        origin.check(state, launcher)?;
        Ok::<_, anyhow::Error>(choices(cfg, state))
    })?;
    let resolved = workspace::resolve_folder(&path, entries)?;
    let home = home();
    runtime.persist(&app.state::<Files>(), |cfg, state, launcher| {
        origin.check(state, launcher)?;
        let previous_revision = state.workspace_revision;
        let id = match workspace::register_folder(resolved, &choices(cfg, state)) {
            Registration::Existing(id) => id,
            Registration::New(folder) => {
                let name = folder.name.clone();
                state.added_workspaces.push(folder);
                let Persisted {
                    workspace_identities,
                    added_workspaces,
                    ..
                } = &mut *state;
                workspace_identities.update(cfg, added_workspaces, home.as_deref());
                state.workspace_revision += 1;
                choices(cfg, state)
                    .into_iter()
                    .find(|w| w.name == name)
                    .context("Workspace was not added")?
                    .id
            }
        };
        record_selection(state, id);
        if state.workspace_revision != previous_revision {
            launcher.search.clear();
        }
        Ok(selected(cfg, state).name)
    })
}

fn context(
    app: &AppHandle,
    origin: Option<PickerOrigin>,
) -> Result<(Choice, std::sync::Arc<dyn order_agent::AgentAdapter>)> {
    let (cfg, w) = app.state::<Runtime>().read(|cfg, state, launcher| {
        if let Some(origin) = origin {
            origin.check(state, launcher)?;
        }
        Ok::<_, anyhow::Error>((cfg.clone(), selected(cfg, state)))
    })?;
    let adapter = app.state::<Chats>().adapter(&cfg, &w.agent)?;
    Ok((w, adapter))
}
#[tauri::command]
pub async fn list_models(
    app: AppHandle,
    workspace_id: Option<WorkspaceId>,
    workspace: Option<String>,
) -> Result<Vec<order_agent::ModelChoice>, String> {
    let (w, agent) = context(&app, None).map_err(|e| e.to_string())?;
    if !workspace_id.map_or_else(|| workspace.as_deref() == Some(&w.name), |id| id == w.id) {
        return Err("Workspace changed. Reopen the model picker.".into());
    }
    agent.models(&w.path).await.map_err(|e| format!("{e:#}"))
}
#[tauri::command]
pub async fn select_model(
    app: AppHandle,
    workspace_id: Option<WorkspaceId>,
    workspace: Option<String>,
    model: Option<String>,
    epoch: u64,
    workspace_revision: String,
) -> Result<(), String> {
    let origin = PickerOrigin::new(epoch, &workspace_revision).map_err(|e| e.to_string())?;
    let (w, agent) = context(&app, Some(origin)).map_err(|e| e.to_string())?;
    if !workspace_id.map_or_else(|| workspace.as_deref() == Some(&w.name), |id| id == w.id) {
        return Err("Workspace changed".into());
    }
    if let Some(id) = &model {
        if !agent
            .models(&w.path)
            .await
            .map_err(|e| e.to_string())?
            .iter()
            .any(|m| &m.id == id)
        {
            return Err("Model is no longer available".into());
        }
    }
    app.state::<Runtime>()
        .persist(&app.state::<Files>(), |cfg, st, launcher| {
            origin.check(st, launcher)?;
            let current = selected(cfg, st);
            ensure!(
                current.id == w.id && current.path == w.path && current.agent == w.agent,
                "Workspace changed"
            );
            if let Some(id) = model {
                st.model_preferences
                    .entry(w.id)
                    .or_default()
                    .insert(w.agent, id);
            } else if let Some(models) = st.model_preferences.get_mut(&w.id) {
                models.remove(&w.agent);
                if models.is_empty() {
                    st.model_preferences.remove(&w.id);
                }
            }
            st.workspace_revision += 1;
            launcher.search.clear();
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    app.emit_to("launcher", "order-catalog", shell::catalog(&app))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_origin_rejects_a_new_revision_with_the_same_workspace_name() {
        let session = LauncherSession::visible_for_test(9);
        let mut state = Persisted {
            workspace_revision: 7,
            ..Default::default()
        };
        let origin = PickerOrigin::new(9, "7").unwrap();
        assert!(origin.check(&state, &session).is_ok());

        state.workspace_revision += 1;
        assert!(origin.check(&state, &session).is_err());
        assert!(PickerOrigin::new(9, "8")
            .unwrap()
            .check(&state, &session)
            .is_ok());
    }

    #[test]
    fn picker_origin_requires_the_current_visible_launcher() {
        let state = Persisted::default();
        let mut session = LauncherSession::visible_for_test(9);
        let origin = PickerOrigin::new(9, "0").unwrap();
        assert!(origin.check(&state, &session).is_ok());

        session.start_capture(9).unwrap();
        assert!(origin.check(&state, &session).is_err());
        session.finish_capture();
        session.dismiss();
        assert!(origin.check(&state, &session).is_err());
        session.show(None);
        assert!(origin.check(&state, &session).is_err());
    }
}
