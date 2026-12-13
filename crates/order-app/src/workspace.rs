mod identity;
use identity::Location;
pub use identity::{Identities, Models, WorkspaceId};

use crate::chat::Policy;
use crate::settings::wire::serialize_permission;
use anyhow::{ensure, Context, Result};
use order_core::settings::{PermissionPolicy, Settings, Workspace};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(
    feature = "bindings",
    derive(ts_rs::TS),
    ts(rename = "WorkspaceChoice")
)]
pub struct Choice {
    pub id: WorkspaceId,
    pub name: String,
    pub path: PathBuf,
    pub model: Option<String>,
    pub agent: String,
    #[serde(serialize_with = "serialize_permission")]
    pub permission: PermissionPolicy,
}

pub struct Resolver<'a> {
    pub config: &'a Settings,
    pub added: &'a [Workspace],
    pub identities: &'a Identities,
    pub models: &'a Models,
    pub home: Option<&'a Path>,
}

fn location(w: &Workspace, home: Option<&Path>) -> Location {
    let use_home = w.path == Path::new("~");
    Location {
        name: w.name.clone(),
        path: home.filter(|_| use_home).unwrap_or(&w.path).to_owned(),
        home: use_home,
    }
}

fn entries(
    config: &Settings,
    added: &[Workspace],
    home: Option<&Path>,
) -> Vec<(Location, Workspace)> {
    let mut configured = config.workspaces.clone();
    if configured.is_empty() {
        configured.push(workspace("home".into(), "~".into()));
    }
    let mut entries: Vec<_> = configured
        .into_iter()
        .map(|w| (location(&w, home), w))
        .collect();
    for w in added {
        let location = location(w, home);
        if !entries.iter().any(|(existing, _)| {
            existing.name.eq_ignore_ascii_case(&location.name)
                && same_path(&existing.path, &location.path)
        }) {
            entries.push((location, workspace(w.name.clone(), w.path.clone())));
        }
    }
    entries
}

impl Identities {
    pub fn update(&mut self, config: &Settings, added: &[Workspace], home: Option<&Path>) -> bool {
        self.reconcile(
            entries(config, added, home)
                .into_iter()
                .map(|(location, _)| location)
                .collect(),
        )
    }

    pub fn matches_saved(
        &self,
        choice: &Choice,
        id: Option<WorkspaceId>,
        name: &str,
        cwd: &Path,
    ) -> bool {
        same_path(&choice.path, cwd)
            && id.or_else(|| self.alias_id(name, cwd)).map_or_else(
                || choice.name.eq_ignore_ascii_case(name),
                |id| choice.id == id,
            )
    }
}

impl Resolver<'_> {
    pub fn choices(&self) -> Vec<Choice> {
        let cfg = self.config;
        entries(cfg, self.added, self.home)
            .into_iter()
            .map(|(location, w)| {
                let id = self.identities.id(&location);
                let agent = w.agent.unwrap_or_else(|| cfg.default_agent().into());
                let agent_defaults = cfg.agents.get(&agent).expect("validated workspace agent");
                let model = self
                    .models
                    .get(&id)
                    .and_then(|models| models.get(&agent))
                    .cloned()
                    .or(w.model)
                    .or_else(|| Some(agent_defaults.model.clone()))
                    .filter(|m| !m.is_empty());
                Choice {
                    id,
                    name: w.name,
                    path: location.path,
                    agent,
                    model,
                    permission: w.permission.unwrap_or(agent_defaults.permission),
                }
            })
            .collect()
    }

    pub fn selected(&self, id: Option<WorkspaceId>) -> Choice {
        let mut choices = self.choices().into_iter();
        let first = choices.next().expect("a home or configured workspace");
        if Some(first.id) == id {
            return first;
        }
        choices.find(|entry| Some(entry.id) == id).unwrap_or(first)
    }

    pub fn matching(&self, id: Option<WorkspaceId>, name: &str, path: &Path) -> Option<Choice> {
        self.choices()
            .into_iter()
            .find(|w| self.identities.matches_saved(w, id, name, path))
    }

    pub fn for_agent(&self, workspace: &Choice, agent: &str) -> Result<Choice> {
        let defaults = self
            .config
            .agents
            .get(agent)
            .with_context(|| format!("Agent '{agent}' is no longer configured"))?;
        if workspace.agent == agent {
            return Ok(workspace.clone());
        }
        let model = self
            .models
            .get(&workspace.id)
            .and_then(|models| models.get(agent))
            .cloned()
            .or_else(|| Some(defaults.model.clone()))
            .filter(|m| !m.is_empty());
        let configured = self
            .config
            .workspaces
            .iter()
            .find(|entry| {
                entry.name.eq_ignore_ascii_case(&workspace.name)
                    && same_path(&location(entry, self.home).path, &workspace.path)
            })
            .and_then(|entry| entry.permission)
            .filter(|p| *p != PermissionPolicy::AllowAll)
            .unwrap_or(defaults.permission);
        Ok(Choice {
            id: workspace.id,
            name: workspace.name.clone(),
            path: workspace.path.clone(),
            agent: agent.into(),
            model,
            permission: Policy::new(defaults.permission, configured).current(),
        })
    }
}

fn workspace(name: String, path: PathBuf) -> Workspace {
    Workspace {
        name,
        path,
        agent: None,
        model: None,
        permission: None,
    }
}

/// Match existing Windows paths even when their stored spelling differs.
/// This comparison is for workspace identity, never for path containment.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        dunce::simplified(p)
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

pub struct ResolvedFolder {
    path: PathBuf,
    known: Vec<(Choice, PathBuf)>,
}

pub enum Registration {
    Existing(WorkspaceId),
    New(Workspace),
}

/// Capture the on-disk identities of potential duplicates without holding
/// settings or persisted-state locks. These checks can wait on a drive.
pub fn resolve_folder(path: &Path, entries: Vec<Choice>) -> Result<ResolvedFolder> {
    let path = dunce::canonicalize(path)?;
    ensure!(path.is_dir(), "Choose a directory");
    let known = entries
        .into_iter()
        .filter_map(|w| {
            let resolved = dunce::canonicalize(&w.path).ok()?;
            Some((w, resolved))
        })
        .collect();
    Ok(ResolvedFolder { path, known })
}

/// Reuse a directory probe only while its original workspace and path agree.
pub fn register_folder(resolved: ResolvedFolder, entries: &[Choice]) -> Registration {
    let ResolvedFolder { path, known } = resolved;
    for current in entries {
        if same_path(&current.path, &path)
            || known.iter().any(|(old, canonical)| {
                current.id == old.id
                    && same_path(&current.path, &old.path)
                    && same_path(canonical, &path)
            })
        {
            return Registration::Existing(current.id);
        }
    }
    let base = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let mut name = base.clone();
    let mut n = 2;
    while entries.iter().any(|w| w.name.eq_ignore_ascii_case(&name)) {
        name = format!("{base} ({n})");
        n += 1;
    }
    Registration::New(workspace(name, path))
}
