//! Vault selection and recent daily-note tasks. Only Rust resolves write destinations.
use crate::{
    catalog::TaskRow,
    settings::{Vault, VaultKind},
    DailyNote, DailyNotes, TaskRef,
};
use anyhow::{bail, ensure, Context, Result};
use chrono::{Days, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Registry {
    vaults: BTreeMap<String, RegisteredVault>,
}
#[derive(Deserialize)]
struct RegisteredVault {
    path: PathBuf,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

fn expand_tilde(raw: &str) -> Result<PathBuf> {
    if raw == "~" {
        return home_dir().context("User home directory is unavailable");
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return Ok(home_dir()
            .context("User home directory is unavailable")?
            .join(rest));
    }
    Ok(PathBuf::from(raw))
}

fn default_standalone_folder() -> Result<PathBuf> {
    let home = home_dir().context("User home directory is unavailable")?;
    let docs = home.join("Documents");
    let root = if docs.is_dir() {
        docs.join("Order Notes")
    } else {
        home.join("Order Notes")
    };
    fs::create_dir_all(&root)
        .with_context(|| format!("Create default notes folder {}", root.display()))?;
    Ok(root)
}

pub fn locate(options: &Vault, registry: &Path) -> Result<PathBuf> {
    locate_with_fallback(options, registry, None)
}

pub fn locate_with_fallback(
    options: &Vault,
    registry: &Path,
    standalone_fallback: Option<&Path>,
) -> Result<PathBuf> {
    let configured = options.path.trim();
    ensure!(
        !configured.is_empty(),
        "No notes folder is configured. Choose a vault or folder in Order Settings → Notes & Vault."
    );
    let path = if configured == "auto" {
        match options.kind {
            VaultKind::Obsidian => read_obsidian_registry(registry)?,
            VaultKind::Auto => match fs::read_to_string(registry) {
                Ok(src) => parse_obsidian_registry(&src)?,
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    if let Some(fallback) = standalone_fallback {
                        fs::create_dir_all(fallback).with_context(|| {
                            format!("Create fallback notes folder {}", fallback.display())
                        })?;
                        fallback.to_owned()
                    } else {
                        default_standalone_folder()?
                    }
                }
                Err(err) => {
                    return Err(err).context(
                        "Cannot read the Obsidian vault registry. Set vault.path in Order settings",
                    );
                }
            },
            VaultKind::Markdown => {
                if let Some(fallback) = standalone_fallback {
                    fs::create_dir_all(fallback).with_context(|| {
                        format!("Create notes folder {}", fallback.display())
                    })?;
                    fallback.to_owned()
                } else {
                    default_standalone_folder()?
                }
            }
            VaultKind::Logseq | VaultKind::Zettlr | VaultKind::Foam => {
                let app = match options.kind {
                    VaultKind::Logseq => "Logseq",
                    VaultKind::Zettlr => "Zettlr",
                    VaultKind::Foam => "Foam",
                    _ => unreachable!(),
                };
                bail!(
                    "Choose your {app} folder in Order Settings → Notes & Vault (auto detection applies to Obsidian and standalone Markdown folders)."
                );
            }
        }
    } else {
        expand_tilde(configured)?
    };
    ensure!(
        path.is_absolute() && path.is_dir(),
        "Cannot find the notes folder at {}. Check vault.path in Order settings.",
        path.display()
    );
    if options.kind == VaultKind::Obsidian {
        ensure!(
            path.join(".obsidian").is_dir(),
            "Cannot find an Obsidian vault at {}. Choose a folder containing .obsidian, or switch Vault type in Order settings.",
            path.display()
        );
    }
    Ok(path.canonicalize()?)
}

fn read_obsidian_registry(registry: &Path) -> Result<PathBuf> {
    let src = fs::read_to_string(registry)
        .context("Cannot read the Obsidian vault registry. Set vault.path in Order settings")?;
    parse_obsidian_registry(&src)
}

fn parse_obsidian_registry(src: &str) -> Result<PathBuf> {
    let registry: Registry = serde_json::from_str(src.trim_start_matches('\u{feff}'))
        .context("Read Obsidian vault registry")?;
    ensure!(
        registry.vaults.len() == 1,
        "Found {} registered Obsidian vaults. Set vault.path to an absolute path in Order settings.",
        registry.vaults.len()
    );
    Ok(registry.vaults.into_values().next().unwrap().path)
}

#[derive(Clone)]
pub struct ListedTask {
    pub vault: PathBuf,
    pub day: NaiveDate,
    pub task: TaskRef,
    pub recurring: bool,
}

pub struct RecentTasks {
    pub rows: Vec<TaskRow>,
    pub selections: BTreeMap<String, ListedTask>,
}
impl DailyNotes {
    pub fn recent(&self, now: NaiveDateTime, lookback: u16) -> Result<Vec<(NaiveDate, DailyNote)>> {
        let mut notes = vec![];
        let mut seen = HashSet::new();
        for ago in 0..=lookback {
            let time = now
                .checked_sub_days(Days::new(ago.into()))
                .context("Date outside supported range")?;
            let daily = self.note(time)?;
            if !seen.insert(daily.relative.clone()) {
                continue;
            }
            notes.push((time.date(), daily));
        }
        Ok(notes)
    }
}
impl RecentTasks {
    pub fn read(notes: Vec<(NaiveDate, DailyNote)>) -> Result<Self> {
        let mut rows = vec![];
        let mut selections = BTreeMap::new();
        for (day, daily) in notes {
            let tasks = match daily.tasks() {
                Ok(tasks) => tasks,
                Err(e)
                    if e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == ErrorKind::NotFound) =>
                {
                    continue
                }
                Err(e) => {
                    return Err(e.context(format!("Read tasks from {}", daily.relative.display())))
                }
            };
            for task in tasks.into_iter().rev() {
                let recurring = daily.recurring(&task);
                let id = task.token(&daily.vault, recurring)?;
                rows.push(TaskRow {
                    id: id.clone(),
                    text: task.text.clone(),
                    date: day.to_string(),
                    line: task.line,
                    recurring,
                });
                selections.insert(
                    id,
                    ListedTask {
                        recurring,
                        vault: daily.vault.clone(),
                        day,
                        task,
                    },
                );
            }
        }
        Ok(Self { rows, selections })
    }
}

