use super::{clean_staging, open_log, read_header, write_header, Header, Record};
use crate::intake::{Batch, SavedAsset};
use anyhow::{anyhow, bail, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, Semaphore};
use uuid::Uuid;

const INCOMPLETE: &str = "incomplete";
const STALLED: &str = "Conversation history is taking too long to save. Check that the Order data folder is accessible.";
const STOPPED: &str =
    "The conversation history writer stopped. Restart Order before sending another message.";
const FULL: &str = "The conversation history queue is full. Wait for saving to catch up.";
const SEALED: &str = "This conversation's history is incomplete. Open it to review the saved portion, or start a new conversation.";

#[derive(Clone, Copy)]
struct Limits {
    inbox: usize,
    thread_inbox: usize,
    retry: usize,
    thread_retry: usize,
    stall: Duration,
    wait: Duration,
    retry_every: Duration,
}
const LIMITS: Limits = Limits {
    inbox: 1024,
    thread_inbox: 512,
    retry: 2048,
    thread_retry: 512,
    stall: Duration::from_secs(2),
    wait: Duration::from_secs(3),
    retry_every: Duration::from_secs(1),
};

enum Job {
    Write(String, Entry),
    Flush(Option<String>, mpsc::Sender<Result<()>>, Instant),
    Prepare(String, oneshot::Sender<Result<()>>),
    Barrier(mpsc::Sender<()>),
}
enum Change {
    Header(Header),
    Record(Record),
}
struct Entry {
    seq: u64,
    change: Change,
}

#[derive(Default)]
struct Status {
    next_seq: u64,
    queued: usize,
    thread_queued: HashMap<String, usize>,
    progress: Option<Instant>,
    saturated: bool,
    stopped: bool,
    closing: bool,
    sealed: BTreeMap<String, Seal>,
    errors: BTreeMap<String, String>,
}
struct Seal {
    first_missing: u64,
    on_disk: bool,
}
impl Status {
    fn seal(&mut self, id: &str, seq: u64, on_disk: bool) {
        let seal = self.sealed.entry(id.to_owned()).or_insert(Seal {
            first_missing: seq,
            on_disk,
        });
        seal.first_missing = seal.first_missing.min(seq);
        seal.on_disk |= on_disk;
        self.errors.remove(id);
    }

    fn report(&self, stall: Duration) -> Option<String> {
        if self.stopped {
            return Some(STOPPED.into());
        }
        if self.progress.is_some_and(|start| start.elapsed() >= stall) {
            return Some(STALLED.into());
        }
        if let Some(message) = self.errors.values().next() {
            return Some(message.clone());
        }
        if self.saturated {
            return Some(FULL.into());
        }
        if !self.sealed.is_empty() {
            return Some(if self.sealed.len() == 1 {
                SEALED.into()
            } else {
                format!("{} conversations have incomplete history. Open them to review the saved portion, or start a new conversation.", self.sealed.len())
            });
        }
        None
    }
}

struct Shared {
    status: Mutex<Status>,
    wake: mpsc::SyncSender<()>,
}
impl Shared {
    fn update<T>(&self, apply: impl FnOnce(&mut Status) -> T) -> T {
        let value = apply(&mut self.status.lock().unwrap());
        let _ = self.wake.try_send(());
        value
    }

    fn observe(&self, wake: mpsc::Receiver<()>, stall: Duration, status: impl Fn(Option<String>)) {
        let mut previous = None;
        loop {
            let (closing, current, next) = {
                let state = self.status.lock().unwrap();
                let next = state
                    .progress
                    .and_then(|start| stall.checked_sub(start.elapsed()));
                (state.closing, state.report(stall), next)
            };
            if closing {
                return;
            }
            if current != previous {
                previous = current.clone();
                status(current);
            }
            match next {
                Some(wait) => {
                    let _ = wake.recv_timeout(wait);
                }
                None => {
                    let _ = wake.recv();
                }
            }
        }
    }
}

pub struct Store {
    pub(super) root: PathBuf,
    tx: mpsc::SyncSender<Job>,
    shared: Arc<Shared>,
    limits: Limits,
    archives: Arc<Semaphore>,
}

impl Store {
    pub fn new(root: PathBuf, status: impl Fn(Option<String>) + Send + 'static) -> Self {
        let (store, rx) = Self::channel(root, status, LIMITS);
        store.start(rx);
        store
    }

    fn channel(
        root: PathBuf,
        status: impl Fn(Option<String>) + Send + 'static,
        limits: Limits,
    ) -> (Self, mpsc::Receiver<Job>) {
        let (tx, rx) = mpsc::sync_channel(limits.inbox);
        let (wake, states) = mpsc::sync_channel(1);
        let shared = Arc::new(Shared {
            status: Default::default(),
            wake,
        });
        let observer = shared.clone();
        std::thread::spawn(move || observer.observe(states, limits.stall, status));
        (
            Self {
                root,
                tx,
                shared,
                limits,
                archives: Arc::new(Semaphore::new(4)),
            },
            rx,
        )
    }

