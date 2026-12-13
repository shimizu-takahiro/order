use anyhow::{ensure, Context, Result};
use std::{
    collections::VecDeque,
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
};
use tokio::process::{Child, Command};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
        },
        JobObjects::*,
        Threading::{
            OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
        },
    },
};

/// The last few KiB an agent wrote to stderr: sign-in, crash and configuration
/// messages that explain why it stopped.
#[derive(Clone, Default)]
pub struct Tail(Arc<Mutex<VecDeque<u8>>>);
impl Tail {
    const LIMIT: usize = 8 * 1024;
    fn push(&self, bytes: &[u8]) {
        let mut buf = self.0.lock().unwrap();
        buf.extend(bytes);
        let excess = buf.len().saturating_sub(Self::LIMIT);
        buf.drain(..excess);
    }
    #[cfg(test)]
    pub fn push_for_test(&self, bytes: &[u8]) {
        self.push(bytes)
    }
    pub fn text(&self) -> String {
        let buf = self.0.lock().unwrap();
        let (a, b) = buf.as_slices();
        let text = String::from_utf8_lossy(&[a, b].concat()).into_owned();
        // Show whole lines, at most the last 20.
        let lines: Vec<_> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(20)..].join("\n")
    }
}
/// Resume the only thread of a process created suspended.
fn resume(pid: u32) -> Result<()> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        ensure!(
            snapshot != INVALID_HANDLE_VALUE,
            "Inspect agent threads: {}",
            std::io::Error::last_os_error()
        );
        let snapshot = OwnedHandle::from_raw_handle(snapshot);
        use std::os::windows::io::AsRawHandle;
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut resumed = 0;
        let mut ok = Thread32First(snapshot.as_raw_handle() as HANDLE, &mut entry) != 0;
        while ok {
            if entry.th32OwnerProcessID == pid {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    if ResumeThread(thread) != u32::MAX {
                        resumed += 1;
                    }
                    CloseHandle(thread);
                }
            }
            ok = Thread32Next(snapshot.as_raw_handle() as HANDLE, &mut entry) != 0;
        }
        ensure!(
            resumed > 0,
            "Start agent: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}

use crate::ProviderProfile;

struct Launch {
    program: PathBuf,
    entry: Option<PathBuf>,
}

fn npm_entry(root: &Path, name: &str) -> Option<PathBuf> {
    let manifest: serde_json::Value =
        serde_json::from_reader(std::fs::File::open(root.join("package.json")).ok()?).ok()?;
    let bin = &manifest["bin"];
    let relative = Path::new(bin.as_str().or_else(|| bin[name].as_str())?);
    if relative.components().any(|c| {
        !matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return None;
    }
    Some(root.join(relative))
}
fn launch_target(profile: &ProviderProfile) -> Result<Launch> {
    let configured = &profile.command;
    let id = &profile.id;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<_> = std::env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .collect();
    let entry = if configured != Path::new("auto") {
        ensure!(
            configured.is_absolute() && configured.is_file(),
            "Configured {} ACP command does not exist: {}",
            profile.title,
            configured.display()
        );
        configured.to_owned()
    } else {
        let discovery = profile
            .discovery
            .context("Set an absolute command for this agent")?;
        let name = discovery.executable;
        let local = discovery.local_app_data_executable.and_then(|relative| {
            std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join(relative))
        });
        let npm = std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("npm"));
        let mut candidates: Vec<_> = local.into_iter().collect();
        for dir in dirs.iter().chain(npm.iter()) {
            if discovery.ignored_path_component.is_some_and(|component| {
                dir.components()
                    .any(|c| c.as_os_str().eq_ignore_ascii_case(component))
            }) {
                continue;
            }
            candidates.push(dir.join(format!("{name}.exe")));
            if let Some(pkg) = discovery.npm_package {
                let modules = if dir.file_name().is_some_and(|n| n == ".bin") {
                    dir.parent().unwrap().into()
                } else {
                    dir.join("node_modules")
                };
                if let Some(entry) = npm_entry(&modules.join(pkg), name) {
                    candidates.push(entry);
                }
            }
        }
        candidates.into_iter().find(|p| p.is_file()).with_context(|| {
            format!("Install {} or set agents.{id}.command to the installed ACP executable or JavaScript entry point.", discovery.install_hint)
        })?
    };
    let extension = entry
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "exe" => Ok(Launch {
            program: entry,
            entry: None,
        }),
        "js" | "mjs" | "cjs" => {
            let node = dirs
                .iter()
                .map(|p| p.join("node.exe"))
                .find(|p| p.is_file())
                .context("Install Node.js to launch this ACP entry point")?;
            Ok(Launch {
                program: node,
                entry: Some(entry),
            })
        }
        _ => anyhow::bail!(
            "Use an absolute .exe or Node.js entry point for agents.{}.command",
            id
        ),
    }
}
/// The job belongs only to this server. Closing it also terminates provider descendants.
/// The process starts suspended and runs only once it is in the job, so no child
/// it starts can escape supervision.
pub fn launch(provider: &ProviderProfile) -> Result<(Child, OwnedHandle, Tail)> {
    let target = launch_target(provider)?;
    let job = unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        ensure!(
            !handle.is_null(),
            "Create agent job: {}",
            std::io::Error::last_os_error()
        );
        let owner = OwnedHandle::from_raw_handle(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&limits as *const _ as *const std::ffi::c_void).cast(),
                std::mem::size_of_val(&limits) as u32
            ) != 0,
            "Configure agent job: {}",
            std::io::Error::last_os_error()
        );
        owner
    };
    let mut cmd = Command::new(&target.program);
    if let Some(entry) = target.entry {
        cmd.arg(entry);
    }
    cmd.args(&provider.args);
    for key in provider.env_remove {
        cmd.env_remove(key);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .kill_on_drop(true)
        .spawn()
        .with_context(|| {
            format!(
                "Start {} ACP at {}",
                provider.title,
                target.program.display()
            )
        })?;
    use std::os::windows::io::AsRawHandle;
    let process = child.raw_handle().context("Missing agent process handle")?;
    ensure!(
        unsafe { AssignProcessToJobObject(job.as_raw_handle() as HANDLE, process as HANDLE) } != 0,
        "Supervise agent: {}",
        std::io::Error::last_os_error()
    );
    resume(child.id().context("Missing agent process ID")?)?;
    let tail = Tail::default();
    if let Some(mut err) = child.stderr.take() {
        let sink = tail.clone();
        // Drain continuously so a chatty agent never blocks on a full pipe.
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let mut chunk = [0u8; 4096];
            while let Ok(n) = err.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                sink.push(&chunk[..n]);
            }
        });
    }
    Ok((child, job, tail))
}
