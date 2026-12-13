use super::*;
use crate::{
    agent::{ElicitationForm, Tool},
    chat::{Approval, Change, Question, ThreadView, Turn},
    presenter::{DisplayedThread, PresenterStream},
};

fn start(stream: &PresenterStream, id: &str) -> String {
    let thread = ThreadView {
        id: id.into(),
        title: "private title".into(),
        workspace: "private workspace".into(),
        provider: "private provider".into(),
        model: "private model".into(),
        turns: Vec::new(),
    };
    stream.open(&thread);
    let turn = Turn::new("private question".into(), Vec::new(), 0);
    let turn_id = turn.id.clone();
    stream.change(
        id,
        Change::Turn {
            turn: Box::new(turn),
            replaces: None,
        },
    );
    turn_id
}

fn state(stream: &PresenterStream) -> CharacterState {
    stream
        .observe_character(None, Duration::ZERO, false)
        .frame
        .state
}

#[test]
fn conversation_requests_take_precedence_over_work_and_completion() {
    let stream = PresenterStream::default();
    let current = start(&stream, "current");
    let waiting = start(&stream, "waiting");
    stream.display(DisplayedThread {
        thread: Some("current".into()),
        index: 0,
        count: 2,
    });
    stream.text("current", "streaming");
    assert_eq!(state(&stream).behavior, Behavior::Responding);

    let command = uuid::Uuid::new_v4().into();
    stream.application(ApplicationEvent::CommandStarted(command));
    stream.application(ApplicationEvent::CommandFinished(
        command,
        Outcome::Succeeded,
    ));
    stream.change(
        "waiting",
        Change::Approvals {
            turn: waiting.clone(),
            approvals: vec![Approval {
                id: "private request".into(),
                tool: Tool::default(),
                options: Vec::new(),
            }],
            decisions: Vec::new(),
        },
    );
    assert_eq!(state(&stream).behavior, Behavior::AwaitingApproval);
    stream.change(
        "current",
        Change::Forms {
            turn: current.clone(),
            forms: vec![Question {
                id: "private form".into(),
                form: ElicitationForm {
                    title: None,
                    message: "private question".into(),
                    description: None,
                    fields: Vec::new(),
                },
            }],
        },
    );
    let rendered = state(&stream);
    assert_eq!(rendered.behavior, Behavior::AwaitingAnswer);
    assert_eq!(
        (
            rendered.pending_approvals,
            rendered.pending_questions,
            rendered.active_commands
        ),
        (1, 1, 0)
    );
    stream.change(
        "current",
        Change::Forms {
            turn: current,
            forms: Vec::new(),
        },
    );
    stream.change(
        "waiting",
        Change::Approvals {
            turn: waiting,
            approvals: Vec::new(),
            decisions: Vec::new(),
        },
    );
    assert_eq!(state(&stream).behavior, Behavior::Responding);
}

#[test]
fn lifecycle_priorities_expire_and_queued_state_replays_without_a_backlog() {
    let stream = PresenterStream::default();
    let initial = stream.observe_character(None, Duration::ZERO, false);
    let (_, mut raw) = stream.subscribe();
    stream.application(ApplicationEvent::CaptureStarted);
    stream.application(ApplicationEvent::CaptureFinished(Outcome::Succeeded));
    assert_eq!(state(&stream).behavior, Behavior::Idle);
    stream.application(ApplicationEvent::LauncherShown);
    assert_eq!(state(&stream).behavior, Behavior::Listening);
    stream.application(ApplicationEvent::DragEntered);
    assert_eq!(state(&stream).behavior, Behavior::ReceivingDrop);
    stream.application(ApplicationEvent::DragLeft);
    assert_eq!(state(&stream).behavior, Behavior::Listening);
    stream.application(ApplicationEvent::Dropped);
    assert_eq!(state(&stream).behavior, Behavior::ReceivingDrop);
    stream.application(ApplicationEvent::CaptureStarted);
    stream.application(ApplicationEvent::Dropped);
    assert_eq!(state(&stream).behavior, Behavior::SelectingArea);
    stream.application(ApplicationEvent::CaptureFinished(Outcome::Cancelled));
    // Ending capture must reveal its own outcome immediately, even if the
    // earlier drop cue would still be within its normal duration.
    assert_eq!(state(&stream).behavior, Behavior::Interrupted);
    stream.application(ApplicationEvent::CaptureFinished(Outcome::Succeeded));
    assert_eq!(state(&stream).behavior, Behavior::Interrupted);
    stream.application(ApplicationEvent::LauncherHidden);
    stream.application(ApplicationEvent::Dropped);
    assert_eq!(state(&stream).behavior, Behavior::Interrupted);
    let (projection, _) = stream.subscribe();
    let later = Instant::now() + CUE_DURATION;
    assert_eq!(
        projection
            .observe_character(later, false)
            .frame
            .state
            .behavior,
        Behavior::Idle
    );

    for _ in 0..super::super::BACKLOG + 2 {
        stream.application(ApplicationEvent::LauncherShown);
    }
    assert!(matches!(
        raw.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
    ));
    stream.application(ApplicationEvent::Notice(Some(NoticeLevel::Warning)));
    let caught_up = stream.observe_character(Some(initial.revision), Duration::ZERO, false);
    assert_eq!(
        caught_up.frame,
        stream.observe_character(None, Duration::ZERO, false).frame
    );
    assert_eq!(caught_up.frame.state.behavior, Behavior::Error);
    assert!(caught_up.frame.state.launcher_visible);
}

