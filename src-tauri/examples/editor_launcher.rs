// Run the shell with recorded native operations or a disposable Obsidian profile.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use anyhow::{ensure, Context, Result};
use order_app::{commands::CommandPlan, NativeOperation};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[path = "support/command_profile.rs"]
mod command_profile;

fn fixture_open(uri: &str) -> Result<()> {
    let roaming = PathBuf::from(std::env::var_os("APPDATA").context("fixture APPDATA")?);
    let profile = roaming.join("obsidian");
    ensure!(
        roaming.join("order-test-profile").is_file() && profile.join("order-fixture").is_file(),
        "expected a marked disposable profile"
    );
    let executable = PathBuf::from(
        std::env::var_os("ORDER_TEST_EDITOR").context("fixture Obsidian executable")?,
    );
    ensure!(
        executable.is_absolute()
            && executable
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("Obsidian.exe")),
        "expected Obsidian executable"
    );
    Command::new(executable)
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(uri)
        .spawn()?;
    Ok(())
}
const SEARCH_FIXTURE: &str = "Order.IsolatedSearchRecordingFixture.v1.c1d42f98";

fn main() -> Result<()> {
    let isolated_command = if std::env::var_os("ORDER_TEST_COMMAND_FIXTURE").is_some() {
        command_profile::marked()?;
        true
    } else {
        false
    };
    let isolated_search = if let Some(marker) = std::env::var_os("ORDER_TEST_SEARCH_FIXTURE") {
        let profile = fixture_profile()?;
        ensure!(
            marker == SEARCH_FIXTURE
                && profile.join("order-native-fixture").is_file()
                && std::fs::read_to_string(profile.join("order-search-fixture"))? == SEARCH_FIXTURE,
            "Expected a disposable {SEARCH_FIXTURE} profile"
        );
        true
    } else {
        false
    };
    order::run_with_inputs(
        order::DesktopNative {
            launch: fixture_launch,
            code_executable: fixture_code_executable,
            registered: fixture_registered,
            paste_target: fixture_paste_target,
            paste_text: fixture_paste_text,
            clipboard_text: fixture_clipboard_text,
            clipboard_input: || fixture_input("clipboard-input.txt"),
            selection_input: |target| {
                ensure!(target.is_recording(), "Expected a recording target");
                fixture_input("selection-input.txt")
            },
        },
        fixture_clipboard,
        || {
            order_win::capture::select_from(|bounds| {
                let width = bounds.right - bounds.left;
                let height = bounds.bottom - bounds.top;
                Ok(order_win::capture::Frame {
                    bounds,
                    width,
                    height,
                    pixels: vec![0x32668c; (width * height) as usize],
                })
            })
        },
        isolated_search || isolated_command,
    );
    Ok(())
}

fn fixture_paste_target() -> Option<order_win::text_target::TextTarget> {
    command_profile::marked().ok()?;
    Some(order_win::text_target::TextTarget::recording(
        "Recording text field".into(),
    ))
}

fn fixture_paste_text(
    target: &order_win::text_target::TextTarget,
    _: isize,
    text: &str,
) -> Result<()> {
    write_delivery(json!({"kind": "paste", "target": target.label(), "text": text}))
}

fn fixture_clipboard_text(_: isize, text: &str) -> Result<()> {
    write_delivery(json!({"kind": "clipboard", "text": text}))
}

fn fixture_input(name: &str) -> Result<String> {
    let profile = command_profile::marked()?;
    record_profile_entry(
        &profile,
        "command-input-reads.jsonl",
        json!({ "source": name }),
    )?;
    let file = profile.join(name);
    let file = order_win::registered::CheckedPath::open_exact(&file, false)?;
    ensure!(
        file.file().metadata()?.len() <= 65_536,
        "Fixture text is too large"
    );
    let mut value = String::new();
    std::io::Read::read_to_string(&mut file.file(), &mut value)?;
    Ok(value)
}

fn write_delivery(entry: serde_json::Value) -> Result<()> {
    let profile = command_profile::marked()?;
    record_profile_entry(&profile, "command-deliveries.jsonl", entry)
}

fn record_profile_entry(
    profile: &std::path::Path,
    filename: &str,
    entry: serde_json::Value,
) -> Result<()> {
    let mut record = serde_json::to_vec(&entry)?;
    record.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(profile.join(filename))?
        .write_all(&record)?;
    Ok(())
}

