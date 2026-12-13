//! Local, explicitly inherited renderer connection for the Windows GUI host.

use anyhow::{ensure, Result};
use std::{fs::File, io, os::windows::io::FromRawHandle, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE},
    System::{
        Console::{GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE},
        Threading::GetCurrentProcess,
    },
};

/// Use only a pipe supplied by the launching process. The private copy cannot
/// be inherited by agents or commands and ordinary stdout is detached.
pub fn take_renderer_output() -> Result<File> {
    unsafe {
        let original = GetStdHandle(STD_OUTPUT_HANDLE);
        ensure!(
            !original.is_null()
                && original != INVALID_HANDLE_VALUE
                && original != GetStdHandle(STD_ERROR_HANDLE)
                && GetFileType(original) == FILE_TYPE_PIPE,
            "The presenter requires its own inherited stdout pipe"
        );
        let process = GetCurrentProcess();
        let mut output = null_mut();
        if DuplicateHandle(
            process,
            original,
            process,
            &mut output,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let file = File::from_raw_handle(output);
        if SetStdHandle(STD_OUTPUT_HANDLE, null_mut()) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        CloseHandle(original);
        Ok(file)
    }
}
