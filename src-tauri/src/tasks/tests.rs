use super::*;
fn recent(text: &str) -> RecentTasks {
    RecentTasks {
        rows: vec![TaskRow {
            id: text.into(),
            text: text.into(),
            date: "2026-01-01".into(),
            line: 1,
            recurring: false,
        }],
        selections: BTreeMap::from([(text.into(), TaskSelection::new(text.to_owned()))]),
    }
}

fn watcher(generation: u64) -> WatchUpdate<()> {
    WatchUpdate::Replace(Some(TaskWatch {
        generation,
        paths: Arc::new(WatchPaths {
            files: BTreeSet::from([PathBuf::from(format!("generation-{generation}.md"))]),
            dirs: BTreeSet::new(),
        }),
        _watcher: (),
    }))
}

#[test]
fn reversed_reads_cannot_replace_current_task_rows_or_watcher() {
    let mut picker = TaskPicker::default();
    picker.start(1).unwrap();
    picker.install(1, &mut watcher(1)).unwrap();
    let old = recent("First read");
    let old_id = old.rows[0].id.clone();
    picker.start(2).unwrap();
    picker.install(2, &mut watcher(2)).unwrap();
    let current = recent("Second read");
    let current_id = current.rows[0].id.clone();
    picker.publish(2, 10, &mut Ok(current)).unwrap();
    let mut stale_watch = watcher(1);
    assert!(picker.install(1, &mut stale_watch).is_err());
    assert!(picker.publish(1, 10, &mut Ok(old)).is_err());
    assert!(matches!(stale_watch, WatchUpdate::Replace(Some(_))));
    assert!(picker.selection(10, &old_id).is_err());
    let bound = picker.selection(10, &current_id).unwrap();
    assert_eq!(bound.get::<String>().unwrap(), "Second read");
    assert_eq!(picker.notification(1), None);
    assert_eq!(picker.notification(2), Some(2));
}

#[test]
fn release_retires_rows_and_watchers_and_rejects_delayed_requests() {
    let mut picker = TaskPicker::default();
    picker.start(1).unwrap();
    let rows = recent("First picker");
    let id = rows.rows[0].id.clone();
    picker.install(1, &mut watcher(1)).unwrap();
    picker.publish(1, 10, &mut Ok(rows)).unwrap();
    picker.start(2).unwrap();
    let retired = picker.release(2).unwrap();
    assert_eq!(retired.watch.unwrap().generation, 1);
    assert!(picker.selection(10, &id).is_err());
    assert_eq!(picker.notification(1), None);
    assert!(picker.install(2, &mut watcher(2)).is_err());
    assert!(picker.publish(2, 10, &mut Ok(recent("Late read"))).is_err());

    drop(picker.release(3));
    assert!(picker.start(3).is_err());
    picker.start(4).unwrap();
    let rows = recent("Reopened picker");
    let id = rows.rows[0].id.clone();
    picker.install(4, &mut watcher(4)).unwrap();
    picker.publish(4, 10, &mut Ok(rows)).unwrap();
    assert!(picker.release(3).is_none());
    assert!(picker.selection(10, &id).is_ok());
    assert_eq!(picker.notification(4), Some(4));
}

#[test]
fn refresh_reuses_current_watcher_and_binds_rows_for_the_current_revision() {
    let mut picker = TaskPicker::default();
    picker.start(1).unwrap();
    let rows = recent("Keep selected");
    let id = rows.rows[0].id.clone();
    picker.install(1, &mut watcher(1)).unwrap();
    picker.publish(1, 10, &mut Ok(rows)).unwrap();

    let original_paths = picker.start(2).unwrap().unwrap();
    assert!(picker.selection(10, &id).is_ok());
    assert!(picker.selection(11, &id).is_err());
    picker.install(2, &mut WatchUpdate::Reuse).unwrap();
    picker
        .publish(2, 11, &mut Ok(recent("Keep selected")))
        .unwrap();
    assert!(Arc::ptr_eq(
        &original_paths,
        &picker.watch.as_ref().unwrap().paths
    ));
    assert!(picker.selection(11, &id).is_ok());
    assert_eq!(picker.notification(1), Some(2));

    picker.start(3).unwrap();
    let mut removal = WatchUpdate::Replace(None);
    picker.install(3, &mut removal).unwrap();
    picker
        .publish(3, 11, &mut Err(anyhow::anyhow!("Vault unavailable")))
        .unwrap();
    assert!(matches!(removal, WatchUpdate::Replace(Some(_))));
    assert!(picker.selection(11, &id).is_err());
    assert_eq!(picker.notification(1), None);
}

#[test]
fn picker_epoch_follows_visibility_and_resummon() {
    let mut session = crate::shell::LauncherSession::visible_for_test(10);
    session.task_picker.start(1).unwrap();
    assert!(session.active(10));
    let retired = session.dismiss();
    assert!(!session.active(10));
    assert!(retired.check_generation(1).is_ok());

    session.show(None);
    session.task_picker.start(1).unwrap();
    assert!(!session.active(10));
    assert!(session.active(11));
    session.start_capture(11).unwrap();
    assert!(!session.active(11));
}
