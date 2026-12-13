//! Conversation and application events shared by independent presenters.

use crate::chat::{Change, ThreadView, Turn};
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

mod character;
mod transport;
pub use character::{
    AnswerPreview, ApplicationEvent, Attention, Behavior, CharacterFrame, CharacterState,
    CommandId, Expression, NoticeLevel, Observation, Outcome,
};
pub use transport::write_character_frames;

const BACKLOG: usize = 256;

#[cfg(test)]
mod tests;

/// An immutable prefix of the answer at the time an event was published.
/// Events share an append-only buffer so a delta does not copy earlier text.
#[derive(Clone, Default)]
pub struct AnswerText {
    buffer: Arc<Mutex<String>>,
    len: usize,
}

impl AnswerText {
    fn from_string(text: String) -> Self {
        Self {
            len: text.len(),
            buffer: Arc::new(Mutex::new(text)),
        }
    }

    fn append(&mut self, delta: &str) {
        let mut buffer = self.buffer.lock().unwrap();
        buffer.push_str(delta);
        self.len = buffer.len();
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn text(&self) -> String {
        self.suffix(0)
    }

    pub fn suffix(&self, offset: usize) -> String {
        let buffer = self.buffer.lock().unwrap();
        buffer.get(offset..self.len).unwrap_or_default().to_owned()
    }

    fn prefix(&self, max_bytes: usize) -> String {
        let buffer = self.buffer.lock().unwrap();
        character::prefix(&buffer[..self.len], max_bytes).to_owned()
    }

    pub fn has_answer(&self) -> bool {
        !self.buffer.lock().unwrap()[..self.len].trim().is_empty()
    }
}

#[derive(Clone)]
pub struct PresentedTurn {
    pub turn: Turn,
    pub answer: AnswerText,
}

#[derive(Clone)]
pub struct PresentedThread {
    pub workspace: String,
    pub provider: String,
    pub model: String,
    pub turns: Vec<PresentedTurn>,
}

#[derive(Clone, Default)]
pub struct DisplayedThread {
    pub thread: Option<String>,
    pub index: usize,
    pub count: usize,
}

#[derive(Clone)]
pub enum Update {
    Opened(Arc<PresentedThread>),
    Archived,
    Display(DisplayedThread),
    StorageChanged(Option<String>),
    Turn(Change),
    Text,
    Application(ApplicationEvent),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Started,
    Streaming,
    Thinking,
    UsingTool,
    NeedsApproval,
    AsksQuestion,
    Completed,
    Failed,
    Stopped,
    Updated,
}

#[derive(Clone)]
pub struct PresenterEvent {
    pub thread: String,
    pub provider: String,
    pub answer: AnswerText,
    pub kind: Kind,
    pub update: Update,
}

#[derive(Clone, Default)]
pub struct Projection {
    pub threads: HashMap<String, PresentedThread>,
    pub display: DisplayedThread,
    pub writer_error: Option<String>,
    activity: character::Activity,
    revision: u64,
}

impl Projection {
    pub fn apply(&mut self, event: &PresenterEvent) {
        self.apply_at(event, Instant::now());
    }

    fn apply_at(&mut self, event: &PresenterEvent, now: Instant) {
        self.revision += 1;
        match &event.update {
            Update::Opened(thread) => {
                self.threads
                    .insert(event.thread.clone(), (**thread).clone());
            }
            Update::Archived => {
                self.threads.remove(&event.thread);
            }
            Update::Display(display) => self.display = display.clone(),
            Update::StorageChanged(error) => self.writer_error.clone_from(error),
            Update::Text => {
                if let Some(turn) = self
                    .threads
                    .get_mut(&event.thread)
                    .and_then(|t| t.turns.last_mut())
                {
                    turn.answer = event.answer.clone();
                }
            }
            Update::Turn(change) => {
                if let Some(thread) = self.threads.get_mut(&event.thread) {
                    thread.apply(change);
                    self.activity.turn_changed(event.kind, now);
                }
            }
            Update::Application(event) => self.activity.apply(*event, now),
        }
    }

