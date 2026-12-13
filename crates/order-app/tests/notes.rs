use anyhow::{bail, Result};
use chrono::{Days, NaiveDate, NaiveDateTime};
use order_app::notes::{
    obsidian::ObsidianNotes, NoteAction, NoteHandoff, NoteOpenTarget, NoteRequest, NoteService,
    TaskSelection, Written,
};
use order_core::{assets::AssetInput, settings::Settings, DailyNotes};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::TempDir;

struct Fixture {
    tmp: TempDir,
    vault: PathBuf,
    registry: PathBuf,
    now: NaiveDateTime,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("notes 日本語 #1");
        fs::create_dir_all(vault.join(".obsidian")).unwrap();
        let registry = tmp.path().join("obsidian.json");
        fs::write(
            &registry,
            serde_json::json!({"vaults": {"test": {"path": vault}}}).to_string(),
        )
        .unwrap();
        let now = NaiveDate::from_ymd_opt(2026, 1, 1)
            .unwrap()
            .and_hms_opt(23, 59, 0)
            .unwrap();
        Self {
            tmp,
            vault,
            registry,
            now,
        }
    }

    fn service(
        &self,
        publish: impl Fn(&Path, &Path, &Path, bool) -> Result<()> + Send + Sync + 'static,
    ) -> NoteService {
        NoteService::new(ObsidianNotes::new(
            self.registry.clone(),
            self.tmp.path().join("transactions"),
            publish,
        ))
    }

    fn asset(&self, id: &str, name: &str, data: &str, image: bool) -> AssetInput {
        let path = self.tmp.path().join(id);
        fs::write(&path, data).unwrap();
        AssetInput {
            id: id.into(),
            path,
            name: name.into(),
            image,
            directory: false,
        }
    }

    fn task(&self, cfg: &Settings) -> (String, TaskSelection) {
        let scan = self.service(publish).task_scan(cfg, self.now).unwrap();
        let mut recent = (scan.read)().unwrap();
        let id = recent.rows.remove(0).id;
        let selected = recent.selections.remove(&id).unwrap();
        (id, selected)
    }
}

fn publish(note: &Path, candidate: &Path, backup: &Path, exists: bool) -> Result<()> {
    if exists {
        fs::rename(note, backup)?;
    }
    fs::rename(candidate, note)?;
    Ok(())
}

fn request(id: &str, action: NoteAction, assets: &[AssetInput]) -> NoteRequest {
    NoteRequest {
        submission_id: id.into(),
        action,
        attachments: assets.iter().map(|asset| asset.id.clone()).collect(),
        handoff: NoteHandoff::Save,
    }
}

fn write(
    service: &NoteService,
    cfg: &Settings,
    req: NoteRequest,
    now: NaiveDateTime,
    assets: &[AssetInput],
) -> Result<Written> {
    let submitted = service.bind(req, now, |_| panic!("unexpected task lookup"))?;
    submitted.write(cfg, assets)
}

