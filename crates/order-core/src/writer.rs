use crate::{
    assets::{self, AssetInput, AssetOptions, Phase},
    vault::{
        append_markdown, append_markdown_with_links, append_with_style, complete_with_style,
        within, DailyNote, TaskRef,
    },
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize)]
pub enum Edit<'a> {
    Attached {
        text: &'a str,
        checked: bool,
        assets: &'a [AssetInput],
        options: &'a AssetOptions,
    },
    Todo(&'a str),
    Markdown(&'a str),
    LogDone(&'a str),
    Complete(&'a TaskRef),
    CompleteStamped(&'a TaskRef, &'a str),
    MarkdownWithAssets {
        text: &'a str,
        assets: &'a [AssetInput],
        options: &'a AssetOptions,
    },
    CompleteWithComment {
        task: &'a TaskRef,
        stamp: &'a str,
        comment: &'a str,
    },
}

impl<'a> Edit<'a> {
    fn assets(&self) -> Option<(&'a [AssetInput], &'a AssetOptions)> {
        match *self {
            Self::Attached {
                assets, options, ..
            }
            | Self::MarkdownWithAssets {
                assets, options, ..
            } => Some((assets, options)),
            _ => None,
        }
    }

    fn selected_task(&self) -> Option<&'a TaskRef> {
        match *self {
            Self::Complete(task)
            | Self::CompleteStamped(task, _)
            | Self::CompleteWithComment { task, .. } => Some(task),
            _ => None,
        }
    }
}
pub(crate) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
impl DailyNote {
    pub fn submission_record(&self, state: &Path, id: &str) -> Result<PathBuf> {
        ensure!(
            !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
            "invalid submission ID"
        );
        Ok(state
            .join(hash(self.vault.to_string_lossy().as_bytes()))
            .join(format!("submission-{id}.json")))
    }

    /// Recognize a prior publication after the app's in-memory plan was retired.
    pub fn submission_recorded_in_other_vault(&self, state: &Path, id: &str) -> Result<bool> {
        let current = self.submission_record(state, id)?;
        let entries = match fs::read_dir(state) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if Some(path.as_path()) == current.parent() || !entry.file_type()?.is_dir() {
                continue;
            }
            let record = path.join(current.file_name().unwrap());
            if record.try_exists()? || assets::receipt_path(&record).try_exists()? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn digest(path: &Path) -> Result<Option<String>> {
    Ok(read(path)?.as_deref().map(hash))
}

#[derive(Serialize, Deserialize)]
struct Journal {
    intent: String,
    before: Option<String>,
    after: String,
    candidate: PathBuf,
    backup: PathBuf,
    complete: bool,
    #[serde(default)]
    notice: Option<String>,
    /// The note this submission publishes. Older journals lack it.
    #[serde(default)]
    note: Option<PathBuf>,
}
impl Journal {
    fn save(&self, file: &Path) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(file.parent().unwrap())?;
        tmp.write_all(&serde_json::to_vec(self)?)?;
        tmp.as_file().sync_all()?;
        tmp.persist(file)?;
        Ok(())
    }
}

/// The backup of an incomplete submission for this note, if one is still on disk.
fn unfinished(state: &Path, note: &Path) -> Result<Option<PathBuf>> {
    for entry in fs::read_dir(state)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !(name.starts_with("submission-") && name.ends_with(".json")) {
            continue;
        }
        let Ok(tx) = serde_json::from_slice::<Journal>(&fs::read(&path)?) else {
            continue;
        };
        if !tx.complete && tx.note.as_deref() == Some(note) && tx.backup.try_exists()? {
            return Ok(Some(tx.backup));
        }
    }
    Ok(None)
}
/// Reuse the same submission ID on retry. The state folder must be stable across launches.
pub fn apply_with_publisher(
    daily: &DailyNote,
    state: &Path,
    id: &str,
    heading: &str,
    edit: Edit<'_>,
    publish: impl Fn(&Path, &Path, &Path, bool) -> Result<()>,
) -> Result<Option<String>> {
    write_note(daily, state, id, heading, edit, publish, |file, bytes| {
        Ok(file.write_all(bytes)?)
    })
}

fn write_note(
    daily: &DailyNote,
    state: &Path,
    id: &str,
    heading: &str,
    edit: Edit<'_>,
    publish: impl Fn(&Path, &Path, &Path, bool) -> Result<()>,
    stage: impl Fn(&mut tempfile::NamedTempFile, &[u8]) -> Result<()>,
) -> Result<Option<String>> {
    let record = daily.submission_record(state, id)?;
    let note = within(&daily.vault, &daily.relative)?;
    let dir = record.parent().unwrap();
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("writer.lock"))?;
    lock.lock()?;
    let intent = hash(&serde_json::to_vec(&(&daily.relative, heading, &edit))?);
    let parent = note.parent().context("invalid daily note path")?;
    let selected_task = edit.selected_task();
    if selected_task.is_none() {
        fs::create_dir_all(parent)?;
    }
    within(&daily.vault, &daily.relative)?;
    // Each operation owns both siblings. Recover by inspecting all three names before retrying.
    let candidate = parent.join(format!(".order-{id}.candidate"));
    let backup = parent.join(format!(".order-{id}.backup"));
    let mut existing = read(&record)?
        .map(|b| serde_json::from_slice::<Journal>(&b))
        .transpose()?;
    let mut conflicts = 0;
    loop {
        if let Some(mut tx) = existing.take() {
            ensure!(
                tx.intent == intent && tx.candidate == candidate && tx.backup == backup,
                "submission ID already used by a different action"
            );
            if tx.complete {
                if tx.before.is_some() && digest(&backup)? == tx.before {
                    fs::remove_file(&backup)?;
                }
                return Ok(tx.notice);
            }
            let current = digest(&note)?;
            let displaced = digest(&backup)?;
            let candidate_exists = candidate.try_exists()?;
            if !candidate_exists && displaced == tx.before && current.as_ref() == Some(&tx.after) {
                tx.complete = true;
                tx.save(&record)?;
                if displaced.is_some() {
                    fs::remove_file(&backup)?;
                }
                return Ok(tx.notice);
            }
            if current.is_none()
                && tx.before.is_some()
                && displaced == tx.before
                && digest(&candidate)?.as_ref() == Some(&tx.after)
            {
                // ReplaceFileW stopped between its two renames: the note moved to the
                // backup and the candidate was never named. Finish without overwriting.
                publish(&note, &candidate, &backup, false).with_context(|| {
                    format!("restoring {}; retry with submission {id}", note.display())
                })?;
                existing = Some(tx);
                continue;
            }
            if displaced.is_none() && !candidate_exists && current == tx.before {
                // Interrupted after recording the intent and before naming the staged file.
                fs::remove_file(&record)?;
                continue;
            }
            ensure!(
                displaced.is_none() && digest(&candidate)?.as_ref() == Some(&tx.after),
                "publication needs recovery: inspect {}, {} and {}",
                note.display(),
                candidate.display(),
                backup.display()
            );
            if current == tx.before {
                if let Some((inputs, options)) = edit.assets() {
                    if let Err(e) =
                        assets::links(daily, &record, &intent, inputs, options, Phase::Publish)
                    {
                        if !e.is::<assets::Collision>() {
                            return Err(e);
                        }
                        // Our candidate is still unpublished; re-render its links
                        // against fresh free names without touching the competing file.
                        conflicts += 1;
                        ensure!(
                            conflicts <= 3,
                            "attachment names kept changing; retry with submission {id}"
                        );
                        fs::remove_file(&candidate)?;
                        fs::remove_file(&record)?;
                        continue;
                    }
                    // Large file copies can take long enough for a sync client to edit the note.
                    if digest(&note)? != current {
                        existing = Some(tx);
                        continue;
                    }
                }
                if let Err(e) = publish(&note, &candidate, &backup, current.is_some()) {
                    // Obsidian or a sync client created today's note first. Our candidate
                    // is unpublished: re-read it as an existing note on the next pass.
                    if current.is_none() && note.try_exists()? && candidate.try_exists()? {
                        existing = Some(tx);
                        continue;
                    }
                    return Err(e.context(format!(
                        "publishing {}; retry with submission {id}",
                        note.display()
                    )));
                }
                existing = Some(tx);
                continue;
            }
            // A competing save arrived before publication. No backup was displaced and
            // our candidate still exists. Rebuild using the current note and the same ID.
            conflicts += 1;
            ensure!(
                conflicts <= 3,
                "note kept changing; retry with submission {id}"
            );
            fs::remove_file(&candidate)?;
            fs::remove_file(&record)?;
        }
        ensure!(
            !candidate.try_exists()? && !backup.try_exists()?,
            "unclaimed recovery file; inspect {}",
            parent.display()
        );
        let bytes = read(&note)?;
        if let Some(t) = selected_task {
            ensure!(!daily.recurring(t), "complete recurring tasks in Obsidian");
        }
        ensure!(
            selected_task.is_none() || bytes.is_some(),
            "selected note was deleted; refresh the list"
        );
        if bytes.is_none() {
            // A missing note whose earlier save stopped mid-replace is not a new day:
            // creating it from the template would hide the user's note in the backup.
            if let Some(backup) = unfinished(dir, &note)? {
                anyhow::bail!(
                    "an interrupted save left {}; retry it or restore that file as the note",
                    backup.display()
                );
            }
        }
        let (src, notice) = match bytes.as_ref() {
            Some(b) => (std::str::from_utf8(b)?.to_owned(), None),
            None => daily.initial_with_notice()?,
        };
        let links = if let Some((inputs, options)) = edit.assets() {
            ensure!(!inputs.is_empty(), "attachment list is empty");
            assets::links(daily, &record, &intent, inputs, options, Phase::Plan)?
        } else {
            Vec::new()
        };
        let next = match edit {
            Edit::Attached {
                text,
                checked,
                assets,
                ..
            } => {
                let mut body = if text.trim().is_empty() {
                    assets[0].name.replace(['\r', '\n'], " ")
                } else {
                    text.to_owned()
                };
                for l in &links {
                    body.push('\n');
                    body.push_str(l);
                }
                append_with_style(&src, heading, &body, checked, daily.task_style)?
            }
            Edit::Markdown(text) => append_markdown(&src, heading, text)?,
            Edit::MarkdownWithAssets { text, .. } => {
                append_markdown_with_links(&src, heading, text, &links)?
            }
            Edit::Todo(text) => append_with_style(&src, heading, text, false, daily.task_style)?,
            Edit::LogDone(text) => append_with_style(&src, heading, text, true, daily.task_style)?,
            Edit::Complete(task) => {
                complete_with_style(&src, task, &daily.relative, "", None, daily.task_style)?
            }
            Edit::CompleteStamped(task, stamp) => {
                complete_with_style(&src, task, &daily.relative, stamp, None, daily.task_style)?
            }
            Edit::CompleteWithComment {
                task,
                stamp,
                comment,
            } => complete_with_style(
                &src,
                task,
                &daily.relative,
                stamp,
                Some(comment),
                daily.task_style,
            )?,
        };
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        stage(&mut staged, next.as_bytes())?;
        staged.as_file().sync_all()?;
        let tx = Journal {
            intent: intent.clone(),
            before: bytes.as_deref().map(hash),
            after: hash(next.as_bytes()),
            candidate: candidate.clone(),
            backup: backup.clone(),
            complete: false,
            notice,
            note: Some(note.clone()),
        };
        tx.save(&record)?;
        staged.persist_noclobber(&candidate)?;
        existing = Some(tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn existing_edits_keep_their_serialized_journal_intents() {
        let task_json = r#"{"note":"n.md","revision":"rev","line":2,"text":"task","before":"before","after":"after","unique_context":true}"#;
        let task: TaskRef = serde_json::from_str(task_json).unwrap();
        let assets = [AssetInput {
            id: "chip".into(),
            path: "file.jpg".into(),
            name: "file.jpg".into(),
            image: true,
            directory: false,
        }];
        let options = AssetOptions {
            folder: Some("media".into()),
            style: None,
            image_embed: crate::settings::ImageEmbed::File,
        };
        for (edit, json) in [
            (Edit::Todo("todo"), r#"{"Todo":"todo"}"#.to_owned()),
            (Edit::Markdown("answer"), r#"{"Markdown":"answer"}"#.to_owned()),
            (Edit::LogDone("done"), r#"{"LogDone":"done"}"#.to_owned()),
            (Edit::Complete(&task), format!(r#"{{"Complete":{task_json}}}"#)),
            (Edit::CompleteStamped(&task, " 10:30"), format!(r#"{{"CompleteStamped":[{task_json}," 10:30"]}}"#)),
            (
                Edit::Attached { text: "todo", checked: false, assets: &assets, options: &options },
                r#"{"Attached":{"text":"todo","checked":false,"assets":[{"id":"chip","path":"file.jpg","name":"file.jpg","image":true,"directory":false}],"options":{"folder":"media","style":null}}}"#.to_owned(),
            ),
        ] {
            let expected = format!(r#"["n.md","Tasks",{json}]"#);
            assert_eq!(
                serde_json::to_string(&(Path::new("n.md"), "Tasks", edit)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn markdown_export_preserves_code_and_surrounding_sections() {
        let src = "\u{feff}## Captured\r\nExisting\r\n\r\n## Next\r\nKeep\r\n";
        assert_eq!(crate::vault::append_markdown(src,"Captured","**hello**\n\n```rs\n# code\n```\n").unwrap(),
        "\u{feff}## Captured\r\nExisting\r\n\r\n**hello**\r\n\r\n```rs\r\n# code\r\n```\r\n\r\n## Next\r\nKeep\r\n");
    }
    fn fixture() -> (tempfile::TempDir, DailyNote) {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join(".obsidian")).unwrap();
        let daily = DailyNote::resolve(root.path(), chrono::Local::now().naive_local()).unwrap();
        fs::write(daily.path(), "## Tasks\n- [ ] abc\n").unwrap();
        (root, daily)
    }
    #[test]
    fn disk_full_after_short_write_keeps_original() {
        let (root, d) = fixture();
        let before = fs::read(d.path()).unwrap();
        let e = write_note(
            &d,
            &root.path().join("state"),
            "one",
            "Tasks",
            Edit::Todo("second"),
            |_, _, _, _| panic!("published partial data"),
            |f, b| {
                f.write_all(&b[..4])?;
                Err(std::io::Error::from(ErrorKind::StorageFull).into())
            },
        );
        assert!(e.is_err());
        assert_eq!(fs::read(d.path()).unwrap(), before);
        assert!(!d
            .path()
            .parent()
            .unwrap()
            .join(".order-one.candidate")
            .exists());
    }
    #[test]
    fn retry_after_publication_recovers_without_reapplying() {
        let (root, d) = fixture();
        let state = root.path().join("state");
        assert!(apply_with_publisher(
            &d,
            &state,
            "one",
            "Tasks",
            Edit::Todo("second"),
            |n, c, b, _| {
                fs::rename(n, b)?;
                fs::rename(c, n)?;
                anyhow::bail!("simulated process loss after publication")
            }
        )
        .is_err());
        apply_with_publisher(
            &d,
            &state,
            "one",
            "Tasks",
            Edit::Todo("second"),
            |_, _, _, _| panic!("repeated edit"),
        )
        .unwrap();
        assert_eq!(d.tasks().unwrap().len(), 2);
    }
    #[test]
    fn replace_interrupted_between_renames_is_finished_on_retry() {
        let (root, d) = fixture();
        let state = root.path().join("state");
        let original = fs::read(d.path()).unwrap();
        assert!(apply_with_publisher(
            &d,
            &state,
            "half",
            "Tasks",
            Edit::Todo("second"),
            |n, _, b, _| {
                fs::rename(n, b)?;
                anyhow::bail!("ERROR_UNABLE_TO_MOVE_REPLACEMENT_2")
            }
        )
        .is_err());
        assert!(!d.path().exists());
        // A different submission must not recreate the note from the template.
        let other = apply_with_publisher(
            &d,
            &state,
            "other",
            "Tasks",
            Edit::Todo("third"),
            |_, _, _, _| panic!("published over an interrupted save"),
        );
        assert!(other.unwrap_err().to_string().contains("interrupted save"));
        apply_with_publisher(
            &d,
            &state,
            "half",
            "Tasks",
            Edit::Todo("second"),
            |n, c, b, exists| {
                assert!(!exists);
                fs::rename(c, n)?;
                assert!(b.exists());
                Ok(())
            },
        )
        .unwrap();
        let text = fs::read_to_string(d.path()).unwrap();
        assert!(text.starts_with(std::str::from_utf8(&original).unwrap().trim_end()));
        assert!(text.contains("second"));
        assert!(!d
            .path()
            .parent()
            .unwrap()
            .join(".order-half.backup")
            .exists());
    }
    #[test]
    fn a_stale_backup_for_another_note_does_not_block_a_new_day() {
        let (root, d) = fixture();
        let state = root.path().join("state");
        // A conflict keeps its backup on purpose; that note still exists.
        let _ = apply_with_publisher(
            &d,
            &state,
            "kept",
            "Tasks",
            Edit::Todo("x"),
            |n, c, b, _| {
                fs::write(n, "## Tasks\n- [ ] other\n")?;
                fs::rename(n, b)?;
                fs::rename(c, n)?;
                Ok(())
            },
        );
        assert!(d
            .path()
            .parent()
            .unwrap()
            .join(".order-kept.backup")
            .exists());
        let tomorrow = DailyNote::resolve(
            root.path(),
            chrono::Local::now().naive_local() + chrono::Duration::days(1),
        )
        .unwrap();
        apply_with_publisher(
            &tomorrow,
            &state,
            "next",
            "Tasks",
            Edit::Todo("new"),
            |n, c, _, e| {
                assert!(!e);
                fs::rename(c, n)?;
                Ok(())
            },
        )
        .unwrap();
        assert!(fs::read_to_string(tomorrow.path()).unwrap().contains("new"));
    }
    #[test]
    fn conflicting_save_during_replace_retains_both_versions() {
        let (root, d) = fixture();
        let state = root.path().join("state");
        let e = apply_with_publisher(
            &d,
            &state,
            "two",
            "Tasks",
            Edit::Todo("second"),
            |n, c, b, _| {
                fs::write(n, "## Tasks\n- [ ] xyz\n")?;
                fs::rename(n, b)?;
                fs::rename(c, n)?;
                Ok(())
            },
        );
        assert!(e.unwrap_err().to_string().contains("recovery"));
        assert!(fs::read_to_string(d.path()).unwrap().contains("second"));
        assert!(
            fs::read_to_string(d.path().parent().unwrap().join(".order-two.backup"))
                .unwrap()
                .contains("xyz")
        );
        assert!(apply_with_publisher(
            &d,
            &state,
            "two",
            "Tasks",
            Edit::Todo("second"),
            |_, _, _, _| panic!("retried ambiguous transaction")
        )
        .is_err());
    }
    #[test]
    fn note_created_concurrently_is_reread_instead_of_failing() {
        let (root, d) = fixture();
        fs::remove_file(d.path()).unwrap();
        let state = root.path().join("state");
        let raced = std::cell::Cell::new(false);
        apply_with_publisher(
            &d,
            &state,
            "race",
            "Tasks",
            Edit::Todo("mine"),
            |n, c, b, exists| {
                if !exists && !raced.replace(true) {
                    // Obsidian creates today's note between our check and the rename.
                    fs::write(n, "## Tasks\n- [ ] theirs\n")?;
                    anyhow::bail!("ERROR_ALREADY_EXISTS");
                }
                publish_for_test(n, c, b, exists)
            },
        )
        .unwrap();
        let text = fs::read_to_string(d.path()).unwrap();
        assert!(text.contains("theirs") && text.contains("mine"), "{text}");
    }
    fn publish_for_test(n: &Path, c: &Path, b: &Path, exists: bool) -> Result<()> {
        if exists {
            fs::rename(n, b)?;
        }
        // Like ReplaceFileW, keep the displaced note as the backup.
        fs::rename(c, n)?;
        Ok(())
    }
}
