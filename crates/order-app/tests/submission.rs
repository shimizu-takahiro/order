use order_app::{
    commands::{CommandInput, CommandPlan, Invocation},
    launch::{NativeRequest, OpenInput, OpenPreviews, PreviewKey},
    notes::{NoteAction, NoteHandoff},
    submission::{check_workspace, plan, Execution, Submission},
};
use order_core::{
    commands::CommandData,
    settings::{Configuration, Settings},
};
use serde_json::{json, Value};
use std::path::Path;

fn wire(action: Value) -> Value {
    json!({ "submissionId": "test", "filter": "", "action": action })
}

fn request(action: Value) -> Submission {
    serde_json::from_value(wire(action)).unwrap()
}

#[test]
fn native_requires_the_workspace_snapshot_even_when_the_name_is_unchanged() {
    let mut r = request(json!({ "kind": "show" }));
    assert!(check_workspace(&r, "research", "1").is_err());
    r.workspace = Some("research".into());
    assert!(check_workspace(&r, "research", "1").is_err());
    r.workspace_revision = Some("1".into());
    assert!(check_workspace(&r, "research", "1").is_ok());
    assert!(check_workspace(&r, "research", "2").is_err());
    assert!(check_workspace(&r, "elsewhere", "1").is_err());
    assert!(check_workspace(
        &request(json!({ "kind": "ask", "continueLatest": false, "content": { "text": "legacy", "attachments": [] } })),
        "research",
        "1"
    ).is_ok());
}

#[test]
fn native_requests_require_supported_inputs_and_an_enabled_action() {
    let cfg = Configuration::default();
    assert!(matches!(
        plan(&cfg, request(json!({ "kind": "show" })))
            .unwrap()
            .operation,
        Execution::Native(NativeRequest::Show)
    ));
    assert!(matches!(
        plan(&cfg, request(json!({ "kind": "code" })))
            .unwrap()
            .operation,
        Execution::Native(NativeRequest::Code)
    ));
    let disabled = Settings::compile("[actions.show]\nenabled = false").unwrap();
    assert!(plan(&disabled, request(json!({ "kind": "show" }))).is_err());
    for action in [
        json!({ "kind": "show", "text": "unexpected" }),
        json!({ "kind": "show", "attachments": ["file"] }),
        json!({ "kind": "show", "verb": "code" }),
        json!({ "kind": "code", "text": "unexpected" }),
        json!({ "kind": "code", "attachments": ["file"] }),
        json!({ "kind": "open", "target": { "kind": "text", "text": "report.pdf", "attachment": "file" } }),
        json!({ "kind": "open", "target": { "kind": "attachment", "attachments": ["file", "another"] } }),
    ] {
        assert!(
            serde_json::from_value::<Submission>(wire(action.clone())).is_err(),
            "{action}"
        );
    }
    assert!(plan(
        &cfg,
        request(json!({ "kind": "open", "target": { "kind": "text", "text": " " } }))
    )
    .is_err());
    assert!(matches!(
        plan(
            &cfg,
            request(
                json!({ "kind": "open", "target": { "kind": "attachment", "attachment": "file" } })
            )
        )
        .unwrap()
        .operation,
        Execution::Native(NativeRequest::Open {
            input: OpenInput::Attachment,
            confirmed_target: None
        })
    ));
}

#[test]
fn calculator_search_and_chooser_actions_cannot_be_submitted_to_the_host() {
    for action in [
        "copyResult",
        "calculation",
        "find",
        "grep",
        "search",
        "workspace",
        "history",
        "exec",
    ] {
        assert!(
            serde_json::from_value::<Submission>(wire(json!({ "kind": action }))).is_err(),
            "{action}"
        );
    }
    assert!(serde_json::from_value::<Submission>(wire(json!({
        "kind": "ask", "continueLatest": false, "content": { "text": "1 + 2", "attachments": [] }, "verb": "copyResult"
    }))).is_err());
}

#[test]
fn selected_task_uses_only_the_explicit_comment_and_save_and_open_handoff() {
    let cfg = Configuration::default();
    let action = json!({ "kind": "note", "handoff": "saveAndOpen",
        "mutation": { "kind": "completeTask", "task": "selected", "comment": "Results shipped" }
    });
    let mut request = request(action.clone());
    request.filter = "a filter that never becomes note text".into();
    let Execution::Note(bound) = plan(&cfg, request).unwrap().operation else {
        panic!("expected note");
    };
    assert_eq!(
        bound.action,
        NoteAction::Complete {
            id: "selected".into(),
            comment: Some("Results shipped".into())
        }
    );
    assert_eq!(bound.handoff, NoteHandoff::SaveAndOpen);
    let mut attached = action.clone();
    attached["mutation"]["attachments"] = json!(["file"]);
    assert!(serde_json::from_value::<Submission>(wire(attached)).is_err());
    let mut todo = action;
    todo["mutation"]["kind"] = json!("addTask");
    assert!(serde_json::from_value::<Submission>(wire(todo)).is_err());
}