    fn displayed_answer(&self) -> Option<AnswerText> {
        let thread = self.threads.get(self.display.thread.as_ref()?)?;
        thread
            .turns
            .iter()
            .rev()
            .find(|t| t.answer.has_answer())
            .map(|t| t.answer.clone())
    }
}

impl PresentedThread {
    fn apply(&mut self, change: &Change) {
        match change {
            Change::Turn { turn, replaces } => {
                let next = PresentedTurn {
                    turn: turn.snapshot(),
                    answer: AnswerText::default(),
                };
                if let Some(old) = replaces
                    .as_ref()
                    .and_then(|id| self.turns.last_mut().filter(|t| t.turn.id == *id))
                {
                    *old = next;
                } else {
                    self.turns.push(next);
                }
            }
            Change::Model { model } => self.model.clone_from(model),
            _ => {
                let Some(turn) = self.turns.last_mut().map(|t| &mut t.turn) else {
                    return;
                };
                match change {
                    Change::Thought { text, .. } => turn.thought.push_str(text),
                    Change::Tool { tool, .. } => {
                        turn.tool(tool.clone());
                    }
                    Change::Approvals {
                        approvals,
                        decisions,
                        ..
                    } => {
                        turn.approvals.clone_from(approvals);
                        turn.decisions.clone_from(decisions);
                    }
                    Change::Forms { forms, .. } => turn.forms.clone_from(forms),
                    Change::Status {
                        status,
                        error,
                        ended,
                        ..
                    } => {
                        turn.status = status;
                        turn.error.clone_from(error);
                        turn.ended = *ended;
                    }
                    Change::Restored { restored, .. } => turn.restored = Some(*restored),
                    _ => {}
                }
            }
        }
    }
}

/// Publishers update replay and enqueue under one lock. Subscribers pull events
/// independently and can reattach to a consistent projection after a gap.
pub struct PresenterStream {
    replay: Mutex<Projection>,
    events: broadcast::Sender<PresenterEvent>,
    changed: Condvar,
}

impl Default for PresenterStream {
    fn default() -> Self {
        let (events, _) = broadcast::channel(BACKLOG);
        Self {
            replay: Mutex::default(),
            events,
            changed: Condvar::new(),
        }
    }
}

impl PresenterStream {
    pub fn subscribe(&self) -> (Projection, broadcast::Receiver<PresenterEvent>) {
        let replay = self.replay.lock().unwrap();
        (replay.clone(), self.events.subscribe())
    }

    pub fn open(&self, thread: &ThreadView) {
        let turns = thread
            .turns
            .iter()
            .map(|turn| PresentedTurn {
                turn: turn.snapshot(),
                answer: AnswerText::from_string(turn.raw.clone()),
            })
            .collect();
        self.publish(
            &thread.id,
            Kind::Updated,
            Update::Opened(Arc::new(PresentedThread {
                workspace: thread.workspace.clone(),
                provider: thread.provider.clone(),
                model: thread.model.clone(),
                turns,
            })),
        );
    }

    pub fn archive(&self, id: &str) {
        self.publish(id, Kind::Updated, Update::Archived);
    }

    pub fn display(&self, display: DisplayedThread) {
        let id = display.thread.clone().unwrap_or_default();
        self.publish(&id, Kind::Updated, Update::Display(display));
    }

    pub fn storage_changed(&self, error: Option<String>) {
        self.publish("", Kind::Updated, Update::StorageChanged(error));
    }

    pub fn application(&self, event: ApplicationEvent) {
        self.publish("", Kind::Updated, Update::Application(event));
    }

    /// A latest-state cursor for the external renderer. Slow readers skip to
    /// the same projection as a new subscriber and never queue frames.
    pub fn observe_character(
        &self,
        after: Option<u64>,
        timeout: Duration,
        include_answer: bool,
    ) -> Observation {
        let replay = self.replay.lock().unwrap();
        let (replay, _) = self
            .changed
            .wait_timeout_while(replay, timeout, |current| after == Some(current.revision))
            .unwrap();
        replay.observe_character(Instant::now(), include_answer)
    }

    pub fn change(&self, id: &str, change: Change) {
        let kind = match &change {
            Change::Turn { .. } => Kind::Started,
            Change::Thought { .. } => Kind::Thinking,
            Change::Tool { .. } => Kind::UsingTool,
            Change::Approvals { approvals, .. } if !approvals.is_empty() => Kind::NeedsApproval,
            Change::Forms { forms, .. } if !forms.is_empty() => Kind::AsksQuestion,
            Change::Status {
                status: "complete", ..
            } => Kind::Completed,
            Change::Status {
                status: "failed" | "interrupted",
                ..
            } => Kind::Failed,
            Change::Status {
                status: "cancelled",
                ..
            } => Kind::Stopped,
            _ => Kind::Updated,
        };
        self.publish(id, kind, Update::Turn(change));
    }

    pub fn text(&self, id: &str, delta: &str) {
        let mut replay = self.replay.lock().unwrap();
        let Some(thread) = replay.threads.get_mut(id) else {
            return;
        };
        let Some(turn) = thread.turns.last_mut() else {
            return;
        };
        turn.answer.append(delta);
        let event = PresenterEvent {
            thread: id.into(),
            provider: thread.provider.clone(),
            answer: turn.answer.clone(),
            kind: Kind::Streaming,
            update: Update::Text,
        };
        replay.revision += 1;
        let _ = self.events.send(event);
        self.changed.notify_all();
    }

    pub fn displayed_answer(&self) -> Option<String> {
        let answer = self.replay.lock().unwrap().displayed_answer()?;
        Some(answer.text())
    }

    fn publish(&self, id: &str, kind: Kind, update: Update) {
        let mut replay = self.replay.lock().unwrap();
        let mut event = PresenterEvent {
            thread: id.into(),
            provider: String::new(),
            answer: AnswerText::default(),
            kind,
            update,
        };
        // Keep the context of an archived thread available to subscribers too.
        if !matches!(event.update, Update::Archived) {
            replay.apply(&event);
        }
        if let Some(thread) = replay.threads.get(id) {
            event.provider.clone_from(&thread.provider);
            if let Some(turn) = thread.turns.last() {
                event.answer = turn.answer.clone();
            }
        }
        if matches!(event.update, Update::Archived) {
            replay.apply(&event);
        }
        let _ = self.events.send(event);
        self.changed.notify_all();
    }
}
