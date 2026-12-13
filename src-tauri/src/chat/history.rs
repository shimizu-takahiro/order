use super::{Approval, Thread, ThreadView, Turn};
use crate::intake::{Batch, SavedAsset};
use anyhow::{ensure, Result};
use order_agent::Tool;
use order_app::workspace::{Choice, Identities, WorkspaceId};
use order_core::settings::PermissionPolicy;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Header {
    pub version: u8,
    pub id: String,
    pub title: String,
    pub workspace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<WorkspaceId>,
    pub cwd: PathBuf,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_title: Option<String>,
    pub model: Option<String>,
    pub permission: PermissionPolicy,
    pub edge: u32,
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
}
#[derive(Serialize)]
pub struct HistoryRow {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub updated: u64,
}

struct IndexedThread {
    row: HistoryRow,
    workspace: Option<SavedWorkspace>,
}

struct SavedWorkspace {
    id: Option<WorkspaceId>,
    cwd: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Record {
    Begin {
        id: String,
        text: String,
        assets: Vec<SavedAsset>,
        started: u64,
        retry: bool,
    },
    Model {
        model: String,
    },
    Text {
        text: String,
    },
    Thought {
        text: String,
    },
    Tool {
        tool: Tool,
    },
    Permission {
        request: Approval,
    },
    Decision {
        id: String,
        label: String,
        automatic: bool,
    },
    Question {
        id: String,
        message: String,
    },
    Elicitation {
        id: String,
        label: String,
    },
    /// Earlier turns were sent ahead of this turn to a new agent session.
    Restored {
        turns: usize,
        omitted: usize,
    },
    End {
        status: String,
        #[serde(default)]
        interrupted: bool,
        error: Option<String>,
        at: u64,
        session: Option<String>,
    },
}

mod writer;
pub use writer::Store;

impl Store {
    fn index(&self) -> Result<Vec<IndexedThread>> {
        self.barrier()?;
        if !self.root.try_exists()? {
            return Ok(vec![]);
        }
        let mut entries = vec![];
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let id = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type()?.is_dir() || Uuid::parse_str(&id).is_err() {
                continue;
            }
            let dir = entry.path();
            if !dir.join("thread.json").is_file() {
                continue;
            }
            let entry = match read_header(&dir) {
                Ok(h) => IndexedThread {
                    row: HistoryRow {
                        id: h.id,
                        title: h.title,
                        workspace: h.workspace,
                        updated: h.updated.max(h.created),
                    },
                    workspace: Some(SavedWorkspace {
                        id: h.workspace_id,
                        cwd: h.cwd,
                    }),
                },
                Err(_) => IndexedThread {
                    row: HistoryRow {
                        id,
                        title: "Unreadable conversation".into(),
                        workspace: "Open for details".into(),
                        updated: 0,
                    },
                    workspace: None,
                },
            };
            entries.push(entry);
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.row.updated));
        Ok(entries)
    }
    pub fn list(&self) -> Result<Vec<HistoryRow>> {
        Ok(self.index()?.into_iter().map(|entry| entry.row).collect())
    }
    pub fn recent(&self, workspace: &Choice, identities: &Identities) -> Result<Option<String>> {
        Ok(self
            .index()?
            .into_iter()
            .find(|entry| {
                entry.workspace.as_ref().is_some_and(|saved| {
                    identities.matches_saved(workspace, saved.id, &entry.row.workspace, &saved.cwd)
                })
                    // A thread whose first turn was never saved cannot be continued.
                    && fs::metadata(self.root.join(&entry.row.id).join("events.jsonl"))
                        .is_ok_and(|m| m.len() > 0)
            })
            .map(|entry| entry.row.id))
    }
    pub(super) fn load(
        &self,
        id: &str,
        provider_title: impl FnOnce(&Header) -> String,
        policy: impl FnOnce(&Header) -> PermissionPolicy,
    ) -> Result<Thread> {
        let dir = self.dir(id)?;
        ensure!(
            dir.file_name().is_some_and(|name| name == id),
            "Invalid thread ID"
        );
        self.flush_for_read(id)?;
        let h = read_header(&dir)?;
        let permission = policy(&h);
        let provider = h
            .provider_title
            .clone()
            .unwrap_or_else(|| provider_title(&h));
        let mut t = Thread::new(
            ThreadView {
                id: h.id.clone(),
                title: h.title,
                workspace: h.workspace,
                provider,
                model: String::new(),
                turns: vec![],
            },
            h.agent,
            h.cwd,
            h.edge,
            h.model,
            super::Policy::new(h.permission, permission),
        );
        t.workspace_id = h.workspace_id;
        let mut input = BufReader::new(File::open(dir.join("events.jsonl"))?);
        let mut bytes = vec![];
        // After a damaged turn start, that turn's records have no turn to join.
        let mut orphan = false;
        let mut questions = HashMap::new();
        loop {
            bytes.clear();
            if input.read_until(b'\n', &mut bytes)? == 0 || bytes.last() != Some(&b'\n') {
                break;
            }
            // Skip a damaged line or a record from a newer build, so the rest stays readable.
            let Ok(event) = serde_json::from_slice::<Record>(&bytes) else {
                if bytes.windows(16).any(|w| w == b"\"type\":\"begin\"") {
                    orphan = true;
                }
                continue;
            };
            if let Record::Begin {
                id,
                text,
                assets,
                started,
                retry,
            } = event
            {
                ensure!(Uuid::parse_str(&id).is_ok(), "Invalid turn ID");
                let batch = Batch::restore(&dir, &assets)?;
                let mut turn = Turn::new(text, batch.chips(), started);
                turn.id = id;
                turn.started = started;
                if retry {
                    t.view.turns.pop();
                    t.batches.pop();
                }
                t.view.turns.push(turn);
                t.batches.push(batch);
                orphan = false;
                questions.clear();
                continue;
            }
            if orphan {
                continue;
            }
            let Some(turn) = t.view.turns.last_mut() else {
                continue;
            };
            match event {
                Record::Begin { .. } => unreachable!(),
                // Only shown: the model the thread was created with (the header)
                // stays its preference, so an agent default does not pin itself.
                Record::Model { model } => t.view.model = model,
                Record::Text { text } => turn.text_delta(&text),
                Record::Thought { text } => turn.thought.push_str(&text),
                Record::Tool { tool } => {
                    turn.tool(tool);
                }
                Record::Permission { request } => {
                    turn.tool(request.tool.clone());
                    turn.approvals.push(request);
                }
                Record::Decision {
                    id,
                    label,
                    automatic,
                } => turn.resolve(&id, label, automatic),
                Record::Question { id, message } => {
                    questions.insert(id, message);
                }
                Record::Elicitation { id, label } => {
                    if let Some(title) = questions.remove(&id) {
                        turn.decisions.push(super::Decision {
                            title,
                            label,
                            automatic: false,
                        });
                    }
                }
                Record::Restored { turns, omitted } => {
                    turn.restored = Some(super::Restored { turns, omitted })
                }
                Record::End {
                    status,
                    interrupted,
                    error,
                    at,
                    session,
                } => {
                    turn.status = match status.as_str() {
                        "complete" => "complete",
                        "failed" if interrupted => "interrupted",
                        "failed" => "failed",
                        "cancelled" => "cancelled",
                        "interrupted" => "interrupted",
                        _ => anyhow::bail!("Invalid saved turn status"),
                    };
                    turn.error = error;
                    turn.ended = Some(at);
                    turn.approvals.clear();
                    t.checkpoint = session;
                }
            }
        }
        for turn in &mut t.view.turns {
            if turn.ended.is_none() {
                turn.status = "failed";
                turn.ended = Some(turn.started);
                turn.error=Some("Order closed before this turn finished. Review any tool activity before retrying.".into());
                turn.approvals.clear();
            }
        }
        ensure!(
            !t.view.turns.is_empty(),
            "Conversation has no recorded turns"
        );
        Ok(t)
    }
}
fn read_header(dir: &Path) -> Result<Header> {
    let h: Header = serde_json::from_reader(File::open(dir.join("thread.json"))?)?;
    ensure!(
        h.version == 1
            && dir.file_name().is_some_and(|n| n == h.id.as_str())
            && h.cwd.is_absolute()
            && (1..=8192).contains(&h.edge),
        "Unsupported conversation metadata"
    );
    Ok(h)
}
fn write_header(root: &Path, h: &Header, create: bool) -> Result<()> {
    let dir = root.join(Uuid::parse_str(&h.id)?.to_string());
    fs::create_dir_all(&dir)?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(&serde_json::to_vec(h)?)?;
    file.as_file().sync_all()?;
    let target = dir.join("thread.json");
    if create {
        file.persist_noclobber(target)?;
    } else {
        file.persist(target)?;
    }
    Ok(())
}
// Retain the transcript and images. Expire only Order-owned staged file copies.
fn clean_staging(root: &Path, active: &HashMap<String, File>) {
    use std::os::windows::fs::MetadataExt;
    let regular_dir = |p: &Path| {
        fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
    };
    if !regular_dir(root) {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        let dir = entry.path();
        let staged = dir.join("staging");
        if Uuid::parse_str(&id).is_err()
            || active.contains_key(&id)
            || !regular_dir(&dir)
            || !regular_dir(&staged)
        {
            continue;
        }
        if read_header(&dir).is_err() {
            continue;
        }
        let old = fs::metadata(dir.join("events.jsonl"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d.as_secs() > 7 * 86400);
        if !old {
            continue;
        }
        if let Ok(files) = fs::read_dir(&staged) {
            for f in files.flatten() {
                if Uuid::parse_str(&f.file_name().to_string_lossy()).is_ok()
                    && f.file_type().is_ok_and(|k| k.is_file())
                {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
        let _ = fs::remove_dir(staged);
    }
}
fn open_log(dir: &Path) -> Result<File> {
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(dir.join("events.jsonl"))?;
    // A process exit can leave one incomplete JSON line. Preserve all preceding events.
    let len = file.metadata()?.len();
    if len > 0 {
        file.seek(SeekFrom::End(-1))?;
        let mut byte = [0];
        file.read_exact(&mut byte)?;
        if byte[0] != b'\n' {
            file.seek(SeekFrom::Start(0))?;
            let mut reader = BufReader::new(&file);
            let mut line = vec![];
            let mut valid = 0;
            while reader.read_until(b'\n', &mut line)? > 0 {
                if line.last() != Some(&b'\n') {
                    break;
                }
                valid += line.len() as u64;
                line.clear();
            }
            file.set_len(valid)?;
        }
    }
    file.seek(SeekFrom::End(0))?;
    Ok(file)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn header(dir: &Path) -> Header {
        Header {
            version: 1,
            id: Uuid::new_v4().to_string(),
            title: "First question".into(),
            workspace: "fixture".into(),
            workspace_id: None,
            cwd: dir.into(),
            agent: "copilot".into(),
            provider_title: None,
            model: None,
            permission: PermissionPolicy::Ask,
            edge: 2000,
            created: 1,
            updated: 0,
        }
    }
    #[test]
    fn history_displays_resolutions_and_has_no_live_requests() {
        let tmp = tempfile::tempdir().unwrap();
        let h = header(tmp.path());
        let id = h.id.clone();
        let store = Store::new(tmp.path().into(), |_| {});
        store.create(h).unwrap();
        store.record(
            &id,
            Record::Begin {
                id: Uuid::new_v4().to_string(),
                text: "test".into(),
                assets: vec![],
                started: 2,
                retry: false,
            },
        );
        for key in ["approved", "unfinished"] {
            store.record(
                &id,
                Record::Permission {
                    request: Approval {
                        id: key.into(),
                        tool: Tool::default(),
                        options: Vec::new(),
                    },
                },
            );
        }
        store.record(
            &id,
            Record::Decision {
                id: "approved".into(),
                label: "Denied by workspace policy".into(),
                automatic: true,
            },
        );
        for key in ["answered", "unanswered"] {
            store.record(
                &id,
                Record::Question {
                    id: key.into(),
                    message: "Choose a size".into(),
                },
            );
        }
        store.record(
            &id,
            Record::Elicitation {
                id: "answered".into(),
                label: "Answered".into(),
            },
        );
        let restored = store
            .load(&id, |_| "Copilot".into(), |h| h.permission)
            .unwrap();
        assert!(restored.activity.is_none());
        let turn = &restored.view.turns[0];
        assert!(turn.approvals.is_empty());
        assert!(turn.forms.is_empty());
        assert_eq!(turn.decisions.len(), 2);
        assert!(turn.decisions[0].automatic);
        assert_eq!(turn.decisions[0].label, "Denied by workspace policy");
        assert_eq!(turn.decisions[1].label, "Answered");
    }
    #[test]
    fn interrupted_stream_preserves_text_and_discards_torn_tail_on_next_append() {
        let tmp = tempfile::tempdir().unwrap();
        let h = header(tmp.path());
        let id = h.id.clone();
        let store = Store::new(tmp.path().into(), |_| {});
        store.create(h).unwrap();
        store.record(
            &id,
            Record::Begin {
                id: Uuid::new_v4().to_string(),
                text: "question".into(),
                assets: vec![],
                started: 2,
                retry: false,
            },
        );
        store.record(
            &id,
            Record::Text {
                text: "partial 日本語".into(),
            },
        );
        store.flush(None).unwrap();
        drop(store);
        let log = tmp.path().join(&id).join("events.jsonl");
        OpenOptions::new()
            .append(true)
            .open(&log)
            .unwrap()
            .write_all(b"{\"type\":\"te")
            .unwrap();
        let store = Store::new(tmp.path().into(), |_| {});
        let t = store
            .load(&id, |_| "Copilot".into(), |h| h.permission)
            .unwrap();
        assert_eq!(t.view.turns[0].raw, "partial 日本語");
        assert_eq!(t.view.turns[0].status, "failed");
        assert!(t.checkpoint.is_none());
        store.record(
            &id,
            Record::Begin {
                id: Uuid::new_v4().to_string(),
                text: "retry".into(),
                assets: vec![],
                started: 4,
                retry: true,
            },
        );
        store.record(
            &id,
            Record::Text {
                text: "complete".into(),
            },
        );
        store.record(
            &id,
            Record::End {
                status: "complete".into(),
                interrupted: false,
                error: None,
                at: 5,
                session: Some("opaque-id".into()),
            },
        );
        let t = store
            .load(&id, |_| "Copilot".into(), |h| h.permission)
            .unwrap();
        assert_eq!(t.view.turns.len(), 1);
        assert_eq!(t.view.turns[0].raw, "complete");
        assert_eq!(t.checkpoint.as_deref(), Some("opaque-id"));
    }
    #[test]
    fn damaged_lines_skip_only_what_they_held() {
        let tmp = tempfile::tempdir().unwrap();
        let h = header(tmp.path());
        let id = h.id.clone();
        write_header(tmp.path(), &h, true).unwrap();
        let line = |r: Record| serde_json::to_string(&r).unwrap() + "\n";
        let text = |t: &str| Record::Text { text: t.into() };
        let begin = || Record::Begin {
            id: Uuid::new_v4().to_string(),
            text: "q".into(),
            assets: vec![],
            started: 2,
            retry: false,
        };
        let end = Record::End {
            status: "complete".into(),
            interrupted: false,
            error: None,
            at: 3,
            session: Some("s1".into()),
        };
        let log = [
            "{\"type\":\"begin\",\"id\":\"damaged\n".to_owned(),
            line(text("orphan")),
            line(begin()),
            line(text("kept")),
            "{\"type\":\"text\",\"te\u{1}\n".to_owned(),
            line(text(" more")),
            line(end),
        ]
        .concat();
        fs::write(tmp.path().join(&id).join("events.jsonl"), log).unwrap();
        let store = Store::new(tmp.path().into(), |_| {});
        let t = store
            .load(&id, |_| "Copilot".into(), |h| h.permission)
            .unwrap();
        assert_eq!(t.view.turns.len(), 1);
        assert_eq!(t.view.turns[0].raw, "kept more");
        assert_eq!(t.view.turns[0].status, "complete");
    }
    #[test]
    fn expires_only_managed_staging_files_after_seven_days() {
        let tmp = tempfile::tempdir().unwrap();
        let h = header(tmp.path());
        write_header(tmp.path(), &h, true).unwrap();
        let thread = tmp.path().join(&h.id);
        let staged = thread.join("staging");
        let images = thread.join("attachments");
        fs::create_dir(&staged).unwrap();
        fs::create_dir(&images).unwrap();
        let id = Uuid::new_v4().to_string();
        fs::write(staged.join(&id), "staged").unwrap();
        fs::write(images.join(&id), "image").unwrap();
        fs::write(staged.join("other"), "keep").unwrap();
        let log = File::create(thread.join("events.jsonl")).unwrap();
        clean_staging(tmp.path(), &Default::default());
        assert!(staged.join(&id).is_file());
        log.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 86400))
            .unwrap();
        clean_staging(tmp.path(), &Default::default());
        assert!(!staged.join(&id).exists());
        assert!(staged.join("other").is_file());
        assert!(images.join(id).is_file());
    }
    #[test]
    fn failed_history_write_can_retry_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("threads");
        fs::write(&root, "blocked").unwrap();
        let store = Store::new(root.clone(), |_| {});
        let h = header(tmp.path());
        let id = h.id.clone();
        store.create(h).unwrap();
        store.record(
            &id,
            Record::Begin {
                id: Uuid::new_v4().to_string(),
                text: "keep".into(),
                assets: vec![],
                started: 3,
                retry: false,
            },
        );
        assert!(store.flush(Some(&id)).is_err());
        fs::remove_file(&root).unwrap();
        store.flush(Some(&id)).unwrap();
        assert_eq!(store.list().unwrap()[0].updated, 3);
        assert_eq!(
            fs::read_to_string(root.join(id).join("events.jsonl"))
                .unwrap()
                .lines()
                .count(),
            1
        );
    }
}
