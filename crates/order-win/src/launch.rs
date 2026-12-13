//! Narrow Windows shell operations. Call these on a worker thread.
use anyhow::{ensure, Context, Result};
use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf, Prefix},
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, RPC_E_CHANGED_MODE},
    System::{
        Com::{
            CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
            COINIT_DISABLE_OLE1DDE,
        },
        Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
        SystemInformation::GetSystemDirectoryW,
    },
    UI::{
        Shell::{
            SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW, SEE_MASK_FLAG_NO_UI,
            SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
        },
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};
use windows_sys::{core::PCWSTR, w};

pub fn show_folder(folder: &Path) -> Result<()> {
    ensure!(
        folder.is_absolute() && folder.is_dir(),
        "Workspace folder is unavailable"
    );
    shell_execute(w!("explore"), folder.as_os_str()).context("Open workspace in Explorer")
}

pub fn open_keyboard() -> Result<()> {
    let mut buffer = vec![0; 32768];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 {
        return Err(std::io::Error::last_os_error()).context("Find the Windows system directory");
    }
    ensure!(len < buffer.len(), "Windows system directory is too long");
    let executable = PathBuf::from(OsString::from_wide(&buffer[..len])).join("osk.exe");
    ensure!(executable.is_absolute(), "Invalid Windows system directory");
    shell_execute(w!("open"), executable.as_os_str()).context("Open the Windows On-Screen Keyboard")
}

pub fn code_executable(configured: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = configured {
        check_code_executable(path)?;
        return Ok(path.to_owned());
    }
    let mut installed = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(registered_code)
        .chain(
            [
                ("LOCALAPPDATA", "Programs/Microsoft VS Code/Code.exe"),
                ("ProgramFiles", "Microsoft VS Code/Code.exe"),
                ("ProgramFiles(x86)", "Microsoft VS Code/Code.exe"),
            ]
            .into_iter()
            .filter_map(|(key, suffix)| {
                std::env::var_os(key).map(|p| PathBuf::from(p).join(suffix))
            }),
        );
    installed
        .find(|path| check_code_executable(path).is_ok())
        .context("VS Code executable was not found")
}

fn registered_code(root: HKEY) -> Option<PathBuf> {
    let mut value = [0u16; 2048];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\Code.exe"),
            null(),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let value = &value[..bytes as usize / std::mem::size_of::<u16>()];
    Some(PathBuf::from(OsString::from_wide(
        value.strip_suffix(&[0])?,
    )))
}

fn check_code_executable(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && path.components().next().is_some_and(|component| {
                matches!(component, std::path::Component::Prefix(prefix)
                    if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            })
            && path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("Code.exe"))
            && path.is_file(),
        "Choose an installed Code.exe executable"
    );
    Ok(())
}

pub fn open_code(executable: &Path, folder: &Path) -> Result<()> {
    check_code_executable(executable)?;
    ensure!(
        folder.is_absolute() && folder.is_dir(),
        "Workspace folder is unavailable"
    );
    Command::new(executable)
        .arg(folder)
        .spawn()
        .context("Open workspace in VS Code")?;
    Ok(())
}

pub fn open_code_file(executable: &Path, path: &Path, line: Option<usize>) -> Result<()> {
    check_code_executable(executable)?;
    ensure!(path.is_absolute() && path.is_file(), "File is unavailable");
    let mut command = Command::new(executable);
    if let Some(line) = line {
        ensure!(line > 0, "Invalid match line");
        let mut location = path.as_os_str().to_os_string();
        location.push(format!(":{line}"));
        command.arg("--goto").arg(location);
    } else {
        command.arg(path);
    }
    command.spawn().context("Open file in VS Code")?;
    Ok(())
}

pub fn reveal_file(path: &Path) -> Result<()> {
    ensure!(path.is_absolute() && path.is_file(), "File is unavailable");
    let encoded = shell_target(path.as_os_str())?;
    let _com = ComApartment::initialize()?;
    let mut item = null_mut();
    unsafe {
        let parsed = SHParseDisplayName(encoded.as_ptr(), null_mut(), &mut item, 0, null_mut());
        ensure!(
            parsed >= 0 && !item.is_null(),
            "Find file in Explorer (HRESULT {parsed:#x})"
        );
        // With zero child IDs, the full shell ID identifies the item to select.
        let shown = SHOpenFolderAndSelectItems(item, 0, null(), 0);
        CoTaskMemFree(item.cast());
        ensure!(shown >= 0, "Reveal file in Explorer (HRESULT {shown:#x})");
    }
    Ok(())
}

pub fn open_document(path: &Path) -> Result<()> {
    order_core::document::check_path(path)?;
    ensure!(path.is_file(), "Document is unavailable");
    shell_execute(w!("open"), path.as_os_str()).context("Open document")
}

pub fn open_web(url: &url::Url) -> Result<()> {
    ensure!(
        matches!(url.scheme(), "https" | "http") && url.host().is_some(),
        "Expected an HTTP or HTTPS URL"
    );
    shell_execute(w!("open"), OsStr::new(url.as_str())).context("Open web link")
}

pub fn open_mailto(url: &url::Url) -> Result<()> {
    ensure!(url.scheme() == "mailto", "Expected a mail link");
    shell_execute(w!("open"), OsStr::new(url.as_str())).context("Open mail link")
}

pub fn open_note(uri: &str) -> Result<()> {
    ensure!(
        uri.starts_with("obsidian://open?path=") || uri.starts_with("logseq://graph/"),
        "Invalid note URI"
    );
    shell_execute(w!("open"), OsStr::new(uri)).context("Open daily note")
}

fn shell_target(target: &OsStr) -> Result<Vec<u16>> {
    let mut encoded: Vec<_> = target.encode_wide().collect();
    ensure!(!encoded.contains(&0), "Invalid Windows shell target");
    encoded.push(0);
    Ok(encoded)
}

struct ComApartment(bool);

impl ComApartment {
    fn initialize() -> Result<Self> {
        let com = unsafe {
            CoInitializeEx(
                null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        ensure!(
            com >= 0 || com == RPC_E_CHANGED_MODE,
            "Initialize Windows shell (HRESULT {com:#x})"
        );
        Ok(Self(com >= 0))
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn shell_execute(verb: PCWSTR, target: &OsStr) -> Result<()> {
    let encoded = shell_target(target)?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        lpFile: encoded.as_ptr(),
        lpVerb: verb,
        nShow: SW_SHOWNORMAL,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        ..Default::default()
    };
    let _com = ComApartment::initialize()?;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
