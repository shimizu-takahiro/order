use super::*;
use crate::registered::{launch_registered, RegisteredOutcome};
use order_app::{
    commands::CommandPlan,
    notes::{obsidian::ObsidianNotes, NoteService},
};
use order_core::settings::Settings;
use std::{cell::RefCell, fs, path::Path, sync::atomic::AtomicBool};
use tempfile::TempDir;

const SAMPLE: &str = "こんにちは 🐈";
const STDERR: &str = "fixture standard error";
const MARKER: &str = ".order-script-output-test";
const CHILD_TEST: &str = "registered::output::tests::fixture_process";

#[test]
fn fixture_process() {
    let program = std::env::current_exe().unwrap();
    if program.file_name().and_then(|name| name.to_str()) != Some("node.exe") {
        return;
    }
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(
        dunce::canonicalize(program.parent().unwrap()).unwrap(),
        dunce::canonicalize(&cwd).unwrap()
    );
    let mode = fs::read_to_string(cwd.join(MARKER)).unwrap();
    println!("{SAMPLE}");
    eprintln!("{STDERR}");
    match mode.as_str() {
        "fail" => std::process::exit(7),
        "flood" => println!("{}", "x".repeat(65536)),
        "normal" => {}
        _ => panic!("Unknown script output fixture mode"),
    }
}

fn script(mode: &str, output: CommandOutput, cancelled: bool) -> ScriptOutput {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join(MARKER), mode).unwrap();
    let interpreter = temp.path().join("node.exe");
    let program = std::env::current_exe().unwrap();
    if fs::hard_link(&program, &interpreter).is_err() {
        fs::copy(program, &interpreter).unwrap();
    }
    let plan = CommandPlan::Script {
        interpreter,
        script: temp.path().join(MARKER),
        args: ["--exact", CHILD_TEST, "--nocapture"]
            .map(str::to_owned)
            .into(),
        cwd: temp.path().to_owned(),
        output,
    };
    let RegisteredOutcome::Script(result) =
        launch_registered(&plan, &AtomicBool::new(cancelled)).unwrap()
    else {
        panic!("Expected a completed fixture script");
    };
    result
}

#[derive(Default)]
struct Recording {
    writes: RefCell<Vec<(CommandOutput, String)>>,
    note: Option<Notes>,
}

impl Recording {
    fn record(&self, destination: CommandOutput, text: &str) -> Result<()> {
        self.writes
            .borrow_mut()
            .push((destination, text.to_owned()));
        Ok(())
    }
}

impl OutputSink for Recording {
    fn clipboard(&self, text: &str) -> Result<()> {
        self.record(CommandOutput::Clipboard, text)
    }

    fn paste(&self, target: &TextTarget, text: &str) -> Result<()> {
        assert!(target.is_recording());
        assert_eq!(target.label(), "Recording text field");
        self.record(CommandOutput::Paste, text)
    }

    fn prompt(&self, text: &str) -> Result<()> {
        self.record(CommandOutput::Prompt, text)
    }

    fn note(&self, target: &CaptureTarget, text: &str) -> Result<()> {
        let notes = self.note.as_ref().unwrap();
        target.write(&notes.settings, &notes.id, text)?;
        self.record(CommandOutput::Note, text)
    }
}

struct Notes {
    root: TempDir,
    settings: Settings,
    service: NoteService,
    id: String,
}

impl Notes {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join(".obsidian")).unwrap();
        let mut settings = Settings::default();
        settings.vault.path = root.path().to_string_lossy().into_owned();
        let service = NoteService::new(ObsidianNotes::new(
            root.path().join("obsidian.json"),
            root.path().join("state"),
            order_win::publish_note,
        ));
        Self {
            root,
            settings,
            service,
            id: uuid::Uuid::new_v4().to_string(),
        }
    }

    fn target(&self) -> CaptureTarget {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 13)
            .unwrap()
            .and_hms_opt(8, 0, 0)
            .unwrap();
        self.service.capture_target(&self.settings, at).unwrap()
    }

    fn path(&self) -> std::path::PathBuf {
        self.root.path().join("2026-12-13.md")
    }
}

