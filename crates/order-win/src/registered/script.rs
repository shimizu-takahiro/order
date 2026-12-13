use anyhow::{ensure, Context, Result};
use order_core::commands::validate_script_paths;
use std::{
    io::{Error, Read},
    mem::size_of,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Pipes::PeekNamedPipe,
        Threading::{
            OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
        },
    },
};

const POLL: Duration = Duration::from_millis(12);
const STREAM_LIMIT: usize = 16 * 1024;
const CLEANUP_LIMIT: Duration = Duration::from_secs(2);
const FINAL_DRAIN_LIMIT: Duration = Duration::from_millis(50);

pub enum ScriptEnd {
    Exited(ExitStatus),
    TimedOut,
    Cancelled,
    Failed(String),
}

pub struct ScriptOutput {
    pub end: ScriptEnd,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub cleanup: Option<ScriptCleanup>,
}

/// Retains responsibility for a tree that Windows is still tearing down.
pub struct ScriptCleanup {
    job: Job,
    root: Child,
}

impl ScriptCleanup {
    pub fn reap(mut self) {
        while !matches!(self.job.finish(CLEANUP_LIMIT), Ok(true)) {
            std::thread::sleep(Duration::from_secs(1));
        }
        let _ = self.root.wait();
    }
}

pub fn run_script(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
    cancelled: &AtomicBool,
) -> Result<ScriptOutput> {
    ensure!(
        program.is_absolute()
            && program
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("node.exe")
                    || name.eq_ignore_ascii_case("python.exe")
                    || fixed_file_invocation(program, args)),
        "Choose a supported local script interpreter"
    );
    let mut output = Captured::default();
    let mut errors = Captured::default();
    if cancelled.load(Ordering::Acquire) {
        return Ok(result(ScriptEnd::Cancelled, output, errors));
    }
    let job = Job::new()?;
    let mut command = Command::new(program);
    command
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .env_remove("NODE_COMPILE_CACHE")
        .env_remove("OPENSSL_CONF")
        .env_remove("OPENSSL_MODULES");
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let start = Instant::now();
    let mut child = command
        .spawn()
        .with_context(|| format!("Start {}", program.display()))?;
    if let Err(error) = job.assign(&child) {
        // Nobody resumed this process, so there cannot be descendants yet.
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let end = (|| -> Result<ScriptEnd> {
        if cancelled.load(Ordering::Acquire) {
            return Ok(ScriptEnd::Cancelled);
        }
        resume(&child)?;
        loop {
            // Bound work per stream so busy writers cannot delay checks or starve each other.
            let read_stdout = output.read(&mut stdout)?;
            let read_stderr = errors.read(&mut stderr)?;
            if cancelled.load(Ordering::Acquire) {
                break Ok(ScriptEnd::Cancelled);
            }
            if let Some(exit) = child.try_wait()? {
                break Ok(ScriptEnd::Exited(exit));
            }
            if start.elapsed() >= timeout {
                break Ok(ScriptEnd::TimedOut);
            }
            if !read_stdout && !read_stderr {
                std::thread::sleep(POLL);
            }
        }
    })();
    // A normal root exit can also leave grandchildren running with pipe writers
    // and references to staged attachments.
    let cleanup_problem = match job.finish(CLEANUP_LIMIT) {
        Ok(true) => None,
        Ok(false) => Some("Windows is still stopping the script process tree".to_owned()),
        Err(error) => Some(format!("{error:#}")),
    };
    if let Some(problem) = cleanup_problem {
        let mut result = result(ScriptEnd::Failed(problem), output, errors);
        result.cleanup = Some(ScriptCleanup { job, root: child });
        return Ok(result);
    }
    child.wait()?;
    let end = end?;
    let drain = Instant::now();
    while output.read(&mut stdout)? | errors.read(&mut stderr)? {
        if drain.elapsed() >= FINAL_DRAIN_LIMIT {
            output.truncated = true;
            break;
        }
    }
    Ok(result(end, output, errors))
}

fn fixed_file_invocation(program: &Path, args: &[String]) -> bool {
    let name = program
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let script_index = match name.to_ascii_lowercase().as_str() {
        "bun" => 1,
        "deno" => 2,
        "powershell" | "pwsh" => 4,
        _ => return false,
    };
    args.get(script_index)
        .and_then(|script| validate_script_paths(program, Path::new(script)).ok())
        .is_some_and(|flags| {
            args[..script_index]
                .iter()
                .map(String::as_str)
                .eq(flags.iter().copied())
        })
}