    fn start(&self, rx: mpsc::Receiver<Job>) {
        let mut writer = Writer {
            root: self.root.clone(),
            limits: self.limits,
            shared: self.shared.clone(),
            files: Default::default(),
            sync_failed: Default::default(),
            repair: Default::default(),
            pending: Default::default(),
            retry_count: 0,
        };
        std::thread::spawn(move || writer.run(rx));
    }

    pub fn dir(&self, id: &str) -> Result<PathBuf> {
        let uuid = Uuid::parse_str(id).context("Invalid thread ID")?;
        Ok(self.root.join(uuid.to_string()))
    }

    pub fn error(&self) -> Option<String> {
        self.shared.status.lock().unwrap().report(self.limits.stall)
    }

    pub(crate) fn check_writable(&self, id: &str) -> Result<()> {
        let state = self.shared.status.lock().unwrap();
        anyhow::ensure!(!state.sealed.contains_key(id), SEALED);
        anyhow::ensure!(!state.stopped, STOPPED);
        anyhow::ensure!(
            !state
                .progress
                .is_some_and(|p| p.elapsed() >= self.limits.stall),
            STALLED
        );
        anyhow::ensure!(!state.saturated && state.queued < self.limits.inbox, FULL);
        Ok(())
    }

    pub(super) fn is_incomplete(&self, id: &str) -> bool {
        self.shared.status.lock().unwrap().sealed.contains_key(id)
    }

    pub(in crate::chat) fn create(&self, header: Header) -> Result<()> {
        let id = header.id.clone();
        self.check_writable(&id)?;
        self.write(&id, Change::Header(header))
    }

    pub(in crate::chat) fn record(&self, id: &str, record: Record) {
        // The shared status records failures even when the caller holds the conversation book.
        let _ = self.write(id, Change::Record(record));
    }

    fn write(&self, id: &str, change: Change) -> Result<()> {
        let existing = matches!(change, Change::Record(_));
        self.shared.update(|status| {
            anyhow::ensure!(!status.sealed.contains_key(id), SEALED);
            let seq = status.next_seq;
            status.next_seq += 1;
            let queued = status.thread_queued.get(id).copied().unwrap_or(0);
            if queued >= self.limits.thread_inbox {
                if existing {
                    status.seal(id, seq, false);
                }
                bail!(FULL);
            }
            match self.send(status, Job::Write(id.into(), Entry { seq, change })) {
                Ok(()) => {
                    status.thread_queued.insert(id.into(), queued + 1);
                    Ok(())
                }
                Err(e) => {
                    if existing {
                        status.seal(id, seq, false);
                    }
                    Err(e)
                }
            }
        })
    }

    fn send(&self, status: &mut Status, job: Job) -> Result<()> {
        match self.tx.try_send(job) {
            Ok(()) => {
                status.queued += 1;
                status.progress.get_or_insert_with(Instant::now);
                Ok(())
            }
            Err(mpsc::TrySendError::Full(_)) => {
                status.saturated = true;
                bail!(FULL);
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                status.stopped = true;
                bail!(STOPPED);
            }
        }
    }

    fn control(&self, job: Job) -> Result<()> {
        self.shared.update(|status| self.send(status, job))
    }

    pub(super) fn barrier(&self) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.control(Job::Barrier(tx))?;
        receive(rx, self.limits.wait)
    }

    pub fn flush(&self, id: Option<&str>) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.control(Job::Flush(
            id.map(str::to_owned),
            tx,
            Instant::now() + self.limits.wait,
        ))?;
        receive(rx, self.limits.wait)?
    }

    pub(super) fn flush_for_read(&self, id: &str) -> Result<()> {
        match self.flush(Some(id)) {
            Err(_) if self.is_incomplete(id) => Ok(()),
            result => result,
        }
    }

    pub(in crate::chat) fn prepare(
        &self,
        id: &str,
        batch: Batch,
        assets: Vec<SavedAsset>,
    ) -> oneshot::Receiver<Result<Batch>> {
        let (tx, rx) = oneshot::channel();
        let (flushed, wait) = oneshot::channel();
        if let Err(error) = self.control(Job::Prepare(id.into(), flushed)) {
            let _ = tx.send(Err(error));
            return rx;
        }
        let dir = self.root.join(id);
        let limit = self.limits.wait;
        let archives = self.archives.clone();
        // Archive copies independently so a slow attachment cannot hold up other transcripts.
        tauri::async_runtime::spawn(async move {
            let result = async {
                tokio::time::timeout(limit, wait)
                    .await
                    .map_err(|_| anyhow!(STALLED))?
                    .context(STOPPED)??;
                let permit = archives
                    .try_acquire_owned()
                    .context("Attachments are still being saved. Try again shortly.")?;
                tokio::time::timeout(Duration::from_secs(30), tauri::async_runtime::spawn_blocking(move || {
                    let _permit = permit;
                    batch.archive(&dir, &assets)
                })).await.context("Saving conversation attachments took too long. Check that the files are accessible.")??
            };
            let _ = tx.send(result.await);
        });
        rx
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.shared.update(|status| status.closing = true);
    }
}

