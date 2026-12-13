use super::*;
use crate::{
    agent::{ElicitationForm, Tool},
    chat::{Approval, Question},
};
use broadcast::error::TryRecvError;

fn thread(id: &str, turns: Vec<Turn>) -> ThreadView {
    ThreadView {
        id: id.into(),
        title: "Conversation".into(),
        workspace: "Workspace".into(),
        provider: format!("Scripted {id}"),
        model: "scripted-model".into(),
        turns,
    }
}

fn begin(stream: &PresenterStream, id: &str) -> String {
    let turn = Turn::new("Prompt".into(), vec![], 1);
    stream.change(
        id,
        Change::Turn {
            turn: Box::new(turn.snapshot()),
            replaces: None,
        },
    );
    turn.id
}

fn status(turn: &str, status: &'static str) -> Change {
    Change::Status {
        turn: turn.into(),
        status,
        error: (status == "failed").then(|| "The script failed".into()),
        ended: Some(2),
    }
}

fn approval(turn: &str, tool: Tool) -> Change {
    Change::Approvals {
        turn: turn.into(),
        approvals: vec![Approval {
            id: "approve".into(),
            tool,
            options: vec![],
        }],
        decisions: vec![],
    }
}

fn question(turn: &str) -> Change {
    Change::Forms {
        turn: turn.into(),
        forms: vec![Question {
            id: "question".into(),
            form: ElicitationForm {
                message: "Select a value".into(),
                title: None,
                description: None,
                fields: vec![],
            },
        }],
    }
}

#[test]
fn a_second_presenter_receives_the_same_lifecycle_for_a_hidden_thread() {
    let stream = PresenterStream::default();
    stream.open(&thread("visible", vec![]));
    stream.open(&thread("hidden", vec![]));
    stream.display(DisplayedThread {
        thread: Some("visible".into()),
        index: 0,
        count: 2,
    });
    let (mut popup, mut events) = stream.subscribe();
    let (_, mut observer) = stream.subscribe();

    let turn = begin(&stream, "hidden");
    stream.text("hidden", "First");
    stream.change(
        "hidden",
        Change::Thought {
            turn: turn.clone(),
            text: "Thinking".into(),
        },
    );
    let tool = Tool {
        id: "tool".into(),
        title: Some("Read file".into()),
        ..Tool::default()
    };
    stream.change(
        "hidden",
        Change::Tool {
            turn: turn.clone(),
            tool: tool.clone(),
        },
    );
    stream.change("hidden", approval(&turn, tool));
    stream.change("hidden", question(&turn));
    stream.text("hidden", " β");
    stream.change("hidden", status(&turn, "complete"));
    let turn = begin(&stream, "hidden");
    stream.text("hidden", "Only partly done");
    stream.change("hidden", status(&turn, "failed"));
    let turn = begin(&stream, "hidden");
    stream.change("hidden", status(&turn, "cancelled"));

    for (kind, text) in [
        (Kind::Started, ""),
        (Kind::Streaming, "First"),
        (Kind::Thinking, "First"),
        (Kind::UsingTool, "First"),
        (Kind::NeedsApproval, "First"),
        (Kind::AsksQuestion, "First"),
        (Kind::Streaming, "First β"),
        (Kind::Completed, "First β"),
        (Kind::Started, ""),
        (Kind::Streaming, "Only partly done"),
        (Kind::Failed, "Only partly done"),
        (Kind::Started, ""),
        (Kind::Stopped, ""),
    ] {
        let event = events.try_recv().unwrap();
        popup.apply(&event);
        let same = observer.try_recv().unwrap();
        for event in [event, same] {
            assert_eq!(event.kind, kind);
            assert_eq!(event.thread, "hidden");
            assert_eq!(event.provider, "Scripted hidden");
            assert_eq!(event.answer.text(), text);
        }
    }
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    assert!(matches!(observer.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(popup.display.thread.as_deref(), Some("visible"));
    assert_eq!(popup.threads["hidden"].turns[0].answer.text(), "First β");
}

#[test]
fn a_lagged_presenter_replays_restored_history_and_pending_requests() {
    let stream = PresenterStream::default();
    let mut restored = Turn::new("Earlier prompt".into(), vec![], 0);
    restored.text_delta("Earlier answer");
    restored.status = "complete";
    restored.ended = Some(1);
    stream.open(&thread("saved", vec![restored]));
    stream.display(DisplayedThread {
        thread: Some("saved".into()),
        index: 0,
        count: 1,
    });
    assert_eq!(stream.displayed_answer().as_deref(), Some("Earlier answer"));

    let (_, mut lagged) = stream.subscribe();
    let turn = begin(&stream, "saved");
    for _ in 0..BACKLOG {
        stream.text("saved", "β");
    }
    let tool = Tool {
        id: "tool".into(),
        ..Tool::default()
    };
    stream.change(
        "saved",
        Change::Tool {
            turn: turn.clone(),
            tool: tool.clone(),
        },
    );
    stream.change("saved", approval(&turn, tool));
    stream.change("saved", question(&turn));
    assert!(matches!(lagged.try_recv(), Err(TryRecvError::Lagged(_))));

    let (mut popup, mut next) = stream.subscribe();
    let turns = &popup.threads["saved"].turns;
    assert_eq!(turns[0].answer.text(), "Earlier answer");
    assert_eq!(turns[1].answer.text(), "β".repeat(BACKLOG));
    assert_eq!(turns[1].turn.tools[0].id, "tool");
    assert_eq!(turns[1].turn.approvals[0].id, "approve");
    assert_eq!(turns[1].turn.forms[0].id, "question");
    assert_eq!(turns[1].answer.suffix(1), "");
    assert_eq!(turns[1].answer.suffix(usize::MAX), "");
    assert!(matches!(next.try_recv(), Err(TryRecvError::Empty)));

    stream.text("saved", " end");
    popup.apply(&next.try_recv().unwrap());
    let expected = format!("{} end", "β".repeat(BACKLOG));
    assert_eq!(popup.threads["saved"].turns[1].answer.text(), expected);
    assert_eq!(
        stream.displayed_answer().as_deref(),
        Some(expected.as_str())
    );
}
