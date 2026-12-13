use super::sources::inspect;
use anyhow::{Context, Result};
use order_core::{assets::AssetInput, catalog::Attachment};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};
use tauri::{AppHandle, Manager};

pub(super) struct Stage {
    _lease: File,
    dir: tempfile::TempDir,
}
pub(super) struct Item {
    pub(super) original: Option<PathBuf>,
    pub(super) source: AssetInput,
    pub(super) chip: Attachment,
    pub(super) _file: Option<tempfile::TempPath>,
    pub(super) _stage: Option<Arc<Stage>>,
}

#[derive(Clone, Default)]
pub struct Batch(pub(super) Vec<Arc<Item>>);
impl Batch {
    pub(crate) fn local_document(&self) -> Option<&Path> {
        let [item] = self.0.as_slice() else {
            return None;
        };
        (item._file.is_none() && !item.source.directory)
            .then(|| dunce::simplified(&item.source.path))
    }

    pub fn chips(&self) -> Vec<Attachment> {
        self.0.iter().map(|item| item.chip.clone()).collect()
    }

    pub fn sources(&self) -> Vec<AssetInput> {
        self.0.iter().map(|i| i.source.clone()).collect()
    }

    pub(crate) fn command_paths(&self) -> Result<Vec<PathBuf>> {
        self.0
            .iter()
            .map(|item| {
                let path = dunce::simplified(&item.source.path);
                order_core::commands::validate_local_path(path)?;
                dunce::canonicalize(path).context("Resolve command attachment")
            })
            .collect()
    }

    pub(crate) fn require_original_files(&self) -> Result<()> {
        for item in &self.0 {
            anyhow::ensure!(
                item._file.is_none() && item.original.is_none(),
                "This app needs an original file. Save a copy and attach it from Explorer."
            );
        }
        Ok(())
    }
}

pub struct Attachments {
    root: PathBuf,
    stage: Mutex<Weak<Stage>>,
    items: Mutex<HashMap<String, Arc<Item>>>,
}

impl Attachments {
    pub fn new() -> Self {
        Self::with_root(std::env::temp_dir().join("Order/staging"))
    }

    fn with_root(root: PathBuf) -> Self {
        if let Ok(canonical) = root.canonicalize() {
            Self::clean_abandoned(&canonical);
        }
        Self {
            root,
            stage: Mutex::new(Weak::new()),
            items: Mutex::new(HashMap::new()),
        }
    }
    fn clean_abandoned(root: &Path) {
        // An active process holds its lease. Remove only our own flat asset files
        // in abandoned directories, never follow an entry out of this staging root.
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with("draft-")
                || !entry.file_type().is_ok_and(|t| t.is_dir())
            {
                continue;
            }
            let dir = entry.path();
            if dir.canonicalize().ok().as_deref() != Some(dir.as_path()) {
                continue;
            }
            let lease = dir.join(".lease");
            if let Ok(f) = File::options().write(true).read(true).open(&lease) {
                if f.try_lock().is_err() {
                    continue;
                }
                if let Ok(entries) = fs::read_dir(&dir) {
                    for file in entries.flatten() {
                        if file.file_type().is_ok_and(|t| t.is_file())
                            && file.file_name().to_string_lossy().starts_with("asset-")
                        {
                            let _ = fs::remove_file(file.path());
                        }
                    }
                }
                drop(f);
                let _ = fs::remove_file(lease);
                let _ = fs::remove_dir(dir);
            }
        }
    }
    fn stage(&self) -> Result<Arc<Stage>> {
        let mut weak = self.stage.lock().unwrap();
        if let Some(dir) = weak.upgrade() {
            return Ok(dir);
        }
        fs::create_dir_all(&self.root)?;
        let dir = tempfile::Builder::new()
            .prefix("draft-")
            .tempdir_in(&self.root)?;
        let lock = File::create_new(dir.path().join(".lease"))?;
        lock.lock()?;
        let stage = Arc::new(Stage { _lease: lock, dir });
        *weak = Arc::downgrade(&stage);
        Ok(stage)
    }
    pub(super) fn staged(
        &self,
        mut data: impl Read,
        name: String,
        require_image: bool,
    ) -> Result<Item> {
        let dir = self.stage()?;
        let mut file = tempfile::Builder::new()
            .prefix("asset-")
            .tempfile_in(dir.dir.path())?;
        std::io::copy(&mut data, &mut file)?;
        file.flush()?;
        let owned = file.into_temp_path();
        let path = owned.to_path_buf();
        Self::item(path, name, Some((owned, dir)), require_image)
    }
    pub(super) fn item(
        path: PathBuf,
        name: String,
        owned: Option<(tempfile::TempPath, Arc<Stage>)>,
        require_image: bool,
    ) -> Result<Item> {
        let (source, chip) = inspect(path, name, require_image)?;
        let (file, stage) = owned.unzip();
        Ok(Item {
            original: None,
            source,
            chip,
            _file: file,
            _stage: stage,
        })
    }
    pub(super) fn insert(&self, items: Vec<Item>) -> Vec<Attachment> {
        let mut map = self.items.lock().unwrap();
        items
            .into_iter()
            .map(|item| {
                let chip = item.chip.clone();
                map.insert(chip.id.clone(), Arc::new(item));
                chip
            })
            .collect()
    }
    pub(super) fn bytes(&self, data: &[u8], name: String, image: bool) -> Result<Attachment> {
        let item = self.staged(data, name, image)?;
        Ok(self.insert(vec![item]).pop().unwrap())
    }

    pub(super) fn get(&self, id: &str) -> Result<Arc<Item>> {
        self.items
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .context("Attachment removed")
    }

    pub fn remove(&self, ids: &[String]) {
        let released = {
            let mut items = self.items.lock().unwrap();
            ids.iter()
                .filter_map(|id| items.remove(id))
                .collect::<Vec<_>>()
        };
        drop(released);
    }
    pub fn resolve(&self, ids: &[String]) -> Result<Batch> {
        let items = self.items.lock().unwrap();
        Ok(Batch(
            ids.iter()
                .map(|id| {
                    items
                        .get(id)
                        .cloned()
                        .context("Attachment expired. Attach it again.")
                })
                .collect::<Result<_>>()?,
        ))
    }
}