#[test]
fn note_supports_attachment_only_and_save_and_open() {
    let cfg = Configuration::default();
    let mut action = json!({ "kind": "note", "handoff": "save",
        "mutation": { "kind": "capture", "content": { "text": "", "attachments": [] } }
    });
    assert!(plan(&cfg, request(action.clone())).is_err());
    action["mutation"]["content"]["attachments"] = json!(["chip"]);
    let Execution::Note(bound) = plan(&cfg, request(action.clone())).unwrap().operation else {
        panic!("expected note");
    };
    assert_eq!(bound.action, NoteAction::Capture(String::new()));
    assert_eq!(bound.handoff, NoteHandoff::Save);
    action["handoff"] = json!("saveAndOpen");
    assert!(matches!(
        plan(&cfg, request(action.clone())).unwrap().operation,
        Execution::Note(note) if note.handoff == NoteHandoff::SaveAndOpen
    ));
    action["mutation"]["content"]["attachments"] = json!(["chip", "chip"]);
    assert!(plan(&cfg, request(action.clone())).is_err());
    action["mutation"]["content"]["attachments"] = json!(["chip"]);
    action["mutation"]["comment"] = json!("unexpected");
    assert!(serde_json::from_value::<Submission>(wire(action)).is_err());
}

#[test]
fn untyped_booleans_and_ids_cannot_override_a_typed_action() {
    let mut payload = wire(
        json!({ "kind": "ask", "continueLatest": true, "content": { "text": "again", "attachments": [] } }),
    );
    let r: Submission = serde_json::from_value(payload.clone()).unwrap();
    assert!(matches!(
        plan(&Configuration::default(), r).unwrap().operation,
        Execution::Chat { follow: true, .. }
    ));
    payload["openNote"] = json!(true);
    assert!(serde_json::from_value::<Submission>(payload.clone()).is_err());
    payload.as_object_mut().unwrap().remove("openNote");
    payload["id"] = json!({ "custom": "find" });
    assert!(serde_json::from_value::<Submission>(payload).is_err());
}

#[test]
fn only_the_latest_matching_issued_preview_can_be_consumed_once() {
    let key = |epoch, revision, attachment: &str| PreviewKey {
        epoch,
        revision,
        input: OpenInput::Attachment,
        attachments: vec![attachment.into()],
    };
    let mut previews = OpenPreviews::default();
    let target = "C:\\research\\report.pdf";
    assert!(previews.consume(&key(1, 3, "file"), target).is_err());
    let first = previews.start();
    let second = previews.start();
    assert!(!previews.publish(first, key(1, 3, "old"), target.into()));
    assert!(previews.publish(second, key(1, 3, "file"), target.into()));
    for bad in [key(2, 3, "file"), key(1, 2, "file"), key(1, 3, "different")] {
        assert!(previews.consume(&bad, target).is_err());
    }
    assert!(previews
        .consume(&key(1, 3, "file"), "forged target")
        .is_err());
    assert!(previews.consume(&key(1, 3, "file"), target).is_ok());
    assert!(previews.consume(&key(1, 3, "file"), target).is_err());
    let hidden = previews.start();
    previews.clear();
    assert!(!previews.publish(hidden, key(1, 3, "file"), target.into()));
}

#[test]
fn prompt_commands_use_the_configured_command_invocation_only() {
    let cfg = Settings::compile(
        "[commands.find]\ntitle = 'find'\nenabled = true\n\
         target = { kind = 'prompt', template = 'private: {text}' }\n\
         [commands.exec]\ntitle = 'exec'\nenabled = true\n\
         target = { kind = 'prompt', template = '{text}', agent = 'gemini' }",
    )
    .unwrap();
    let input = CommandInput {
        text: Some("hello {text}".into()),
        ..CommandInput::default()
    };
    let invocation = Invocation::configured(&cfg, "find", &input, true).unwrap();
    let plan = invocation
        .bind(Path::new(""), &[], &CommandData::default())
        .unwrap();
    assert!(
        matches!(plan, CommandPlan::Prompt(prompt) if prompt.text == "private: hello {text}" && prompt.follow)
    );
    assert!(Invocation::configured(&Configuration::default(), "find", &input, true).is_err());

    let input = CommandInput {
        attachment_ids: vec!["image".into()],
        ..CommandInput::default()
    };
    let invocation = Invocation::configured(&cfg, "exec", &input, true).unwrap();
    assert!(!invocation.requires_review());
    let plan = invocation
        .bind(Path::new(""), &[], &CommandData::default())
        .unwrap();
    assert!(
        matches!(plan, CommandPlan::Prompt(prompt) if prompt.agent.as_deref() == Some("gemini") && !prompt.follow && prompt.text.is_empty())
    );
}
