//! Windows adapters for reviewed applications and supervised scripts.
mod script;

pub use script::{run_script, ScriptCleanup, ScriptEnd, ScriptOutput};

use anyhow::{ensure, Context, Result};
use std::{
    fs::{File, OpenOptions},
    mem::size_of,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    process::{Command, Stdio},
};
use windows_sys::Win32::Storage::FileSystem::{
    FileBasicInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    FILE_SHARE_WRITE,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    volume: u32,
    index: u64,
    file: Option<(u64, i64, i64)>,
}

impl Identity {
    pub fn source_version(&self) -> String {
        format!("{}:{}:{:?}", self.volume, self.index, self.file)
    }
}

/// Identify the object under a handle that prevents replacement and, for files,
/// writes. Keep it open until the consumer has opened the reviewed path.
pub struct CheckedPath {
    pub identity: Identity,
    handle: File,
}

impl CheckedPath {
    pub fn open(path: &Path, directory: bool) -> Result<Self> {
        Self::open_locked(path, directory, false)
    }

    /// Discovery can read a file only as the immediate child of its named local folder.
    pub fn open_exact(path: &Path, directory: bool) -> Result<Self> {
        Self::open_locked(path, directory, true)
    }

    pub fn file(&self) -> &File {
        &self.handle
    }

    fn open_locked(path: &Path, directory: bool, exact: bool) -> Result<Self> {
        let directory_flags = if directory {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            0
        };
        let reparse_flags = if exact {
            FILE_FLAG_OPEN_REPARSE_POINT
        } else {
            0
        };
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | if directory { FILE_SHARE_WRITE } else { 0 })
            .custom_flags(directory_flags | reparse_flags)
            .open(path)
            .with_context(|| format!("Open reviewed path {}", path.display()))?;
        let meta = locked.metadata()?;
        ensure!(
            if directory {
                meta.is_dir()
            } else {
                meta.is_file()
            },
            "Reviewed path changed type: {}",
            path.display()
        );
        let mut id = BY_HANDLE_FILE_INFORMATION::default();
        let mut info = FILE_BASIC_INFO::default();
        if unsafe { GetFileInformationByHandle(locked.as_raw_handle(), &mut id) } == 0
            || (!directory
                && unsafe {
                    GetFileInformationByHandleEx(
                        locked.as_raw_handle(),
                        FileBasicInfo,
                        (&mut info as *mut FILE_BASIC_INFO).cast(),
                        size_of::<FILE_BASIC_INFO>() as u32,
                    )
                } == 0)
        {
            return Err(std::io::Error::last_os_error())
                .with_context(|| format!("Identify reviewed path {}", path.display()));
        }
        if exact {
            ensure!(
                id.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
                    && (directory || id.nNumberOfLinks == 1),
                "Script folders and scripts must be ordinary local paths"
            );
            check_final_path(&locked, path)?;
        }
        Ok(Self {
            identity: Identity {
                volume: id.dwVolumeSerialNumber,
                index: (u64::from(id.nFileIndexHigh) << 32) | u64::from(id.nFileIndexLow),
                file: (!directory).then_some((meta.len(), info.LastWriteTime, info.ChangeTime)),
            },
            handle: locked,
        })
    }
}

fn check_final_path(file: &File, expected: &Path) -> Result<()> {
    let mut path = vec![0u16; 32768];
    let units = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            path.as_mut_ptr(),
            path.len() as u32,
            0,
        )
    } as usize;
    ensure!(
        units > 0 && units < path.len(),
        "Cannot verify the script's local path"
    );
    let actual = String::from_utf16(&path[..units])?;
    let actual = actual.strip_prefix(r"\\?\").unwrap_or(&actual);
    let expected = expected.to_str().context("Script path must be UTF-8")?;
    ensure!(
        actual.trim_end_matches('\\').to_lowercase()
            == expected
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_lowercase(),
        "The script path resolves through a link or redirected folder"
    );
    Ok(())
}

pub fn launch_app(executable: &Path, args: &[String], cwd: Option<&Path>) -> Result<()> {
    ensure!(
        executable.is_absolute()
            && executable
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
        "Choose an absolute application executable"
    );
    let mut command = Command::new(executable);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    command
        .spawn()
        .with_context(|| format!("Launch {}", executable.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn check_holds_a_file_and_detects_its_later_replacement() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("reviewed.js");
        fs::write(&path, "before").unwrap();
        let review = CheckedPath::open(&path, false).unwrap();
        assert!(fs::write(&path, "changed").is_err());
        assert!(fs::remove_file(&path).is_err());
        let version = review.identity.clone();
        drop(review);
        let replacement = folder.path().join("updated.js");
        fs::write(&replacement, "before").unwrap();
        fs::remove_file(&path).unwrap();
        fs::rename(&replacement, &path).unwrap();
        assert_ne!(CheckedPath::open(&path, false).unwrap().identity, version);
    }

    #[test]
    fn discovery_refuses_a_link_to_another_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("original.py");
        let alias = folder.path().join("discovered.py");
        fs::write(&path, "sample").unwrap();
        fs::hard_link(&path, &alias).unwrap();
        assert!(CheckedPath::open_exact(&alias, false).is_err());
    }
}
