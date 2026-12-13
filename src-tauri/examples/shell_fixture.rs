//! Private-desktop integration driver. Never switches the input desktop or sends system input.
//! stdin accepts fixture commands; stdout returns one JSON reply per line.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    ffi::OsStr,
    io::{self, BufRead},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    System::{JobObjects::*, StationsAndDesktops::*, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
#[path = "support/presenter_pipe.rs"]
mod presenter_pipe;
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
struct Fixture {
    exe: PathBuf,
    desktop: Vec<u16>,
    job: OwnedHandle,
    pid: u32,
    background: HWND,
    presenter: Option<presenter_pipe::LatestFrame>,
}
impl Fixture {
    unsafe fn launch(
        &self,
        redirect: Option<(&mut presenter_pipe::Redirect, bool)>,
    ) -> Result<(u32, OwnedHandle)> {
        let mut name = self.desktop.clone();
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: name.as_mut_ptr(),
            ..Default::default()
        };
        let mut flags = CREATE_NO_WINDOW | CREATE_SUSPENDED;
        let mut arguments = "";
        let extended = redirect.map(|(redirect, with_text)| {
            flags |= EXTENDED_STARTUPINFO_PRESENT;
            arguments = if with_text {
                " --presenter-stdout --presenter-text"
            } else {
                " --presenter-stdout"
            };
            redirect.startup(name.as_mut_ptr())
        });
        let startup = extended.as_ref().map_or(&si, |info| &info.StartupInfo);
        let mut pi = PROCESS_INFORMATION::default();
        let mut cmd = wide(OsStr::new(&format!(
            "\"{}\"{arguments}",
            self.exe.display()
        )));
        ensure!(
            CreateProcessW(
                wide(self.exe.as_os_str()).as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                i32::from(extended.is_some()),
                flags,
                null(),
                null(),
                startup,
                &mut pi
            ) != 0,
            "start: {}",
            io::Error::last_os_error()
        );
        let p = OwnedHandle::from_raw_handle(pi.hProcess);
        let t = OwnedHandle::from_raw_handle(pi.hThread);
        if AssignProcessToJobObject(self.job.as_raw_handle(), p.as_raw_handle()) == 0 {
            let err = io::Error::last_os_error();
            TerminateProcess(p.as_raw_handle(), 1);
            return Err(err.into());
        }
        ensure!(ResumeThread(t.as_raw_handle()) != u32::MAX, "resume");
        Ok((pi.dwProcessId, p))
    }
    unsafe fn owned(&self, class: *const u16, title: *const u16) -> Result<HWND> {
        let mut h = null_mut();
        loop {
            h = FindWindowExW(null_mut(), h, class, title);
            ensure!(!h.is_null(), "fixture window not found");
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == self.pid {
                return Ok(h);
            }
        }
    }
    unsafe fn launcher(&self) -> Result<HWND> {
        self.owned(null(), windows_sys::w!("Order"))
    }
    unsafe fn command(&mut self, line: &str) -> Result<Value> {
        match line {
            "start" => {
                let (pid, _) = self.launch(None)?;
                self.pid = pid;
                Ok(json!(pid))
            }
            "start-presenter" | "start-presenter-text" => {
                let mut redirect = presenter_pipe::Redirect::new()?;
                let (pid, _) =
                    self.launch(Some((&mut redirect, line == "start-presenter-text")))?;
                self.pid = pid;
                self.presenter = Some(redirect.read_latest()?);
                Ok(json!(pid))
            }
            "presenter-frame" => {
                let reader = self
                    .presenter
                    .as_ref()
                    .context("presenter is not connected")?;
                Ok(json!(*reader.lock().unwrap()))
            }
            "second" => {
                let (_, child) = self.launch(None)?;
                ensure!(
                    WaitForSingleObject(child.as_raw_handle(), 5000) == WAIT_OBJECT_0,
                    "second process stayed alive"
                );
                Ok(json!("exited"))
            }
            "reserve" => {
                ensure!(
                    RegisterHotKey(self.background, 91, MOD_ALT | MOD_NOREPEAT, VK_SPACE as u32)
                        != 0,
                    "reserve hotkey"
                );
                Ok(json!(true))
            }
            "release" => {
                UnregisterHotKey(self.background, 91);
                Ok(json!(true))
            }
            "background" | "focus-launcher" => {
                // Both HWNDs belong to this private desktop. Share their input
                // queue briefly to transfer focus without touching the input desktop.
                let launcher = self.launcher()?;
                let other = GetWindowThreadProcessId(launcher, null_mut());
                let own = GetCurrentThreadId();
                ensure!(
                    AttachThreadInput(own, other, 1) != 0,
                    "attach fixture queues"
                );
                let target = if line == "background" {
                    ShowWindow(self.background, SW_SHOW);
                    self.background
                } else {
                    launcher
                };
                SetActiveWindow(target);
                SetFocus(target);
                let focused = GetActiveWindow() == target;
                AttachThreadInput(own, other, 0);
                ensure!(focused, "could not activate fixture window");
                Ok(json!(true))
            }
            // The private desktop has no Explorer notification area. Deliver the
            // WM_COMMAND IDs assigned by the pinned muda menu in creation order.
            "tray-open" | "tray-settings" => {
                let h = self.owned(windows_sys::w!("tray_icon_app"), null())?;
                let id = if line == "tray-open" { 1000 } else { 1001 };
                PostMessageW(h, WM_COMMAND, id, 0);
                Ok(json!(true))
            }
            "quit" => {
                let h = self.owned(windows_sys::w!("tray_icon_app"), null())?;
                let raw = OpenProcess(PROCESS_SYNCHRONIZE, 0, self.pid);
                ensure!(!raw.is_null(), "open fixture process for wait");
                let process = OwnedHandle::from_raw_handle(raw);
                PostMessageW(h, WM_COMMAND, 1002, 0);
                ensure!(
                    WaitForSingleObject(process.as_raw_handle(), 5000) == WAIT_OBJECT_0,
                    "tray Quit did not exit"
                );
                Ok(json!(true))
            }
            "work-area" => {
                let m = order_win::shell::target_display(
                    order_core::settings::MonitorChoice::ActiveWindow,
                )
                .context("monitor work area")?;
                Ok(
                    json!({"left":m.left,"top":m.top,"width":m.width,"height":m.height,"scale":m.scale}),
                )
            }
            "registered" | "registered-popup" | "registered-candidate" => {
                let (key, mods) = match line {
                    "registered-popup" => (VK_SPACE, MOD_ALT | MOD_SHIFT),
                    "registered-candidate" => (VK_F10, MOD_CONTROL | MOD_SHIFT),
                    _ => (VK_F9, MOD_CONTROL | MOD_SHIFT),
                };
                let registered =
                    RegisterHotKey(self.background, 92, mods | MOD_NOREPEAT, key as u32) == 0;
                if !registered {
                    UnregisterHotKey(self.background, 92);
                }
                Ok(json!(registered))
            }
            "bounds" => {
                let h = self.launcher()?;
                let p = self.owned(null(), windows_sys::w!("Order notice"))?;
                let mut rect = RECT::default();
                GetWindowRect(h, &mut rect);
                let mut cloaked: u32 = 0;
                DwmGetWindowAttribute(
                    h,
                    DWMWA_CLOAKED as u32,
                    (&mut cloaked as *mut u32).cast(),
                    4,
                );
                let fg = GetForegroundWindow();
                Ok(
                    json!({"x":rect.left,"y":rect.top,"width":rect.right-rect.left,"height":rect.bottom-rect.top,"cloaked":cloaked!=0,"popup":IsWindowVisible(p)!=0,"fgLauncher":fg==h,"fgPopup":fg==p,"fgBackground":fg==self.background}),
                )
            }
            "folder-ready" | "folder-pick" | "folder-confirm" => {
                let dlg =
                    self.owned(windows_sys::w!("#32770"), windows_sys::w!("Add workspace"))?;
                if line == "folder-ready" {
                    return Ok(json!(true));
                }
                let roaming =
                    PathBuf::from(std::env::var_os("APPDATA").context("fixture profile")?);
                ensure!(
                    roaming.join("order-test-profile").is_file(),
                    "Expected private fixture"
                );
                let folder = roaming.parent().unwrap().join("added folder");
                ensure!(folder.is_dir(), "Fixture folder missing");
                #[derive(Default)]
                struct Controls {
                    edit: HWND,
                    address: HWND,
                    button: HWND,
                }
                unsafe extern "system" fn visit(h: HWND, data: LPARAM) -> i32 {
                    if IsWindowVisible(h) == 0 {
                        return 1;
                    }
                    let mut class = [0u16; 64];
                    let n = GetClassNameW(h, class.as_mut_ptr(), 64);
                    let controls = &mut *(data as *mut Controls);
                    match (
                        String::from_utf16_lossy(&class[..n as usize]).as_str(),
                        GetDlgCtrlID(h),
                    ) {
                        ("Edit", 1152) => controls.edit = h,
                        ("ToolbarWindow32", 1001) => controls.address = h,
                        ("Button", IDOK) => controls.button = h,
                        _ => (),
                    }
                    1
                }
                let mut controls = Controls::default();
                EnumChildWindows(dlg, Some(visit), (&mut controls as *mut Controls) as isize);
                ensure!(
                    !controls.edit.is_null() && !controls.button.is_null(),
                    "Folder chooser is still opening"
                );
                let mut result = 0;
                let text = if line == "folder-confirm" {
                    ensure!(!controls.address.is_null(), "Folder address unavailable");
                    let mut address = [0u16; 1024];
                    ensure!(
                        SendMessageTimeoutW(
                            controls.address,
                            WM_GETTEXT,
                            address.len(),
                            address.as_mut_ptr() as isize,
                            SMTO_ABORTIFHUNG,
                            1000,
                            &mut result
                        ) != 0,
                        "Read folder address"
                    );
                    ensure!(
                        String::from_utf16_lossy(&address[..result])
                            .to_lowercase()
                            .contains(&folder.to_string_lossy().to_lowercase()),
                        "Waiting for fixture folder"
                    );
                    vec![0]
                } else {
                    wide(folder.as_os_str())
                };
                ensure!(
                    SendMessageTimeoutW(
                        controls.edit,
                        WM_SETTEXT,
                        0,
                        text.as_ptr() as isize,
                        SMTO_ABORTIFHUNG,
                        1000,
                        &mut result
                    ) != 0,
                    "Set folder name"
                );
                PostMessageW(controls.button, BM_CLICK, 0, 0);
                Ok(json!(true))
            }
            "capture-ready" | "capture-cancel" | "capture-accept" => {
                let h = self.owned(windows_sys::w!("OrderRegionOverlay"), null())?;
                if line == "capture-cancel" {
                    PostMessageW(h, WM_KEYUP, VK_ESCAPE as usize, 0);
                }
                if line == "capture-accept" {
                    PostMessageW(h, WM_KEYDOWN, VK_SPACE as usize, 0);
                    for _ in 0..8 {
                        PostMessageW(h, WM_KEYDOWN, VK_RIGHT as usize, 0);
                        PostMessageW(h, WM_KEYDOWN, VK_DOWN as usize, 0);
                    }
                    PostMessageW(h, WM_KEYDOWN, VK_RETURN as usize, 0);
                }
                Ok(json!(true))
            }
            "move" => {
                let h = self.launcher()?;
                SetWindowPos(
                    h,
                    null_mut(),
                    44,
                    88,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                );
                SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
                Ok(json!(true))
            }
            key if key.starts_with("hotkey ") => {
                let chord = key[7..].parse::<tauri_plugin_global_shortcut::Shortcut>()?;
                let (vk, mods) = match &key[7..] {
                    "Ctrl+Shift+F9" => (VK_F9, MOD_CONTROL | MOD_SHIFT),
                    "Alt+Space" => (VK_SPACE, MOD_ALT),
                    "Alt+Shift+Space" => (VK_SPACE, MOD_ALT | MOD_SHIFT),
                    _ => anyhow::bail!("unsupported fixture chord"),
                };
                let h = self.owned(windows_sys::w!("global_hotkey_app"), null())?;
                ensure!(
                    PostMessageW(
                        h,
                        WM_HOTKEY,
                        chord.id() as usize,
                        ((vk as isize) << 16) | mods as isize
                    ) != 0,
                    "dispatch hotkey"
                );
                Ok(json!(true))
            }
            _ => anyhow::bail!("unknown fixture command"),
        }
    }
}
fn main() -> Result<()> {
    let exe = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("supply absolute order.exe path")?,
    );
    ensure!(
        exe.is_absolute()
            && exe
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("order.exe")),
        "expected order.exe"
    );
    let tmp = PathBuf::from(std::env::var_os("APPDATA").context("isolated APPDATA")?);
    ensure!(
        Path::new(&tmp).join("order-test-profile").is_file(),
        "Order.PrivateDesktopShellFixture.v1: expected disposable application data"
    );
    unsafe {
        let name = format!("OrderShellTest{}", std::process::id());
        let desktop = CreateDesktopW(
            wide(OsStr::new(&name)).as_ptr(),
            null(),
            null(),
            0,
            GENERIC_ALL,
            null(),
        );
        ensure!(
            !desktop.is_null() && SetThreadDesktop(desktop) != 0,
            "private desktop: {}",
            io::Error::last_os_error()
        );
        let job = CreateJobObjectW(null(), null());
        ensure!(!job.is_null(), "create job");
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32
            ) != 0,
            "configure job"
        );
        let background = CreateWindowExW(
            0,
            windows_sys::w!("STATIC"),
            windows_sys::w!("Order test background"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            320,
            200,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        ensure!(!background.is_null(), "background window");
        let mut fixture = Fixture {
            presenter: None,
            exe,
            desktop: wide(OsStr::new(&format!("WinSta0\\{name}"))),
            job,
            pid: 0,
            background,
        };
        println!("{}", json!({"ready":true}));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in io::stdin()
                .lock()
                .lines()
                .map_while(std::result::Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            match rx.recv_timeout(std::time::Duration::from_millis(4)) {
                Ok(line) => {
                    let result = fixture.command(&line);
                    println!(
                        "{}",
                        match result {
                            Ok(v) => json!({"ok":v}),
                            Err(e) => json!({"error":e.to_string()}),
                        }
                    );
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
        DestroyWindow(background);
        drop(fixture);
    }
    Ok(())
}
