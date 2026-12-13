// Runs one specific disposable Obsidian profile on a private Win32 desktop.
// The input desktop is never switched. Closing stdin releases the fixture process tree.
use anyhow::{ensure, Context, Result};
use std::{
    ffi::OsStr,
    io::Read,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::PathBuf,
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, StationsAndDesktops::*, Threading::*},
};
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let exe = PathBuf::from(args.next().context("Obsidian.exe path")?);
    let profile = PathBuf::from(args.next().context("fixture profile path")?);
    ensure!(
        exe.is_absolute()
            && exe
                .file_name()
                .unwrap()
                .eq_ignore_ascii_case("Obsidian.exe"),
        "expected Obsidian.exe"
    );
    ensure!(
        profile.is_absolute() && profile.join("order-fixture").is_file(),
        "expected a marked fixture"
    );
    let desktop_name = format!("OrderVault{}", std::process::id());
    let name = wide(OsStr::new(&desktop_name));
    let mut full = wide(OsStr::new(&format!("WinSta0\\{desktop_name}")));
    let extra = args
        .next()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cli = extra.strip_prefix("daily-path=");
    ensure!(
        extra.is_empty()
            || cli.is_some_and(|name| name.starts_with("OrderFixture-")
                && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
            || (extra.starts_with("obsidian://open?") && !extra.contains([' ', '"'])),
        "invalid fixture request"
    );
    let exe = if cli.is_some() {
        exe.with_extension("com")
    } else {
        exe
    };
    let command = if let Some(name) = cli {
        format!("\"{}\" vault={name} daily:path", exe.display())
    } else {
        format!("\"{}\" \"--user-data-dir={}\" --remote-debugging-port=0 --remote-debugging-address=127.0.0.1 --disable-gpu {extra}",exe.display(),profile.display())
    };
    unsafe {
        let desktop = CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null());
        ensure!(
            !desktop.is_null(),
            "private desktop: {}",
            std::io::Error::last_os_error()
        );
        let job = Handle(CreateJobObjectW(null(), null()));
        ensure!(!job.0.is_null(), "create job");
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&info as *const _ as *const std::ffi::c_void).cast(),
                std::mem::size_of_val(&info) as u32
            ) != 0,
            "set job limits"
        );
        let mut start = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: full.as_mut_ptr(),
            ..Default::default()
        };
        let output;
        let input;
        if cli.is_some() {
            output = std::fs::File::create_new(profile.join("cli-output"))?;
            input = std::fs::File::open("NUL")?;
            start.hStdOutput = output.as_raw_handle();
            start.hStdError = start.hStdOutput;
            start.hStdInput = input.as_raw_handle();
            for h in [start.hStdInput, start.hStdOutput] {
                ensure!(
                    SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) != 0,
                    "inherit fixture pipe"
                );
            }
            start.dwFlags = STARTF_USESTDHANDLES;
        }
        let mut pi = PROCESS_INFORMATION::default();
        let mut command = wide(OsStr::new(&command));
        ensure!(
            CreateProcessW(
                wide(exe.as_os_str()).as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                cli.is_some() as i32,
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                null(),
                null(),
                &start,
                &mut pi
            ) != 0,
            "start fixture: {}",
            std::io::Error::last_os_error()
        );
        let process = Handle(pi.hProcess);
        let thread = Handle(pi.hThread);
        if AssignProcessToJobObject(job.0, process.0) == 0 {
            let err = std::io::Error::last_os_error();
            TerminateProcess(process.0, 1);
            return Err(err.into());
        }
        ensure!(ResumeThread(thread.0) != u32::MAX, "resume fixture");
        println!("fixture pid {}", pi.dwProcessId);
        if cli.is_some() {
            ensure!(
                WaitForSingleObject(process.0, 8000) == WAIT_OBJECT_0,
                "Obsidian CLI timed out"
            );
        } else {
            let _ = std::io::stdin().read(&mut [0]);
        }
        drop(job);
        WaitForSingleObject(process.0, 5000);
        CloseDesktop(desktop);
    }
    Ok(())
}