impl DailyNote {
    pub fn simplified_path(&self) -> Result<PathBuf> {
        let path = crate::vault::within(&self.vault, &self.relative)?;
        Ok(dunce::simplified(&path).to_path_buf())
    }

    pub fn uri(&self) -> Result<url::Url> {
        let path = crate::vault::within(&self.vault, &self.relative)?;
        let raw = path.to_str().context("Unsupported note path")?;
        let clean = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        let unc;
        let clean = if let Some(rest) = clean.strip_prefix("UNC\\") {
            unc = format!(r"\\{rest}");
            &unc
        } else {
            clean
        };
        let mut u = url::Url::parse("obsidian://open")?;
        // Obsidian specifies %20 for spaces. A literal plus in a filename must
        // remain distinguishable from a space in this custom protocol.
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("path", clean);
        u.set_query(Some(&query.finish().replace('+', "%20")));
        Ok(u)
    }

    pub fn logseq_uri(&self) -> Result<url::Url> {
        crate::vault::within(&self.vault, &self.relative)?;
        let graph = self
            .vault
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .context("Unsupported Logseq graph folder name")?;
        let page = self
            .relative
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .context("Unsupported Logseq page name")?;
        let encoded_graph: String = url::form_urlencoded::byte_serialize(graph.as_bytes())
            .collect::<String>()
            .replace('+', "%20");
        let mut u = url::Url::parse(&format!("logseq://graph/{encoded_graph}"))?;
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("page", page);
        u.set_query(Some(&query.finish().replace('+', "%20")));
        Ok(u)
    }
}
