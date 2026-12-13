use crate::storage::backup;
use anyhow::{ensure, Context, Result};
use order_core::settings::{edit, Configuration, Settings};
use std::{
    fs,
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).context("Read config.toml")
}

pub fn require_revision(source: &str, revision: &str) -> Result<()> {
    ensure!(
        edit::revision(source) == revision,
        "config.toml changed on disk. Reload before saving or testing."
    );
    Ok(())
}

pub struct Prepared {
    destination: PathBuf,
    original: String,
    temporary: Option<tempfile::NamedTempFile>,
    pub revision: String,
    pub config: Arc<Configuration>,
}

impl Prepared {
    pub fn new(destination: PathBuf, revision: &str, settings: Settings) -> Result<Self> {
        let original = read(&destination)?;
        require_revision(&original, revision)?;
        let (new, config) = edit::apply(&original, settings)?;
        let folder = destination
            .parent()
            .context("Missing configuration directory")?;
        let temporary = (new != original)
            .then(|| backup::stage(folder, new.as_bytes()).context("Stage config.toml"))
            .transpose()?;
        Ok(Self {
            destination,
            original,
            temporary,
            revision: edit::revision(&new),
            config: Arc::new(super::scripts::load(config)?),
        })
    }

    pub fn commit(self) -> Result<()> {
        // Deny concurrent writes and deletes while checking the source bytes.
        let mut destination = fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ
            .open(&self.destination)
            .context("Check config.toml before replacing it")?;
        let mut latest = String::new();
        destination
            .read_to_string(&mut latest)
            .context("Read config.toml before replacing it")?;
        ensure!(
            latest == self.original,
            "config.toml changed on disk while saving. Reload and review your edits."
        );
        // Windows requires closing destination handles before replacement.
        drop(destination);
        if let Some(file) = self.temporary {
            file.persist(&self.destination)
                .context("Replace config.toml")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> (tempfile::TempDir, PathBuf, &'static str, Settings) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let before = "[popup]\ncorner='top-right'\n# keep\n";
        fs::write(&path, before).unwrap();
        let mut wanted = Settings::parse(before).unwrap();
        wanted.popup.auto_hide_seconds = 20;
        (dir, path, before, wanted)
    }

    #[test]
    fn stale_revision_prevents_staging_and_commit_checks_again() {
        let (_dir, path, original, wanted) = source();
        assert!(Prepared::new(path.clone(), "old", wanted.clone()).is_err());
        let prepared = Prepared::new(path.clone(), &edit::revision(original), wanted).unwrap();
        let external = format!("# external edit\n{original}");
        fs::write(&path, &external).unwrap();
        assert!(prepared
            .commit()
            .unwrap_err()
            .to_string()
            .contains("changed on disk"));
        assert_eq!(read(&path).unwrap(), external);
    }

    #[test]
    fn dropping_stage_leaves_disk_unchanged_and_commit_persists_once() {
        let (_dir, path, original, wanted) = source();
        let prepared =
            Prepared::new(path.clone(), &edit::revision(original), wanted.clone()).unwrap();
        drop(prepared);
        assert_eq!(read(&path).unwrap(), original);
        let prepared =
            Prepared::new(path.clone(), &edit::revision(original), wanted.clone()).unwrap();
        let revision = prepared.revision.clone();
        prepared.commit().unwrap();
        let written = read(&path).unwrap();
        assert!(written.contains("# keep"));
        assert_eq!(edit::revision(&written), revision);
        assert_eq!(Settings::parse(&written).unwrap(), wanted);
    }

    #[test]
    fn locked_destination_leaves_previous_file_on_disk() {
        let (_dir, path, original, wanted) = source();
        let prepared = Prepared::new(path.clone(), &edit::revision(original), wanted).unwrap();
        // FILE_SHARE_READ: permit the revision check and block replacement.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(prepared
            .commit()
            .unwrap_err()
            .to_string()
            .contains("Replace config.toml"));
        drop(lock);
        assert_eq!(read(&path).unwrap(), original);
    }
}