#[test]
fn note_with_colliding_asset_names_recovers_original_date_and_settings_after_interruption() {
    let f = Fixture::new();
    let cfg = Settings::parse(
        r#"
        [vault]
        attachment_folder = "media"
        [actions.note]
        heading = "Journal"
    "#,
    )
    .unwrap();
    let path = f.vault.join("2026-01-01.md");
    fs::write(&path, "# Original\r\n").unwrap();
    let media = f.vault.join("media");
    fs::create_dir(&media).unwrap();
    fs::write(media.join("same.png"), "existing").unwrap();
    let assets = [
        f.asset("first", "same.png", "image", true),
        f.asset("second", "same.png", "file", false),
    ];
    let interrupted = AtomicBool::new(false);
    let service = f.service(move |note, candidate, backup, exists| {
        if exists && !interrupted.swap(true, Ordering::SeqCst) {
            fs::rename(note, backup)?;
            bail!("simulated interruption between replacements");
        }
        publish(note, candidate, backup, exists)
    });
    let body = "## Excerpt\n\n[Source](https://example.test/)\n\n```txt\ncontent";
    let req = request("capture", NoteAction::Capture(body.into()), &assets);
    assert!(write(&service, &cfg, req.clone(), f.now, &assets).is_err());
    assert!(!path.exists());
    assert_eq!(
        fs::read_to_string(media.join("same 1.png")).unwrap(),
        "image"
    );
    assert_eq!(
        fs::read_to_string(media.join("same 2.png")).unwrap(),
        "file"
    );

    let next_day = f.now + chrono::Duration::minutes(2);
    let other = request("other", NoteAction::Capture("A later draft".into()), &[]);
    write(&service, &cfg, other, next_day, &[]).unwrap();

    let other_vault = f.tmp.path().join("different vault");
    fs::create_dir_all(other_vault.join(".obsidian")).unwrap();
    let mut moved = cfg.clone();
    moved.vault.path = other_vault.to_string_lossy().into_owned();
    let error = write(&service, &moved, req.clone(), next_day, &[])
        .err()
        .unwrap();
    assert!(error.to_string().contains("attachments"));
    let error = write(&service, &moved, req.clone(), next_day, &assets)
        .err()
        .unwrap();
    assert!(error.to_string().contains("vault changed"));
    // A fresh service also checks other vaults' receipts without an in-memory plan.
    let fresh = f.service(publish);
    let error = write(&fresh, &moved, req.clone(), next_day, &assets)
        .err()
        .unwrap();
    assert!(error.to_string().contains("vault changed"));
    assert!(!other_vault.join("2026-01-02.md").exists());

    let newer = Settings::parse(
        r#"
        [vault]
        daily_folder = "new-notes"
        attachment_folder = "new-media"
        [actions.note]
        heading = "Other heading"
    "#,
    )
    .unwrap();
    write(&service, &newer, req.clone(), next_day, &assets).unwrap();
    write(&service, &newer, req, next_day, &assets).unwrap();
    let note = fs::read_to_string(path).unwrap();
    assert!(note.starts_with("# Original\r\n\r\n## Journal\r\n2026-01-01 23:59"));
    assert!(note.contains("### Excerpt\r\n\r\n[Source](https://example.test/)"));
    assert!(note.contains("```txt\r\ncontent\r\n```\r\n\r\n![[same 1.png]]\r\n[[same 2.png]]"));
    assert_eq!(note.matches("2026-01-01 23:59").count(), 1);
    assert_eq!(fs::read_dir(media).unwrap().count(), 3);
    assert!(!f.vault.join("new-notes").exists());
    assert!(!f.vault.join("new-media").exists());
}

#[test]
fn todo_and_done_preserve_template_attachment_title_and_handoff() {
    let f = Fixture::new();
    let service = f.service(publish);
    let cfg = Settings::parse(
        "[vault]\ndaily_folder='journal'\ndaily_template='model'\n\
         [actions.todo]\nheading='Todo list'\nline='- [ ] #tag {text}'\n\
         [actions.done]\nstamp=' ({time})'",
    )
    .unwrap();
    fs::write(
        f.vault.join("model.md"),
        "# {{title}}\n\n## Todo list\n\n## Later\n",
    )
    .unwrap();
    let todo = [f.asset("txt", "test.txt", "content", false)];
    let mut req = request("todo", NoteAction::Todo(String::new()), &todo);
    req.handoff = NoteHandoff::SaveAndOpen;
    let path = f.vault.join("journal/2026-01-01.md");
    let (message, warning) = write(&service, &cfg, req.clone(), f.now, &todo)
        .unwrap()
        .finish(|target| {
            let NoteOpenTarget::Uri(uri) = target else {
                panic!("expected Obsidian URI, got {target:?}");
            };
            assert!(uri.contains("%23") && uri.contains("%20") && !uri.contains('+'));
            assert!(uri.ends_with("2026-01-01.md"));
            assert!(fs::read_to_string(&path)?.contains("- [ ] #tag test.txt\n    [[test.txt]]"));
            bail!("no protocol handler")
        })
        .unwrap();
    assert!(
        warning
            && message.contains("Added to 2026-01-01")
            && message.contains("no protocol handler")
    );

    write(&service, &cfg, req, f.now + Days::new(1), &todo).unwrap();
    let done = [f.asset("pdf", "summary.pdf", "summary", false)];
    let req = request("done", NoteAction::LogDone(String::new()), &done);
    write(&service, &cfg, req, f.now, &done).unwrap();
    let note = fs::read_to_string(path).unwrap();
    assert!(note.starts_with("# 2026-01-01"));
    assert_eq!(note.matches("#tag").count(), 1);
    assert!(note.contains("- [x] summary.pdf (23:59)\n    [[summary.pdf]]"));
    assert!(!f.vault.join("journal/2026-01-02.md").exists());
}