fn check_script(destination: CommandOutput, delivery: Delivery, sink: &Recording) {
    let result = script("normal", destination, false);
    assert!(matches!(result.end, ScriptEnd::Exited(status) if status.success()));
    assert!(result.stdout.contains(SAMPLE));
    assert!(result.stderr.contains(STDERR));
    delivery.completed(&result, sink).unwrap();
    assert_eq!(*sink.writes.borrow(), [(destination, result.stdout)]);
}

#[test]
fn successful_script_copies_stdout_to_the_clipboard_adapter() {
    check_script(
        CommandOutput::Clipboard,
        Delivery::Clipboard,
        &Recording::default(),
    );
}

#[test]
fn successful_script_sends_stdout_to_the_reviewed_paste_adapter() {
    let target = TextTarget::recording("Recording text field".into());
    check_script(
        CommandOutput::Paste,
        Delivery::Paste(Some(target)),
        &Recording::default(),
    );
}

#[test]
fn successful_script_sends_stdout_to_the_new_prompt_adapter() {
    check_script(
        CommandOutput::Prompt,
        Delivery::Prompt,
        &Recording::default(),
    );
}

#[test]
fn successful_script_appends_stdout_to_the_reviewed_daily_note() {
    let note = Notes::new();
    let path = note.path();
    fs::write(&path, "Existing note\n").unwrap();
    let delivery = Delivery::Note(Ok(note.target()));
    let sink = Recording {
        note: Some(note),
        ..Recording::default()
    };
    check_script(CommandOutput::Note, delivery, &sink);
    let saved = fs::read_to_string(path).unwrap();
    assert!(saved.contains("Existing note"));
    assert!(saved.contains(SAMPLE));
    assert!(!saved.contains(STDERR));
}

#[test]
fn output_stays_local_on_failure_cancellation_truncation_or_missing_target() {
    let sink = Recording::default();
    let failed = script("fail", CommandOutput::Clipboard, false);
    assert!(failed.stdout.contains(SAMPLE));
    assert!(matches!(failed.end, ScriptEnd::Exited(status) if status.code() == Some(7)));
    Delivery::Clipboard.completed(&failed, &sink).unwrap();
    let cancelled = script("normal", CommandOutput::Prompt, true);
    assert!(matches!(cancelled.end, ScriptEnd::Cancelled));
    Delivery::Prompt.completed(&cancelled, &sink).unwrap();
    let truncated = script("flood", CommandOutput::Clipboard, false);
    assert!(truncated.truncated);
    assert!(Delivery::Clipboard.completed(&truncated, &sink).is_err());
    let mut successful = script("normal", CommandOutput::Paste, false);
    assert!(Delivery::Paste(None).completed(&successful, &sink).is_err());
    assert!(successful.stdout.contains(SAMPLE));
    successful.stdout.clear();
    assert!(Delivery::Clipboard.completed(&successful, &sink).is_err());
    assert!(sink.writes.borrow().is_empty());
}

#[test]
fn changed_note_destination_leaves_stdout_available_without_writing() {
    let mut note = Notes::new();
    let target = note.target();
    note.settings.vault.daily_folder = Some("redirected".into());
    let original = note.path();
    let redirected = note.root.path().join(Path::new("redirected/2026-12-13.md"));
    let result = script("normal", CommandOutput::Note, false);
    let sink = Recording {
        note: Some(note),
        ..Recording::default()
    };
    assert!(Delivery::Note(Ok(target))
        .completed(&result, &sink)
        .is_err());
    assert!(result.stdout.contains(SAMPLE));
    assert!(!original.exists());
    assert!(!redirected.exists());
    assert!(sink.writes.borrow().is_empty());
}