struct Job(OwnedHandle);

impl Job {
    fn new() -> Result<Self> {
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        if handle.is_null() {
            return Err(Error::last_os_error()).context("Create script job");
        }
        let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } == 0
        {
            return Err(Error::last_os_error()).context("Configure script job");
        }
        Ok(job)
    }

    fn assign(&self, child: &Child) -> Result<()> {
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) } == 0 {
            return Err(Error::last_os_error()).context("Supervise script process");
        }
        Ok(())
    }

    fn active(&self) -> Result<bool> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        if unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            )
        } == 0
        {
            return Err(Error::last_os_error()).context("Check script process tree");
        }
        Ok(info.ActiveProcesses != 0)
    }

    fn finish(&self, limit: Duration) -> Result<bool> {
        if self.active()? && unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
            return Err(Error::last_os_error()).context("Stop script process tree");
        }
        let start = Instant::now();
        while self.active()? {
            if start.elapsed() >= limit {
                return Ok(false);
            }
            std::thread::sleep(POLL);
        }
        Ok(true)
    }
}

/// std owns Windows argv construction. Its stable API lacks the suspended
/// process's primary thread handle, so find the sole thread before resuming it.
fn resume(child: &Child) -> Result<()> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(Error::last_os_error()).context("Inspect suspended script");
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
    while next != 0 {
        if entry.th32OwnerProcessID == child.id() {
            let handle = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if handle.is_null() {
                return Err(Error::last_os_error()).context("Open suspended script thread");
            }
            let thread = unsafe { OwnedHandle::from_raw_handle(handle) };
            ensure!(
                unsafe { ResumeThread(thread.as_raw_handle()) } == 1,
                "Could not resume script thread"
            );
            return Ok(());
        }
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        next = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
    }
    anyhow::bail!("Suspended script thread was not found")
}

#[derive(Default)]
struct Captured {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Captured {
    fn read(&mut self, pipe: &mut (impl Read + AsRawHandle)) -> Result<bool> {
        let mut available = 0;
        // The sole reader consumes only available bytes, so a writer left
        // open cannot impede cancellation, exit checks or the final drain.
        if unsafe {
            PeekNamedPipe(
                pipe.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        } == 0
        {
            let error = Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                return Ok(false);
            }
            return Err(error).context("Inspect script output");
        }
        if available == 0 {
            return Ok(false);
        }
        let mut buffer = [0; 8192];
        let ready = buffer.len().min(available as usize);
        let count = pipe
            .read(&mut buffer[..ready])
            .context("Read script output")?;
        let kept = count.min(STREAM_LIMIT - self.bytes.len());
        self.bytes.extend_from_slice(&buffer[..kept]);
        self.truncated |= count > kept;
        Ok(count != 0)
    }
}

fn result(end: ScriptEnd, stdout: Captured, stderr: Captured) -> ScriptOutput {
    ScriptOutput {
        end,
        stdout: plain_text(&stdout.bytes),
        stderr: plain_text(&stderr.bytes),
        truncated: stdout.truncated || stderr.truncated,
        cleanup: None,
    }
}

fn plain_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\n' | '\t') {
            output.push(character);
        } else if character.is_control()
            || matches!(character, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            output.extend(character.escape_unicode());
        } else {
            output.push(character);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    #[test]
    fn powershell_runtime_requires_an_absolute_file_after_the_fixed_flags() {
        use super::{fixed_file_invocation, Path};

        let program = Path::new(r"C:\Tools\PowerShell.exe");
        let argv = [
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-File",
            r"C:\Scripts\format.ps1",
            "User text",
        ]
        .map(str::to_owned);
        assert!(fixed_file_invocation(program, &argv));
        let mut invalid = argv;
        invalid[3] = "-Command".into();
        assert!(!fixed_file_invocation(program, &invalid));
        invalid[3] = "-File".into();
        invalid[4] = "format.ps1".into();
        assert!(!fixed_file_invocation(program, &invalid));
    }

    #[test]
    fn output_escapes_terminal_and_direction_controls() {
        assert_eq!(
            super::plain_text("日本語\r\n\u{1b}[32m\u{202e}\r".as_bytes()),
            "日本語\n\\u{1b}[32m\\u{202e}\\u{d}"
        );
    }
}