fn fixture_registered(
    plan: &CommandPlan,
    cancelled: &AtomicBool,
) -> Result<order::RegisteredOutcome> {
    let profile = command_profile::marked()?;
    let root = profile.parent().context("Missing command fixture root")?;
    let entry = match plan {
        CommandPlan::Script {
            interpreter,
            script,
            args,
            cwd,
            ..
        } => {
            let reference = std::env::current_exe()?.with_file_name("command_fixture.exe");
            ensure!(
                interpreter == &command_profile::executable(root) && cwd.starts_with(root),
                "Expected the disposable Node.js fixture and working directory"
            );
            command_profile::check_script(root, script)?;
            let expected = std::fs::read(reference).context("Read the built command fixture")?;
            ensure!(
                expected
                    .windows(command_profile::MARKER.len())
                    .any(|bytes| bytes == command_profile::MARKER.as_bytes())
                    && std::fs::read(interpreter)? == expected,
                "The disposable interpreter must match the built fixture"
            );
            let result = order_win::registered::run_script(
                interpreter,
                args,
                Some(cwd),
                Duration::from_secs(3),
                cancelled,
            )?;
            return Ok(order::RegisteredOutcome::Script(result));
        }
        CommandPlan::App {
            executable,
            args,
            cwd,
        } => {
            json!({"kind": "app", "target": executable, "args": args, "cwd": cwd})
        }
        CommandPlan::Prompt(_) => {
            anyhow::bail!("The process fixture accepts app, script, and URL targets")
        }
        CommandPlan::Url(url) => {
            json!({"kind": "url", "target": url.as_str(), "args": [], "cwd": null})
        }
    };
    let mut record = serde_json::to_vec(&entry)?;
    record.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(profile.join("command-launches.jsonl"))?
        .write_all(&record)?;
    Ok(order::RegisteredOutcome::Launched)
}

fn fixture_profile() -> Result<PathBuf> {
    let roaming = PathBuf::from(std::env::var_os("APPDATA").context("fixture APPDATA")?);
    ensure!(
        roaming.join("order-test-profile").is_file(),
        "Expected a disposable profile"
    );
    Ok(roaming)
}

fn fixture_code_executable(configured: Option<&Path>) -> Result<PathBuf> {
    let roaming = fixture_profile()?;
    ensure!(
        roaming.join("order-native-fixture").is_file(),
        "Expected a recording fixture"
    );
    let executable = order_win::launch::code_executable(
        configured
            .context("Expected configured Code.exe")
            .map(Some)?,
    )?;
    ensure!(
        executable.starts_with(roaming.parent().context("Expected fixture root")?),
        "Code executable is outside the disposable fixture"
    );
    Ok(executable)
}

fn fixture_launch(operation: NativeOperation<'_>) -> Result<()> {
    let roaming = fixture_profile()?;
    if !roaming.join("order-native-fixture").is_file() {
        if let NativeOperation::OpenNote(uri) = operation {
            return fixture_open(uri);
        }
        anyhow::bail!("Native operation requires the recording fixture");
    }
    let entry = match operation {
        NativeOperation::Show(folder) => json!({"kind": "show", "target": folder}),
        NativeOperation::Code {
            executable,
            workspace,
        } => {
            json!({"kind": "code", "executable": executable, "target": workspace})
        }
        NativeOperation::CodeFile {
            executable,
            path,
            line,
        } => json!({"kind": "code-file", "executable": executable, "target": path, "line": line}),
        NativeOperation::RevealFile(path) => json!({"kind": "reveal", "target": path}),
        NativeOperation::OpenDocument(path) => json!({"kind": "document", "target": path}),
        NativeOperation::OpenWeb(url) => json!({"kind": "web", "target": url.as_str()}),
        NativeOperation::OpenMailto(url) => json!({"kind": "mailto", "target": url.as_str()}),
        NativeOperation::OpenNote(uri) => json!({"kind": "note", "target": uri}),
    };
    let mut record = serde_json::to_vec(&entry)?;
    record.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(roaming.join("native-launches.jsonl"))?
        .write_all(&record)?;

    if matches!(operation, NativeOperation::Show(_)) {
        let hold = roaming.join("native-show-hold");
        let deadline = Instant::now() + Duration::from_secs(25);
        while hold.is_file() {
            ensure!(
                Instant::now() < deadline,
                "Timed out waiting for the slow SHOW fixture"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        ensure!(
            !roaming.join("native-show-fail").is_file(),
            "Fixture could not open workspace"
        );
    }
    Ok(())
}

fn fixture_clipboard() -> Result<order_win::clipboard::Contents> {
    let roaming = fixture_profile()?;
    let root = roaming.parent().unwrap();
    let paths: Vec<String> =
        serde_json::from_slice(&std::fs::read(roaming.join("clipboard.json"))?)?;
    if paths.is_empty() {
        let bytes = match std::fs::read(roaming.join("clipboard.png")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(order_win::clipboard::Contents::Other);
            }
            Err(error) => return Err(error.into()),
        };
        let png = order_win::clipboard::image_bytes(bytes, true)?;
        return Ok(order_win::clipboard::Contents::Image(png));
    }
    let mut files = vec![];
    for p in paths {
        let path = root.join(p).canonicalize()?;
        ensure!(
            path.starts_with(root.canonicalize()?),
            "Path outside disposable fixture"
        );
        files.push(path);
    }
    Ok(order_win::clipboard::Contents::Files(files))
}
