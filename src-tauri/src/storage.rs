use anyhow::{Context, Result};
use chrono::{Local, NaiveDate};
use order_app::workspace::{Identities, Models, WorkspaceId};
use order_core::catalog::Ranking;
use order_core::settings::{Configuration, Settings, DEFAULT_CONFIG};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) mod backup;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub struct Files {
    pub config: PathBuf,
    pub registry: PathBuf,
    pub transactions: PathBuf,
    pub threads: PathBuf,
    state: PathBuf,
    pub log: Sender<Value>,
    saves: Sender<Save>,
}
enum Save {
    State(u64, Arc<Persisted>),
    Flush(Sender<()>),
}

fn write_state(destination: &Path, requests: Receiver<Save>, save_error: impl Fn(String)) {
    let mut newest = None;
    for request in requests {
        match request {
            Save::State(sequence, snapshot) => {
                if newest.is_some_and(|newest| sequence <= newest) {
                    continue;
                }
                newest = Some(sequence);
                if let Err(error) = snapshot.write(destination) {
                    save_error(format!("Save state.json: {error:#}"));
                }
            }
            Save::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

impl Files {
    pub fn open(save_error: impl Fn(String) + Send + 'static) -> Result<Self> {
        let dir = |name: &str| -> Result<PathBuf> {
            Ok(
                PathBuf::from(std::env::var_os(name).with_context(|| format!("Missing {name}"))?)
                    .join("Order"),
            )
        };
        let roaming = dir("APPDATA")?;
        let local = dir("LOCALAPPDATA")?;
        fs::create_dir_all(&roaming)?;
        fs::create_dir_all(&local)?;
        let config = roaming.join("config.toml");
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&config)
        {
            Ok(mut f) => {
                f.write_all(DEFAULT_CONFIG.as_bytes())?;
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => (),
            Err(err) => return Err(err.into()),
        }
        let logs = local.join("logs");
        fs::create_dir_all(&logs)?;
        let (log, rows) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            let mut day = None;
            let mut writer = None;
            for mut row in rows {
                let today = Local::now().date_naive();
                if day != Some(today) || writer.is_none() {
                    if let Ok(files) = fs::read_dir(&logs) {
                        for f in files.flatten() {
                            let name = f.file_name();
                            let Some(date) = name
                                .to_str()
                                .and_then(|s| s.strip_prefix("shell-"))
                                .and_then(|s| s.strip_suffix(".jsonl"))
                                .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                            else {
                                continue;
                            };
                            if (today - date).num_days() >= 7 {
                                let _ = fs::remove_file(f.path());
                            }
                        }
                    }
                    writer = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(logs.join(format!("shell-{today}.jsonl")))
                        .ok();
                    day = Some(today);
                }
                row["timestamp_ms"] = now_ms().into();
                row["pid"] = std::process::id().into();
                if let Some(f) = writer.as_mut() {
                    let _ = writeln!(f, "{row}");
                }
            }
        });
        let state = local.join("state.json");
        let (saves, requests) = mpsc::channel();
        let destination = state.clone();
        std::thread::spawn(move || write_state(&destination, requests, save_error));
        Ok(Self {
            registry: roaming.parent().unwrap().join("obsidian/obsidian.json"),
            transactions: local.join("vault-transactions"),
            threads: local.join("threads"),
            config,
            state,
            log,
            saves,
        })
    }
    pub fn settings(&self) -> Result<(std::sync::Arc<Configuration>, String)> {
        let (config, revision) = self.read_settings()?;
        Ok((std::sync::Arc::new(config), revision))
    }
    pub fn runtime_settings(&self) -> Result<(std::sync::Arc<Configuration>, String)> {
        let (config, revision) = self.read_settings()?;
        Ok((
            std::sync::Arc::new(crate::settings::scripts::load(config)?),
            revision,
        ))
    }
    fn read_settings(&self) -> Result<(Configuration, String)> {
        let source = fs::read_to_string(&self.config).context("Read config.toml")?;
        let config = Settings::compile(&source)?;
        Ok((config, order_core::settings::edit::revision(&source)))
    }
    pub fn read_state(&self) -> Result<Persisted> {
        match fs::read(&self.state) {
            Ok(b) => {
                Ok(serde_json::from_slice(&b).context("Read state.json")?)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Persisted::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub(crate) fn save(&self, sequence: u64, value: Arc<Persisted>) -> Result<()> {
        self.saves
            .send(Save::State(sequence, value))
            .map_err(|_| anyhow::anyhow!("State writer stopped"))
    }
    pub fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        if self.saves.send(Save::Flush(tx)).is_ok() {
            let _ = rx.recv();
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Persisted {
    pub positions: BTreeMap<String, [f64; 2]>,
    /// Where the chat popup was dragged, per display.
    pub popup_positions: BTreeMap<String, [f64; 2]>,
    pub ranking: Ranking,
    pub selected_workspace: Option<WorkspaceId>,
    pub added_workspaces: Vec<order_core::settings::Workspace>,
    pub workspace_identities: Identities,
    pub recent_workspaces: BTreeMap<WorkspaceId, u64>,
    pub model_preferences: Models,
    #[serde(skip)]
    pub workspace_revision: u64,
}

impl Persisted {
    pub fn update_workspaces(&mut self, config: &Settings, home: Option<&Path>) -> bool {
        self.workspace_identities
            .update(config, &self.added_workspaces, home)
    }

    fn write(&self, path: &Path) -> Result<()> {
        backup::stage(path.parent().unwrap(), &serde_json::to_vec(self)?)?.persist(path)?;
        Ok(())
    }
    pub fn record(&mut self, filter: &str, id: &str) {
        let filter = filter.trim().to_lowercase();
        let keys = std::iter::once("")
            .chain((!filter.is_empty() && filter.len() <= 100).then_some(filter.as_str()));
        for key in keys {
            let usage = self
                .ranking
                .entry(key.into())
                .or_default()
                .entry(id.into())
                .or_default();
            usage.uses = usage.uses.saturating_add(1);
            usage.last = now_ms();
        }
    }
}

pub fn watch_config(
    path: &Path,
    reload: impl Fn() + Send + 'static,
) -> Result<notify::RecommendedWatcher> {
    use notify::{Event, EventKind, RecursiveMode, Watcher};
    let file = path.to_owned();
    let (tx, rx) = mpsc::sync_channel(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if let Ok(e) = event {
            // Windows reports names in the case they were written with.
            if !matches!(e.kind, EventKind::Access(_))
                && e.paths
                    .iter()
                    .any(|p| order_app::workspace::same_path(p, &file))
            {
                let _ = tx.try_send(());
            }
        }
    })?;
    watcher.watch(path.parent().unwrap(), RecursiveMode::NonRecursive)?;
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            while rx
                .recv_timeout(std::time::Duration::from_millis(140))
                .is_ok()
            {}
            reload();
        }
    });
    Ok(watcher)
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn a_late_save_never_replaces_a_newer_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let (saves, requests) = mpsc::channel();
        let (done, flushed) = mpsc::channel();
        let mut newer = Persisted::default();
        newer.positions.insert("display".into(), [5., 10.]);
        saves.send(Save::State(2, Arc::new(newer))).unwrap();
        saves.send(Save::State(1, Arc::default())).unwrap();
        saves.send(Save::Flush(done)).unwrap();
        drop(saves);
        write_state(&path, requests, |error| panic!("{error}"));
        flushed.recv().unwrap();
        let persisted: Persisted = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(persisted.positions.get("display"), Some(&[5., 10.]));
    }
}
