use anyhow::{ensure, Context, Result};
use chrono::{NaiveDate, NaiveDateTime};
use order_app::notes::{
    CaptureTarget, NoteAction, NoteHandoff, NoteProvider, NoteRequest, NoteService, NoteSubmission,
    RecentTasks, TaskScan, TaskSelection, Written,
};
use order_core::{catalog::TaskRow, settings::Settings};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct MemoryNotes(Arc<Mutex<Vec<String>>>);

fn written(message: String) -> Written {
    Written {
        message,
        warning: false,
        open: None,
        wrote: true,
    }
}

impl NoteProvider for MemoryNotes {
    fn bind(
        &self,
        request: NoteRequest,
        _: NaiveDateTime,
        resolve: &mut dyn FnMut(&str) -> Result<TaskSelection>,
    ) -> Result<NoteSubmission> {
        let summary = match request.action {
            NoteAction::Todo(text) => format!("todo {text}"),
            NoteAction::LogDone(text) => format!("log {text}"),
            NoteAction::Complete { id, comment } => {
                let selected = resolve(&id)?;
                let task = selected.get::<u32>().context("Missing task identity")?;
                format!("complete {task} {}", comment.unwrap_or_default())
            }
            NoteAction::Capture(text) => format!("note {text}"),
        };
        let events = Arc::clone(&self.0);
        Ok(NoteSubmission::new(move |_, assets| {
            ensure!(assets.is_empty());
            events.lock().unwrap().push(summary.clone());
            Ok(written(summary))
        }))
    }

    fn capture_target(&self, _: &Settings, at: NaiveDateTime) -> Result<CaptureTarget> {
        let destination = format!("Notebook · {}", at.date());
        let events = Arc::clone(&self.0);
        Ok(CaptureTarget::new(
            destination.clone(),
            move |_, id, text| {
                events
                    .lock()
                    .unwrap()
                    .push(format!("{destination} {id} {text}"));
                Ok(written(destination.clone()))
            },
        ))
    }

    fn save_answer(&self, _: &Settings, turn: &str, raw: &str, _: NaiveDateTime) -> Result<String> {
        self.0.lock().unwrap().push(format!("answer {turn} {raw}"));
        Ok("Answer stored".to_owned())
    }

    fn task_scan(&self, _: &Settings, at: NaiveDateTime) -> Result<TaskScan> {
        Ok(TaskScan {
            watch_files: Default::default(),
            read: Box::new(move || {
                Ok(RecentTasks {
                    rows: vec![TaskRow {
                        id: "picker-row".into(),
                        text: "Read".into(),
                        date: at.date().to_string(),
                        line: 0,
                        recurring: false,
                    }],
                    selections: BTreeMap::from([("picker-row".into(), TaskSelection::new(24_u32))]),
                })
            }),
        })
    }
}

#[test]
fn provider_owns_task_identity_and_reviewed_script_destination() {
    let provider = MemoryNotes::default();
    let events = Arc::clone(&provider.0);
    let notes = NoteService::new(provider);
    let cfg = Settings::default();
    let at = NaiveDate::from_ymd_opt(2026, 12, 13)
        .unwrap()
        .and_hms_opt(8, 0, 0)
        .unwrap();
    let scan = notes.task_scan(&cfg, at).unwrap();
    assert!(scan.watch_files.is_empty());
    let mut tasks = (scan.read)().unwrap();
    let complete = NoteAction::Complete {
        id: tasks.rows.remove(0).id,
        comment: Some("Reviewed".into()),
    };
    for action in [
        NoteAction::Todo("Read".into()),
        complete,
        NoteAction::Capture("Meeting".into()),
    ] {
        let submission = notes
            .bind(
                NoteRequest {
                    submission_id: "draft".into(),
                    attachments: vec![],
                    handoff: NoteHandoff::Save,
                    action,
                },
                at,
                |id| tasks.selections.remove(id).context("No such task"),
            )
            .unwrap();
        assert!(submission.write(&cfg, &[]).unwrap().wrote);
    }
    let destination = notes.capture_target(&cfg, at).unwrap();
    assert_eq!(destination.label(), "Notebook · 2026-12-13");
    destination.write(&cfg, "run-id", "stdout").unwrap();
    notes.save_answer(&cfg, "answer-id", "summary", at).unwrap();
    assert_eq!(
        *events.lock().unwrap(),
        [
            "todo Read",
            "complete 24 Reviewed",
            "note Meeting",
            "Notebook · 2026-12-13 run-id stdout",
            "answer answer-id summary"
        ]
    );
}
