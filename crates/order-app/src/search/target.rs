use anyhow::{ensure, Context, Result};
use order_core::document;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

#[derive(Debug)]
pub(super) struct SearchRoot {
    selected: PathBuf,
    pub(super) path: PathBuf,
    created: Option<SystemTime>,
}

impl SearchRoot {
    pub(super) fn resolve(path: &Path) -> Result<Self> {
        ensure!(path.is_absolute(), "Choose an absolute workspace directory");
        let metadata = fs::symlink_metadata(path).context("Workspace directory is unavailable")?;
        ensure!(
            metadata.is_dir() && !hidden_or_link(&metadata),
            "Choose a visible workspace directory without a link or reparse point"
        );
        let selected = path.to_owned();
        let path = dunce::canonicalize(path).context("Resolve workspace directory")?;
        let created = fs::metadata(&path)?.created().ok();
        Ok(Self {
            selected,
            path,
            created,
        })
    }

    fn check_current(&self) -> Result<()> {
        let metadata = fs::symlink_metadata(&self.selected)?;
        ensure!(
            metadata.is_dir()
                && !hidden_or_link(&metadata)
                && metadata.created().ok() == self.created
                && dunce::canonicalize(&self.selected)? == self.path
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileStamp {
    pub(super) len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}

impl FileStamp {
    pub(super) fn capture(metadata: &Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct MatchedLine {
    pub(super) number: usize,
    digest: [u8; 32],
}

impl MatchedLine {
    pub(super) fn new(number: usize, text: &str) -> Self {
        Self {
            number,
            digest: Sha256::digest(text.as_bytes()).into(),
        }
    }
}

/// The host owns this target. Only the opaque row ID and display values leave
/// the Rust process, and callers must use `revalidate` before acting on a row.
#[derive(Clone, Debug)]
pub struct SearchTarget {
    pub(super) root: Arc<SearchRoot>,
    pub(super) relative: PathBuf,
    pub(super) file: FileStamp,
    pub(super) line: Option<MatchedLine>,
}

#[derive(Debug)]
pub struct ResolvedSearchTarget {
    pub path: PathBuf,
    pub line: Option<usize>,
}

impl SearchTarget {
    pub fn revalidate(&self) -> Result<ResolvedSearchTarget> {
        self.resolve()
            .context("Search result changed or is unavailable. Search again.")
    }

    fn resolve(&self) -> Result<ResolvedSearchTarget> {
        self.root.check_current()?;
        document::check_syntax(&self.relative)?;
        let path = self.root.path.join(&self.relative);
        let mut current = self.root.path.clone();
        for component in self.relative.components() {
            ensure!(matches!(component, Component::Normal(_)));
            current.push(component);
            let metadata = fs::symlink_metadata(&current)?;
            ensure!(!hidden_or_link(&metadata));
            if current == path {
                ensure!(metadata.is_file() && FileStamp::capture(&metadata) == self.file);
            } else {
                ensure!(metadata.is_dir());
            }
        }
        let canonical = dunce::canonicalize(&path)?;
        ensure!(canonical.starts_with(&self.root.path) && canonical == path);
        if let Some(line) = &self.line {
            let file = File::open(&canonical)?;
            let metadata = file.metadata()?;
            ensure!(metadata.is_file() && FileStamp::capture(&metadata) == self.file);
            let mut contents = Vec::with_capacity(self.file.len as usize);
            (&file).take(self.file.len).read_to_end(&mut contents)?;
            ensure!(contents.len() as u64 == self.file.len);
            ensure!(FileStamp::capture(&file.metadata()?) == self.file);
            let actual = text_contents(&contents)
                .and_then(|text| text.lines().nth(line.number - 1))
                .context("Matched line is unavailable")?;
            ensure!(MatchedLine::new(line.number, actual).digest == line.digest);
        }
        Ok(ResolvedSearchTarget {
            path: canonical,
            line: self.line.as_ref().map(|line| line.number),
        })
    }
}

pub(super) fn text_contents(contents: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(contents).ok()?;
    (!text.contains('\0')).then(|| text.strip_prefix('\u{feff}').unwrap_or(text))
}

pub(super) fn hidden_or_link(metadata: &Metadata) -> bool {
    const HIDDEN: u32 = 0x0002;
    is_link(metadata) || attributes(metadata) & HIDDEN != 0
}

pub(super) fn is_link(metadata: &Metadata) -> bool {
    const REPARSE_POINT: u32 = 0x0400;
    metadata.file_type().is_symlink() || attributes(metadata) & REPARSE_POINT != 0
}

#[cfg(windows)]
fn attributes(metadata: &Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes()
}

#[cfg(not(windows))]
fn attributes(_: &Metadata) -> u32 {
    0
}