fn receive<T>(rx: mpsc::Receiver<T>, wait: Duration) -> Result<T> {
    rx.recv_timeout(wait).map_err(|e| {
        anyhow!(match e {
            mpsc::RecvTimeoutError::Timeout => STALLED,
            mpsc::RecvTimeoutError::Disconnected => STOPPED,
        })
    })
}

struct Writer {
    root: PathBuf,
    limits: Limits,
    shared: Arc<Shared>,
    files: HashMap<String, File>,
    sync_failed: HashSet<String>,
    repair: HashMap<String, u64>,
    pending: HashMap<String, VecDeque<Entry>>,
    retry_count: usize,
}

impl Writer {
    fn run(&mut self, rx: mpsc::Receiver<Job>) {
        let mut next_retry = Instant::now() + self.limits.retry_every;
        let mut next_clean = Instant::now();
        loop {
            match rx.recv_timeout(next_retry.saturating_duration_since(Instant::now())) {
                Ok(job) => self.handle(job),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = self.flush(None);
                    break;
                }
            }
            if Instant::now() >= next_retry {
                self.shared.update(|s| {
                    s.progress.get_or_insert_with(Instant::now);
                });
                self.maintain();
                if Instant::now() >= next_clean {
                    clean_staging(&self.root, &self.files);
                    next_clean = Instant::now() + Duration::from_secs(86400);
                }
                self.progress(None, false);
                next_retry = Instant::now() + self.limits.retry_every;
            }
        }
    }

    fn handle(&mut self, job: Job) {
        match job {
            Job::Write(id, entry) => {
                self.save(&id, entry);
                self.progress(Some(&id), true);
            }
            Job::Flush(id, done, expires) => {
                let result = if Instant::now() < expires {
                    self.flush(id.as_deref())
                } else {
                    Err(anyhow!(STALLED))
                };
                self.progress(None, true);
                let _ = done.send(result);
            }
            Job::Prepare(id, done) => {
                let result = if done.is_closed() {
                    Ok(())
                } else {
                    self.flush(Some(&id))
                };
                self.progress(None, true);
                let _ = done.send(result);
            }
            Job::Barrier(done) => {
                self.progress(None, true);
                let _ = done.send(());
            }
        }
    }

    fn progress(&self, id: Option<&str>, job: bool) {
        self.shared.update(|s| {
            if job {
                s.queued -= 1;
                s.saturated = false;
            }
            if let Some(id) = id {
                let count = s.thread_queued.get_mut(id).unwrap();
                *count -= 1;
                if *count == 0 {
                    s.thread_queued.remove(id);
                }
            }
            s.progress = (s.queued > 0).then(Instant::now);
        });
    }

    fn known_cutoff(&self, id: &str) -> Option<u64> {
        self.shared
            .status
            .lock()
            .unwrap()
            .sealed
            .get(id)
            .map(|s| s.first_missing)
    }

    fn check_marker(&self, id: &str) -> Result<()> {
        if self.known_cutoff(id).is_none() && self.root.join(id).join(INCOMPLETE).try_exists()? {
            self.shared.update(|s| s.seal(id, 0, true));
        }
        Ok(())
    }

    fn save(&mut self, id: &str, entry: Entry) {
        if self
            .known_cutoff(id)
            .is_some_and(|cutoff| entry.seq >= cutoff)
        {
            return;
        }
        let result = self.drain(id).and_then(|()| self.write(id, &entry));
        if let Err(e) = result {
            self.failed(id, &e);
            let pending = self.pending.entry(id.into()).or_default();
            if self.retry_count == self.limits.retry || pending.len() == self.limits.thread_retry {
                self.shared.update(|s| s.seal(id, entry.seq, false));
                if pending.is_empty() {
                    self.pending.remove(id);
                }
            } else {
                pending.push_back(entry);
                self.retry_count += 1;
            }
        } else if !self.sync_failed.contains(id) {
            self.succeeded(id);
        }
    }

    fn drain(&mut self, id: &str) -> Result<()> {
        let Some(mut queue) = self.pending.remove(id) else {
            return Ok(());
        };
        while let Some(entry) = queue.pop_front() {
            if let Err(e) = self.write(id, &entry) {
                queue.push_front(entry);
                self.pending.insert(id.into(), queue);
                return Err(e);
            }
            self.retry_count -= 1;
        }
        Ok(())
    }

    fn write(&mut self, id: &str, entry: &Entry) -> Result<()> {
        if !self.files.contains_key(id) {
            self.check_marker(id)?;
        }
        if self
            .known_cutoff(id)
            .is_some_and(|cutoff| entry.seq >= cutoff)
        {
            return Ok(());
        }
        match &entry.change {
            Change::Header(header) => write_header(&self.root, header, true),
            Change::Record(record) => self.append(id, record),
        }
    }

    fn append(&mut self, id: &str, record: &Record) -> Result<()> {
        let dir = self.root.join(id);
        if let Record::Begin { started, .. } = record {
            // The header timestamp only controls history sort order.
            let _ = read_header(&dir).and_then(|mut h| {
                h.updated = *started;
                write_header(&self.root, &h, false)
            });
        }
        if !self.files.contains_key(id) {
            let mut file = open_log(&dir)?;
            if let Some(&offset) = self.repair.get(id) {
                anyhow::ensure!(
                    file.metadata()?.len() >= offset,
                    "Previously saved history was truncated"
                );
                file.set_len(offset)?;
                file.seek(SeekFrom::Start(offset))?;
                self.repair.remove(id);
            }
            self.files.insert(id.into(), file);
        }
        let file = self.files.get_mut(id).unwrap();
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        let end = matches!(record, Record::End { .. });
        let before = file.metadata()?.len();
        let result = file
            .write_all(&line)
            .and_then(|()| if end { file.sync_data() } else { Ok(()) });
        if result.is_err() && file.set_len(before).is_err() {
            // A failed sync can leave a complete line. Roll back to its original offset before retrying.
            self.repair.insert(id.into(), before);
        }
        if end || result.is_err() {
            self.files.remove(id);
        }
        result.context("Write conversation history")
    }

    fn maintain(&mut self) {
        let ids = self
            .pending
            .keys()
            .chain(self.sync_failed.iter())
            .cloned()
            .collect::<BTreeSet<_>>();
        for id in ids {
            match self.retry(&id, self.sync_failed.contains(&id)) {
                Ok(()) => self.succeeded(&id),
                Err(e) => self.failed(&id, &e),
            }
        }
        self.persist_seals(None);
    }

    fn flush(&mut self, only: Option<&str>) -> Result<()> {
        if let Some(id) = only {
            self.check_marker(id)?;
        }
        let ids = self
            .pending
            .keys()
            .chain(self.files.keys())
            .filter(|id| only.is_none_or(|target| target == id.as_str()))
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut first = None;
        for id in ids {
            match self.retry(&id, true) {
                Ok(()) => self.succeeded(&id),
                Err(e) => {
                    self.failed(&id, &e);
                    first.get_or_insert(e);
                }
            }
        }
        self.persist_seals(only);
        let state = self.shared.status.lock().unwrap();
        anyhow::ensure!(
            !state
                .sealed
                .keys()
                .any(|id| only.is_none_or(|target| target == id)),
            SEALED
        );
        first.map_or(Ok(()), Err)
    }

    fn retry(&mut self, id: &str, sync: bool) -> Result<()> {
        self.drain(id)?;
        if sync {
            if let Some(file) = self.files.get(id) {
                if let Err(error) = file.sync_data() {
                    self.sync_failed.insert(id.into());
                    return Err(error.into());
                }
            }
            self.sync_failed.remove(id);
        }
        Ok(())
    }

    fn failed(&self, id: &str, error: &anyhow::Error) {
        self.shared.update(|s| {
            if !s.sealed.contains_key(id) {
                s.errors.entry(id.into()).or_insert_with(|| {
                    format!("Could not save conversation history. Check the Order data folder. {error:#}")
                });
            }
        });
    }

    fn succeeded(&self, id: &str) {
        self.shared.update(|s| {
            s.errors.remove(id);
        });
    }

    fn persist_seals(&self, only: Option<&str>) {
        let ids = self
            .shared
            .status
            .lock()
            .unwrap()
            .sealed
            .iter()
            .filter(|(id, seal)| !seal.on_disk && only.is_none_or(|target| target == *id))
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            if seal_on_disk(&self.root.join(&id)).is_ok() {
                self.shared.update(|s| s.seal(&id, u64::MAX, true));
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.shared.update(|s| s.stopped = true);
    }
}

fn seal_on_disk(dir: &Path) -> Result<()> {
    if dir.join(INCOMPLETE).try_exists()? {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let mut marker = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(marker, "{SEALED}")?;
    marker.as_file().sync_all()?;
    marker.persist_noclobber(dir.join(INCOMPLETE))?;
    Ok(())
}

#[cfg(test)]
mod tests;