#[test]
fn failed_write_before_publication_keeps_the_original_date_when_settings_are_corrected() {
    let f = Fixture::new();
    let service = f.service(publish);
    let mut cfg = Settings::parse("[vault]\ndaily_template='missing'").unwrap();
    let req = request("todo", NoteAction::Todo("draft".into()), &[]);
    assert!(write(&service, &cfg, req.clone(), f.now, &[]).is_err());
    cfg.vault.daily_template = Some("fixed".into());
    fs::write(f.vault.join("fixed.md"), "# fixed template\n").unwrap();
    write(&service, &cfg, req, f.now + Days::new(1), &[]).unwrap();
    let note = fs::read_to_string(f.vault.join("2026-01-01.md")).unwrap();
    assert!(note.starts_with("# fixed template"));
    assert!(note.contains("- [ ] draft"));
    assert!(!f.vault.join("2026-01-02.md").exists());
}

#[test]
fn selected_done_stamps_the_original_note_and_commits_its_comment_once() {
    let f = Fixture::new();
    let cfg = Settings::parse("[actions.done]\nstamp=' ({date} {time})'").unwrap();
    let path = f.vault.join("2025-12-31.md");
    fs::write(
        &path,
        "## Tasks\r\n- [ ] older\r\n- [ ] selected ^row-id\r\n    details\r\n",
    )
    .unwrap();
    let (id, selected) = f.task(&cfg);
    let interrupted = AtomicBool::new(false);
    let service = f.service(move |note, candidate, backup, exists| {
        publish(note, candidate, backup, exists)?;
        if !interrupted.swap(true, Ordering::SeqCst) {
            bail!("simulated lost acknowledgement");
        }
        Ok(())
    });
    let mut req = request(
        "done",
        NoteAction::Complete {
            id: id.clone(),
            comment: Some("First line\nSecond line".into()),
        },
        &[],
    );
    req.handoff = NoteHandoff::SaveAndOpen;
    let bound = service
        .bind(req.clone(), f.now, |token| {
            assert_eq!(token, id);
            Ok(selected.clone())
        })
        .unwrap();
    assert!(bound.write(&cfg, &[]).is_err());
    // The successful replacement removed the task from subsequent picker rows.
    write(&service, &cfg, req, f.now + Days::new(1), &[])
        .unwrap()
        .finish(|target| {
            let NoteOpenTarget::Uri(uri) = target else {
                panic!("expected Obsidian URI, got {target:?}");
            };
            assert!(uri.ends_with("2025-12-31.md"));
            Ok(())
        })
        .unwrap();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "## Tasks\r\n- [ ] older\r\n- [x] selected (2026-01-01 23:59) ^row-id\r\n    > First line\r\n    > Second line\r\n\r\n    details\r\n"
    );
}

#[test]
fn recurring_and_stale_selections_leave_the_existing_note_untouched() {
    let f = Fixture::new();
    let cfg = Settings::default();
    fs::write(
        f.vault.join(".obsidian/community-plugins.json"),
        r#"["obsidian-tasks-plugin"]"#,
    )
    .unwrap();
    let service = f.service(publish);
    let path = f.vault.join("2026-01-01.md");
    let original = "- [ ] walk 🔁 every day\n";
    fs::write(&path, original).unwrap();
    let (id, selected) = f.task(&cfg);
    let complete = |id| NoteAction::Complete {
        id,
        comment: Some("Walked".into()),
    };
    let bound = service
        .bind(
            request("recurring", complete(id.clone()), &[]),
            f.now,
            |_| Ok(selected.clone()),
        )
        .unwrap();
    let written = bound.write(&cfg, &[]).unwrap();
    assert!(!written.wrote && written.open.is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);

    let changed = "- [ ] stretch 🔁 every day\n";
    fs::write(&path, changed).unwrap();
    let bound = service
        .bind(request("stale", complete(id), &[]), f.now, |_| {
            Ok(selected.clone())
        })
        .unwrap();
    assert!(bound.write(&cfg, &[]).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}

#[test]
fn interrupted_completion_leaves_an_ambiguous_task_untouched_on_retry() {
    let f = Fixture::new();
    let cfg = Settings::default();
    let path = f.vault.join("2026-01-01.md");
    let task = "before\n- [ ] selected\nafter\n";
    fs::write(&path, task).unwrap();
    let (id, selected) = f.task(&cfg);
    let called = AtomicBool::new(false);
    let service = f.service(move |_, _, _, _| {
        assert!(
            !called.swap(true, Ordering::SeqCst),
            "published an ambiguous task"
        );
        bail!("simulated sharing violation before replacement");
    });
    let req = request(
        "done",
        NoteAction::Complete {
            id,
            comment: Some("No partial comment".into()),
        },
        &[],
    );
    let bound = service
        .bind(req.clone(), f.now, |_| Ok(selected.clone()))
        .unwrap();
    assert!(bound.write(&cfg, &[]).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), task);
    let changed = task.repeat(2);
    fs::write(&path, &changed).unwrap();
    let error = write(&service, &cfg, req, f.now, &[]).err().unwrap();
    assert!(format!("{error:#}").contains("ambiguous"));
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}

