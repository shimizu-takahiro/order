use chrono::NaiveDateTime;
use order_core::{DailyNote, Edit};
use order_win::apply;
use std::{fs, path::Path};
fn fixture() -> (tempfile::TempDir, DailyNote) {
    let tmp = tempfile::tempdir().unwrap();
    let v = tmp.path().join("日本語 vault");
    fs::create_dir_all(v.join(".obsidian")).unwrap();
    fs::create_dir_all(v.join("_templates")).unwrap();
    fs::write(
        v.join(".obsidian/daily-notes.json"),
        r#"{"folder":"20_Daily","format":"YYYY/YYYY-MM-DD","template":"_templates/daily"}"#,
    )
    .unwrap();
    fs::write(
        v.join("_templates/daily.md"),
        "\u{feff}---\r\ndate: {{date:YYYY-MM-DD}}\r\n---\r\n## Tasks\r\n\r\n## Captured\r\n",
    )
    .unwrap();
    let d = DailyNote::resolve(
        &v,
        NaiveDateTime::parse_from_str("2026-12-09 16:20:00", "%F %T").unwrap(),
    )
    .unwrap();
    (tmp, d)
}
#[test]
fn template_path_retry_and_exact_bytes() {
    let (tmp, d) = fixture();
    let state = tmp.path().join("state");
    assert_eq!(d.relative, Path::new("20_Daily/2026/2026-12-09.md"));
    for _ in 0..2 {
        apply(&d, &state, "id", "Tasks", Edit::Todo("日本語\nsecond")).unwrap();
    }
    let task = d.tasks().unwrap().pop().unwrap();
    apply(&d, &state, "checked", "Tasks", Edit::Complete(&task)).unwrap();
    assert_eq!(fs::read_to_string(d.path()).unwrap(),"\u{feff}---\r\ndate: 2026-12-09\r\n---\r\n## Tasks\r\n- [x] 日本語\r\n    second\r\n\r\n## Captured\r\n");
    assert!(apply(&d, &state, "id", "Tasks", Edit::Todo("different")).is_err());
}
#[test]
fn stale_same_length_and_duplicate_rows() {
    let (tmp, d) = fixture();
    let state = tmp.path().join("state");
    fs::create_dir_all(d.path().parent().unwrap()).unwrap();
    let note = "## Tasks\n- [ ] abc\n- [ ] abc\n- [ ] abc\n- [ ] abc\n~~~\n- [ ] sample\n~~~\n";
    fs::write(d.path(), note).unwrap();
    let rows = d.tasks().unwrap();
    assert_eq!(rows.len(), 4);
    fs::write(d.path(), note.replace("sample", "edited")).unwrap();
    assert!(apply(&d, &state, "stale", "Tasks", Edit::Complete(&rows[1])).is_err());
    assert!(!fs::read_to_string(d.path()).unwrap().contains("[x]"));
}

#[test]
fn stale_completion_does_not_recreate_a_deleted_note_folder() {
    let (tmp, d) = fixture();
    let state = tmp.path().join("state");
    apply(&d, &state, "add", "Tasks", Edit::Todo("vanished")).unwrap();
    let row = d.tasks().unwrap().remove(0);
    let note = d.path();
    fs::remove_file(&note).unwrap();
    fs::remove_dir(note.parent().unwrap()).unwrap();
    assert!(apply(&d, &state, "complete", "Tasks", Edit::Complete(&row)).is_err());
    assert!(!note.parent().unwrap().exists());
}
#[test]
fn concurrent_first_creation() {
    let (tmp, d) = fixture();
    let state = tmp.path().join("state");
    std::thread::scope(|scope| {
        for id in ["first", "second"] {
            let state = &state;
            let d = &d;
            scope.spawn(move || apply(d, state, id, "Tasks", Edit::Todo(id)).unwrap());
        }
    });
    assert_eq!(d.tasks().unwrap().len(), 2);
}
#[test]
fn locked_destination_can_be_retried() {
    use std::os::windows::fs::OpenOptionsExt;
    let (tmp, d) = fixture();
    let state = tmp.path().join("state");
    apply(&d, &state, "one", "Tasks", Edit::Todo("one")).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(d.path())
        .unwrap();
    assert!(apply(&d, &state, "two", "Tasks", Edit::Todo("two")).is_err());
    assert_eq!(d.tasks().unwrap().len(), 1);
    drop(lock);
    for _ in 0..2 {
        apply(&d, &state, "two", "Tasks", Edit::Todo("two")).unwrap();
    }
    assert_eq!(d.tasks().unwrap().len(), 2);
}
#[test]
fn rejects_escape_and_locale_tokens() {
    let (_tmp, d) = fixture();
    for format in ["../outside", "MMMM", "YYYYYY"] {
        fs::write(
            d.vault.join(".obsidian/daily-notes.json"),
            serde_json::json!({"format":format}).to_string(),
        )
        .unwrap();
        assert!(DailyNote::resolve(&d.vault, chrono::Local::now().naive_local()).is_err());
    }
}