#[test]
fn a_drop_cue_yields_to_warnings_and_clears_when_the_launcher_hides() {
    let stream = PresenterStream::default();
    stream.application(ApplicationEvent::LauncherShown);
    stream.application(ApplicationEvent::DragEntered);
    stream.application(ApplicationEvent::Notice(Some(NoticeLevel::Warning)));
    assert_eq!(state(&stream).behavior, Behavior::ReceivingDrop);
    stream.application(ApplicationEvent::Dropped);
    assert_eq!(state(&stream).behavior, Behavior::Error);
    stream.application(ApplicationEvent::Notice(None));
    assert_eq!(state(&stream).behavior, Behavior::ReceivingDrop);
    let (projection, _) = stream.subscribe();
    assert_eq!(
        projection
            .observe_character(Instant::now() + DROP_DURATION, false)
            .frame
            .state
            .behavior,
        Behavior::Listening
    );
    stream.application(ApplicationEvent::LauncherHidden);
    assert_eq!(state(&stream).behavior, Behavior::Idle);
    stream.application(ApplicationEvent::LauncherShown);
    assert_eq!(state(&stream).behavior, Behavior::Listening);
}

#[test]
fn wire_has_no_regular_conversation_or_app_content_and_optional_text_is_bounded() {
    let stream = PresenterStream::default();
    let id = "private thread";
    let turn = start(&stream, id);
    let (_, mut subscriber) = stream.subscribe();
    stream.application(ApplicationEvent::Notice(Some(NoticeLevel::Information)));
    assert!(matches!(
        subscriber.try_recv().unwrap().update,
        crate::presenter::Update::Application(ApplicationEvent::Notice(_))
    ));
    stream.change(
        id,
        Change::Thought {
            turn,
            text: "private reasoning".into(),
        },
    );
    let text = "assistant-answer ".to_owned() + &"🌍".repeat(ANSWER_BYTES);
    stream.text(id, &text);
    assert!(stream
        .observe_character(None, Duration::ZERO, true)
        .frame
        .answer
        .is_none());
    stream.display(DisplayedThread {
        thread: Some(id.into()),
        index: 0,
        count: 1,
    });
    stream.storage_changed(Some("private disk error and path".into()));
    let public =
        serde_json::to_value(stream.observe_character(None, Duration::ZERO, false).frame).unwrap();
    assert!(public.get("answer").is_none());
    assert!(
        !public.to_string().contains("private") && !public.to_string().contains("assistant-answer")
    );
    let optional = stream.observe_character(None, Duration::ZERO, true).frame;
    let preview = optional.answer.unwrap();
    assert_eq!(preview.provider, "private provider");
    assert!(
        preview.truncated && preview.text.len() <= ANSWER_BYTES && text.starts_with(&preview.text)
    );
    assert!(!serde_json::to_string(&preview)
        .unwrap()
        .contains("private reasoning"));
    stream.display(DisplayedThread::default());
    assert!(stream
        .observe_character(None, Duration::ZERO, true)
        .frame
        .answer
        .is_none());
}
