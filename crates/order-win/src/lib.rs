pub mod capture;
pub mod clipboard;
pub mod launch;
pub mod presenter;
pub mod registered;
pub mod shell;
pub mod text_target;
use anyhow::Result;
use order_core::{DailyNote, Edit};
use std::path::Path;

/// Publish a captured note and record the submission so interruption can be retried.
pub fn apply(
    daily: &DailyNote,
    state: &Path,
    id: &str,
    heading: &str,
    edit: Edit<'_>,
) -> Result<Option<String>> {
    order_core::apply_with_publisher(daily, state, id, heading, edit, publish_note)
}

/// Publish the staged candidate using the native replacement and backup path.
pub fn publish_note(note: &Path, candidate: &Path, backup: &Path, exists: bool) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, ReplaceFileW, MOVEFILE_WRITE_THROUGH,
    };
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let n = wide(note);
    let c = wide(candidate);
    let b = wide(backup);
    let ok = unsafe {
        if exists {
            ReplaceFileW(
                n.as_ptr(),
                c.as_ptr(),
                b.as_ptr(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } else {
            MoveFileExW(c.as_ptr(), n.as_ptr(), MOVEFILE_WRITE_THROUGH)
        }
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

/// True when this process was started with "Run as administrator" from a
/// split (UAC) token. Windows then blocks drag and drop from normal windows,
/// and agents started by Order would inherit the elevation. With UAC off or
/// for the built-in Administrator every process is full, so nothing differs.
pub fn elevated() -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{
            GetTokenInformation, TokenElevationType, TokenElevationTypeFull, TOKEN_ELEVATION_TYPE,
            TOKEN_QUERY,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut kind: TOKEN_ELEVATION_TYPE = 0;
        let mut size = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevationType,
            (&mut kind as *mut TOKEN_ELEVATION_TYPE).cast(),
            std::mem::size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && kind == TokenElevationTypeFull
    }
}

/// A blocking error box for failures before any window exists.
pub fn alert(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let (t, m) = (wide(title), wide(text));
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            m.as_ptr(),
            t.as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}