#[test]
fn answer_save_uses_its_existing_heading_and_receipt_id() {
    let f = Fixture::new();
    let cfg = Settings::parse("[actions.ask]\nsave_heading='Answers'").unwrap();
    let service = f.service(publish);
    for _ in 0..2 {
        let message = service
            .save_answer(&cfg, "answer", "# Heading\n\n**Markdown**", f.now)
            .unwrap();
        assert_eq!(message, "Saved to 2026-01-01.md · Answers");
    }
    assert_eq!(
        fs::read_to_string(f.vault.join("2026-01-01.md")).unwrap(),
        "## Answers\n### Heading\n\n**Markdown**\n"
    );
    let note = DailyNotes::load(&f.vault, &cfg.vault)
        .unwrap()
        .note(f.now)
        .unwrap();
    assert!(note
        .submission_record(&f.tmp.path().join("transactions"), "chat-answer-20260101")
        .unwrap()
        .exists());
}

#[test]
fn explicit_vault_remains_available_when_automatic_selection_is_ambiguous() {
    let f = Fixture::new();
    fs::write(
        &f.registry,
        serde_json::json!({"vaults": {"a": {"path": f.vault}, "b": {"path": "another"}}})
            .to_string(),
    )
    .unwrap();
    let mut cfg = Settings::default();
    let service = f.service(publish);
    let req = request(
        "draft",
        NoteAction::Capture("Can use explicit vault".into()),
        &[],
    );
    let error = write(&service, &cfg, req.clone(), f.now, &[])
        .err()
        .unwrap();
    assert!(error.to_string().contains("2 registered"));
    cfg.vault.path = f.vault.to_string_lossy().into_owned();
    write(&service, &cfg, req, f.now, &[]).unwrap();
    assert!(f.vault.join("2026-01-01.md").exists());
}

#[test]
fn plain_markdown_custom_template_and_default_app_open_work_without_obsidian() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("plain");
    fs::create_dir_all(&folder).unwrap();
    let missing_registry = tmp.path().join("no-obsidian.json");
    let service = NoteService::new(ObsidianNotes::new(
        missing_registry,
        tmp.path().join("tx"),
        publish,
    ));
    let mut cfg = Settings::parse(
        r####"
        [vault]
        kind = "markdown"
        daily_folder = "daily"
        daily_format = "YYYY/YYYY-MM-DD"
        link_style = "markdown"
        image_embed = "base64"
        note_template = "### {time}\n{text}"
        open_with = "default-app"
    "####,
    )
    .unwrap();
    cfg.vault.path = folder.to_string_lossy().into_owned();
    let now = NaiveDate::from_ymd_opt(2026, 12, 13)
        .unwrap()
        .and_hms_opt(14, 5, 0)
        .unwrap();
    let mut req = request("cap", NoteAction::Capture("Standalone note".into()), &[]);
    req.handoff = NoteHandoff::SaveAndOpen;
    let written = write(&service, &cfg, req, now, &[]).unwrap();
    let expected = folder.join("daily/2026/2026-12-13.md");
    written
        .finish(|target| {
            let NoteOpenTarget::Document(path) = target else {
                panic!("expected Document target, got {target:?}");
            };
            assert_eq!(path, dunce::canonicalize(&expected).unwrap());
            Ok(())
        })
        .unwrap();
    let text = fs::read_to_string(&expected).unwrap();
    assert!(text.contains("## Captured\n### 14:05\nStandalone note"), "{text}");
}
