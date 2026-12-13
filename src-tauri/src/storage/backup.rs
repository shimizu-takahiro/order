use anyhow::Result;
use std::{io::Write, path::Path};

/// Write bytes to a synced temporary file in `folder`, ready to persist.
pub(crate) fn stage(folder: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}
