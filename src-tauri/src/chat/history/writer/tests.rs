use super::*;
use order_core::settings::PermissionPolicy;
use serde_json::Value;

fn thread(root: &Path) -> String {
    let header = Header {
        version: 1,
        id: Uuid::new_v4().to_string(),
        title: "Test conversation".into(),
        workspace: "History".into(),
        workspace_id: None,
        cwd: root.to_owned(),
        agent: "copilot".into(),
        provider_title: None,
        model: None,
        permission: PermissionPolicy::Ask,
        edge: 2000,
        created: 1,
        updated: 0,
    };
    write_header(root, &header, true).unwrap();
    header.id
}

fn begin() -> Record {
    Record::Begin {
        id: Uuid::new_v4().to_string(),
        text: "Prompt".into(),
        assets: vec![],
        started: 2,
        retry: false,
    }
}

fn text(text: &str) -> Record {
    Record::Text { text: text.into() }
}

fn end() -> Record {
    Record::End {
        status: "complete".into(),
        interrupted: false,
        error: None,
        at: 3,
        session: Some("test-session".into()),
    }
}

fn records(root: &Path, id: &str) -> Vec<Value> {
    fs::read_to_string(root.join(id).join("events.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn wait_status(rx: &mpsc::Receiver<Option<String>>, matches: impl Fn(Option<&str>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let value = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("Writer status never changed");
        if matches(value.as_deref()) {
            return;
        }
    }
}

#[test]
fn invalid_history_ids_never_reach_the_writer() {
    let tmp = tempfile::tempdir().unwrap();
    let limits = Limits {
        wait: Duration::ZERO,
        ..LIMITS
    };
    let (store, jobs) = Store::channel(tmp.path().to_owned(), |_| {}, limits);
    for id in [
        "../another-directory",
        "12345678-ABCD-4ABC-ABCD-123456789ABC",
        "12345678abcd4abcabcd123456789abc",
    ] {
        let error = store
            .load(
                id,
                |_| panic!("unexpected adapter lookup"),
                |h| h.permission,
            )
            .err()
            .expect("the history ID should be rejected");
        assert_eq!(error.to_string(), "Invalid thread ID");
    }
    assert!(matches!(jobs.try_recv(), Err(mpsc::TryRecvError::Empty)));
}

#[test]
fn a_stall_notifies_without_new_jobs_and_full_queues_seal_only_affected_transcripts() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let partial = thread(root);
    let healthy = thread(root);
    let overflow = thread(root);
    let (status, changes) = mpsc::channel();
    let limits = Limits {
        inbox: 6,
        thread_inbox: 2,
        stall: Duration::from_millis(25),
        wait: Duration::from_millis(350),
        retry_every: Duration::from_secs(60),
        ..LIMITS
    };
    // A held receiver means no disk progress. No job after these records is needed
    // to trigger the observer's stall deadline.
    let (store, jobs) = Store::channel(
        root.into(),
        move |e| {
            let _ = status.send(e);
        },
        limits,
    );
    store.record(&partial, begin());
    store.record(&partial, text("saved prefix"));
    store.record(&partial, text("lost at thread capacity"));
    store.record(&partial, end());
    store.record(&healthy, begin());
    wait_status(&changes, |e| e == Some(STALLED));
    assert_eq!(store.barrier().unwrap_err().to_string(), STALLED);
    let prepared = store.prepare(&healthy, Batch::default(), vec![]);
    let prepared = prepared
        .blocking_recv()
        .unwrap()
        .err()
        .expect("Preparation should time out");
    assert_eq!(prepared.to_string(), STALLED);
    store.record(&healthy, end());
    store.record(&overflow, begin());
    assert!(store.is_incomplete(&partial));
    assert!(store.is_incomplete(&overflow));
    assert!(!store.is_incomplete(&healthy));

    store.start(jobs);
    wait_status(&changes, |e| {
        e.is_some_and(|e| e.starts_with("2 conversations"))
    });
    store.flush(Some(&healthy)).unwrap();
    assert_eq!(records(root, &healthy)[1]["type"], "end");
    assert_eq!(store.flush(None).unwrap_err().to_string(), SEALED);
    assert_eq!(
        store.check_writable(&partial).unwrap_err().to_string(),
        SEALED
    );
    store.check_writable(&healthy).unwrap();
    store.flush_for_read(&partial).unwrap();
    let prefix = records(root, &partial);
    assert_eq!(prefix.len(), 2);
    assert_eq!(prefix[1]["text"], "saved prefix");
    assert!(!root.join(&overflow).join("events.jsonl").exists());

    // A new Store discovers the seal before allowing the recorded prefix to open.
    drop(store);
    let reopened = Store::new(root.into(), |_| {});
    reopened.flush_for_read(&partial).unwrap();
    assert!(reopened.check_writable(&partial).is_err());
}

#[test]
fn retry_capacity_keeps_only_contiguous_prefixes_and_leaves_other_transcripts_writable() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let a = thread(root);
    let b = thread(root);
    let healthy = thread(root);
    let transient = thread(root);
    let block = |id: &str| root.join(id).join("events.jsonl");
    for id in [&a, &b, &transient] {
        fs::create_dir(block(id)).unwrap();
    }
    let limits = Limits {
        retry: 3,
        thread_retry: 2,
        retry_every: Duration::from_secs(60),
        ..LIMITS
    };
    let (store, jobs) = Store::channel(root.into(), |_| {}, limits);
    store.start(jobs);

    store.record(&transient, begin());
    store.record(&transient, text("retained while the disk is unavailable"));
    assert!(store.flush(Some(&transient)).is_err());
    assert!(store.error().is_some());
    fs::remove_dir(block(&transient)).unwrap();
    store.flush(Some(&transient)).unwrap();
    assert!(store.error().is_none());
    store.record(&transient, end());
    store.flush(Some(&transient)).unwrap();
    let recovered = records(root, &transient);
    assert_eq!(recovered.len(), 3);
    assert_eq!(
        recovered[1]["text"],
        "retained while the disk is unavailable"
    );
    assert_eq!(recovered[2]["type"], "end");

    store.record(&a, begin());
    store.record(&a, text("first"));
    store.record(&b, begin());
    store.record(&a, text("per-thread capacity lost this"));
    store.record(&b, text("shared retry capacity lost this"));
    store.record(&a, end());
    store.record(&b, end());
    store.record(&healthy, begin());
    store.record(&healthy, end());
    store.flush(Some(&healthy)).unwrap();
    assert_eq!(records(root, &healthy).len(), 2);
    assert!(store.check_writable(&a).is_err());
    assert!(store.check_writable(&b).is_err());

    fs::remove_dir(block(&a)).unwrap();
    fs::remove_dir(block(&b)).unwrap();
    store.flush_for_read(&a).unwrap();
    store.flush_for_read(&b).unwrap();
    assert_eq!(records(root, &a).len(), 2);
    assert_eq!(records(root, &a)[1]["text"], "first");
    assert_eq!(records(root, &b).len(), 1);
    assert!(root.join(a).join(INCOMPLETE).exists());
    assert!(root.join(b).join(INCOMPLETE).exists());
}