#[tauri::command]
pub fn remove_attachments(app: AppHandle, ids: Vec<String>) {
    app.state::<Attachments>().remove(&ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_app_accepts_a_canonical_original_but_not_a_staged_copy() {
        let root = tempfile::tempdir().unwrap();
        let store = Attachments::with_root(root.path().join("staging"));
        let original = root.path().join("資料 1.txt");
        fs::write(&original, b"original").unwrap();
        // Native file intake supplies the verbatim path from std canonicalize.
        let item = Attachments::item(
            original.canonicalize().unwrap(),
            "資料 1.txt".into(),
            None,
            false,
        )
        .unwrap();
        let ids = store
            .insert(vec![item])
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>();
        let selection = store.resolve(&ids).unwrap();
        selection.require_original_files().unwrap();
        assert_eq!(
            selection.command_paths().unwrap(),
            [dunce::canonicalize(original).unwrap()]
        );

        let staged = store.bytes(b"temporary", "file.txt".into(), false).unwrap();
        assert!(store
            .resolve(&[staged.id])
            .unwrap()
            .require_original_files()
            .is_err());
    }

    #[test]
    fn clearing_draft_releases_ids_and_keeps_ordered_submission_leases() {
        let root = tempfile::tempdir().unwrap();
        let store = Attachments::with_root(root.path().join("staging"));
        let first = store.bytes(b"first", "first.txt".into(), false).unwrap();
        let second = store.bytes(b"second", "second.txt".into(), false).unwrap();
        let ids = [second.id, first.id];
        let submission = store.resolve(&ids).unwrap();
        let paths: Vec<_> = submission
            .sources()
            .into_iter()
            .map(|asset| asset.path)
            .collect();

        store.remove(&ids);
        assert!(store.resolve(&ids).is_err());
        assert_eq!(fs::read(&paths[0]).unwrap(), b"second");
        assert_eq!(fs::read(&paths[1]).unwrap(), b"first");

        drop(submission);
        assert!(paths.iter().all(|path| !path.exists()));
        assert_eq!(
            fs::read_dir(root.path().join("staging")).unwrap().count(),
            0
        );
    }

    #[test]
    fn failed_staging_and_abandoned_worker_results_release_files() {
        let root = tempfile::tempdir().unwrap();
        let staging = root.path().join("staging");
        let store = Attachments::with_root(staging.clone());
        assert!(store
            .bytes(b"not an image", "invalid.png".into(), true)
            .is_err());
        assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);

        let pending = store
            .staged(&b"pending"[..], "pending.txt".into(), false)
            .unwrap();
        let path = pending.source.path.clone();
        let (send, receive) = tokio::sync::oneshot::channel();
        drop(receive);
        let _ = send.send(pending);
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
    }

    #[test]
    fn archived_handoff_owns_the_copy_after_the_draft_is_released() {
        let root = tempfile::tempdir().unwrap();
        let store = Attachments::with_root(root.path().join("staging"));
        let chip = store
            .bytes(b"example", "example.txt".into(), false)
            .unwrap();
        let ids = [chip.id];
        let draft = store.resolve(&ids).unwrap();
        let staged = draft.sources().pop().unwrap().path;
        let archived = draft
            .archive(
                &root.path().join("history"),
                &draft.descriptors(root.path()),
            )
            .unwrap();
        let saved = archived.sources().pop().unwrap().path;

        store.remove(&ids);
        drop(draft);
        assert!(!staged.exists());
        assert_eq!(fs::read(saved).unwrap(), b"example");
    }
}
