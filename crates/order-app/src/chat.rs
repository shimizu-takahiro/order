//! Portable conversation state and scoped requests.
mod book;
pub use book::{Book, Thread};
mod change;
pub use change::Change;
pub mod restore;
pub mod surfaces;
pub mod wire;

use crate::agent::{
    AgentSession, CancellationToken, ElicitationAnswer, ElicitationForm, OptionChoice, Tool,
};
use anyhow::{ensure, Context, Result};
use order_core::{catalog::Attachment, settings::PermissionPolicy};
use restore::Restored;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Question {
    pub id: String,
    pub form: ElicitationForm,
}

#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Approval {
    pub id: String,
    pub tool: Tool,
    pub options: Vec<OptionChoice>,
}
#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Decision {
    pub title: String,
    pub label: String,
    pub automatic: bool,
}
#[derive(Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Turn {
    pub id: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    #[serde(skip)]
    pub raw: String,
    pub decisions: Vec<Decision>,
    // Earlier turns sent ahead of this one to a new agent session.
    pub restored: Option<Restored>,
    pub thought: String,
    pub tools: Vec<Tool>,
    pub approvals: Vec<Approval>,
    pub forms: Vec<Question>,
    pub status: &'static str,
    pub error: Option<String>,
    pub started: u64,
    pub ended: Option<u64>,
    /// Copilot reported `assistant.idle`: the answer is finished even if the
    /// prompt response waits for background work (ADR 0003, decision 6).
    #[serde(skip)]
    pub idle: bool,
}
impl Turn {
    pub fn new(text: String, attachments: Vec<Attachment>, started: u64) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            text,
            attachments,
            raw: String::new(),
            decisions: vec![],
            restored: None,
            thought: String::new(),
            tools: vec![],
            approvals: vec![],
            forms: vec![],
            status: "starting",
            error: None,
            started,
            ended: None,
            idle: false,
        }
    }
    pub fn text_delta(&mut self, s: &str) {
        self.raw.push_str(s);
    }

    /// Capture the serializable turn without copying the raw answer.
    pub fn snapshot(&self) -> Self {
        Self {
            id: self.id.clone(),
            text: self.text.clone(),
            attachments: self.attachments.clone(),
            raw: String::new(),
            decisions: self.decisions.clone(),
            restored: self.restored,
            thought: self.thought.clone(),
            tools: self.tools.clone(),
            approvals: self.approvals.clone(),
            forms: self.forms.clone(),
            status: self.status,
            error: self.error.clone(),
            started: self.started,
            ended: self.ended,
            idle: self.idle,
        }
    }
    pub fn resolve(&mut self, id: &str, label: String, automatic: bool) {
        if let Some(i) = self.approvals.iter().position(|a| a.id == id) {
            let req = self.approvals.remove(i);
            self.decisions.push(Decision {
                title: req.tool.title.unwrap_or_else(|| "Tool request".into()),
                label,
                automatic,
            });
        }
    }
    pub fn tool(&mut self, update: Tool) -> Tool {
        if let Some(old) = self.tools.iter_mut().find(|t| t.id == update.id) {
            if update.kind.is_some() {
                old.kind = update.kind
            }
            if !update.paths.is_empty() {
                old.paths = update.paths
            }
            if update.title.is_some() {
                old.title = update.title
            }
            if update.detail.is_some() {
                old.detail = update.detail
            }
            if update.status.is_some() {
                old.status = update.status
            }
            old.clone()
        } else {
            self.tools.push(update.clone());
            update
        }
    }
}
#[derive(Clone, Serialize)]
pub struct ThreadView {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub provider: String,
    pub model: String,
    pub turns: Vec<Turn>,
}

pub struct Policy {
    origin: PermissionPolicy,
    current: PermissionPolicy,
}

impl Policy {
    pub fn new(origin: PermissionPolicy, configured: PermissionPolicy) -> Self {
        let mut policy = Self {
            origin,
            current: origin,
        };
        policy.apply(configured);
        policy
    }

    pub fn current(&self) -> PermissionPolicy {
        self.current
    }

    /// Leaving allow-all invalidates the session opened under that policy.
    pub fn apply(&mut self, configured: PermissionPolicy) -> bool {
        use PermissionPolicy::*;
        let next = match (self.origin, configured) {
            (DenyRequests, _) | (_, DenyRequests) => DenyRequests,
            (AllowAll, AllowAll) => AllowAll,
            _ => Ask,
        };
        std::mem::replace(&mut self.current, next) == AllowAll && next != AllowAll
    }
}

/// Each prompt has its own scope. The session must be bound before events or
/// replies can use that scope, even when a process serves several sessions.
#[derive(Clone, PartialEq, Eq)]
pub struct TurnScope {
    pub thread: String,
    pub turn: String,
    binding: Uuid,
}

pub struct Activity {
    scope: TurnScope,
    session: Option<Arc<dyn AgentSession>>,
    cancel: CancellationToken,
    requests: HashMap<String, Responder>,
}

enum Reply {
    Permission(oneshot::Sender<Option<String>>),
    Form(oneshot::Sender<ElicitationAnswer>),
}

struct Responder {
    closed: CancellationToken,
    reply: Reply,
}

pub struct PermissionDecision {
    pub id: String,
    pub label: String,
    pub automatic: bool,
}

impl Activity {
    pub fn new(thread: String, turn: String) -> (Self, TurnScope, CancellationToken) {
        let scope = TurnScope {
            thread,
            turn,
            binding: Uuid::new_v4(),
        };
        let cancel = CancellationToken::new();
        (
            Self {
                scope: scope.clone(),
                session: None,
                cancel: cancel.clone(),
                requests: HashMap::new(),
            },
            scope,
            cancel,
        )
    }

    pub fn matches(&self, scope: &TurnScope) -> bool {
        self.scope == *scope
    }

    pub fn bind(&mut self, scope: &TurnScope, session: Arc<dyn AgentSession>) -> Result<()> {
        ensure!(self.matches(scope), "This turn is no longer current");
        ensure!(!self.cancel.is_cancelled(), "This turn was stopped");
        ensure!(self.session.is_none(), "This turn already has a session");
        ensure!(session.connected(), "The agent session disconnected");
        self.session = Some(session);
        Ok(())
    }

    pub fn disconnected(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.connected())
    }

    pub fn accepts_event(&self, scope: &TurnScope, final_tool: bool) -> bool {
        self.matches(scope) && self.session.is_some() && (final_tool || !self.cancel.is_cancelled())
    }

    pub fn has_requests(&self) -> bool {
        !self.cancel.is_cancelled()
            && !self.disconnected()
            && self.requests.values().any(|r| !r.closed.is_cancelled())
    }

    pub fn stop(&mut self, turn: &mut Turn) -> Result<()> {
        ensure!(self.scope.turn == turn.id, "This turn is no longer current");
        ensure!(!self.cancel.is_cancelled(), "This turn is already stopping");
        self.cancel.cancel();
        self.clear(turn);
        turn.status = "stopping";
        Ok(())
    }

    pub fn clear(&mut self, turn: &mut Turn) {
        self.requests.clear();
        turn.approvals.clear();
        turn.forms.clear();
    }

    fn register(
        &mut self,
        scope: &TurnScope,
        closed: CancellationToken,
        reply: Reply,
    ) -> Option<String> {
        if !self.accepts_event(scope, false) || self.disconnected() || closed.is_cancelled() {
            return None;
        }
        let id = Uuid::new_v4().to_string();
        self.requests
            .insert(id.clone(), Responder { closed, reply });
        Some(id)
    }

    pub fn permission(
        &mut self,
        scope: &TurnScope,
        turn: &mut Turn,
        tool: Tool,
        options: Vec<OptionChoice>,
        answer: oneshot::Sender<Option<String>>,
        closed: CancellationToken,
    ) -> Option<Approval> {
        let id = self.register(scope, closed, Reply::Permission(answer))?;
        let tool = turn.tool(tool);
        let request = Approval { id, tool, options };
        turn.approvals.push(request.clone());
        Some(request)
    }

    pub fn question(
        &mut self,
        scope: &TurnScope,
        turn: &mut Turn,
        form: ElicitationForm,
        answer: oneshot::Sender<ElicitationAnswer>,
        closed: CancellationToken,
    ) -> Option<Question> {
        let id = self.register(scope, closed, Reply::Form(answer))?;
        let request = Question { id, form };
        turn.forms.push(request.clone());
        Some(request)
    }

    fn responder(&self, turn: &Turn, request: &str) -> Result<&Responder> {
        ensure!(
            self.scope.turn == turn.id
                && !self.cancel.is_cancelled()
                && self.session.as_ref().is_some_and(|s| s.connected()),
            "The agent closed this request"
        );
        self.requests
            .get(request)
            .filter(|r| !r.closed.is_cancelled())
            .context("The agent closed this request")
    }

    pub fn live_request(&self, turn: &Turn, request: &str) -> bool {
        self.responder(turn, request).is_ok()
    }

    pub fn deny_permissions(&mut self, turn: &mut Turn) -> Vec<PermissionDecision> {
        let mut decisions = Vec::new();
        for request in turn.approvals.clone() {
            let Some(Responder {
                reply: Reply::Permission(sender),
                closed,
            }) = self.requests.remove(&request.id)
            else {
                continue;
            };
            let option = request
                .options
                .iter()
                .find(|o| o.kind == "reject_once")
                .map(|o| o.id.clone());
            if !closed.is_cancelled() && sender.send(option).is_ok() {
                let label = "Denied by workspace policy".to_owned();
                turn.resolve(&request.id, label.clone(), true);
                decisions.push(PermissionDecision {
                    id: request.id,
                    label,
                    automatic: true,
                });
            } else {
                turn.approvals.retain(|a| a.id != request.id);
            }
        }
        decisions
    }

    pub fn decide(
        &mut self,
        turn: &mut Turn,
        policy: &Policy,
        request: &str,
        option: Option<String>,
    ) -> Result<PermissionDecision> {
        ensure!(
            policy.current() != PermissionPolicy::DenyRequests,
            "Permission requests are denied by workspace policy"
        );
        ensure!(
            matches!(self.responder(turn, request)?.reply, Reply::Permission(_)),
            "Choose a permission request"
        );
        let approval = turn
            .approvals
            .iter()
            .find(|r| r.id == request)
            .context("Permission request expired")?;
        let label = match option.as_ref() {
            Some(option) => approval
                .options
                .iter()
                .find(|o| o.id == *option)
                .context("That permission option was not offered")?
                .name
                .clone(),
            None => "Declined".into(),
        };
        let Some(Responder {
            reply: Reply::Permission(sender),
            closed,
        }) = self.requests.remove(request)
        else {
            unreachable!()
        };
        if closed.is_cancelled() || sender.send(option).is_err() {
            turn.approvals.retain(|r| r.id != request);
            anyhow::bail!("The agent closed this request");
        }
        turn.resolve(request, label.clone(), false);
        Ok(PermissionDecision {
            id: request.into(),
            label,
            automatic: false,
        })
    }

    pub fn elicit(
        &mut self,
        turn: &mut Turn,
        request: &str,
        answer: ElicitationAnswer,
    ) -> Result<()> {
        ensure!(
            matches!(self.responder(turn, request)?.reply, Reply::Form(_)),
            "Choose a question"
        );
        let question = turn
            .forms
            .iter()
            .find(|r| r.id == request)
            .context("Question expired")?;
        let title = question.form.message.clone();
        if let ElicitationAnswer::Accept { content } = &answer {
            question.form.validate(content)?;
        }
        let Some(Responder {
            reply: Reply::Form(sender),
            closed,
        }) = self.requests.remove(request)
        else {
            unreachable!()
        };
        turn.forms.retain(|a| a.id != request);
        let label = match &answer {
            ElicitationAnswer::Accept { .. } => "Answered",
            ElicitationAnswer::Decline => "Declined",
            ElicitationAnswer::Cancel => "Cancelled",
        };
        ensure!(
            !closed.is_cancelled() && sender.send(answer).is_ok(),
            "The agent closed this request"
        );
        turn.decisions.push(Decision {
            title,
            label: label.into(),
            automatic: false,
        });
        Ok(())
    }

    pub fn expire(&mut self, scope: &TurnScope, turn: &mut Turn, request: &str) -> bool {
        if !self.matches(scope) || self.requests.remove(request).is_none() {
            return false;
        }
        turn.approvals.retain(|r| r.id != request);
        turn.forms.retain(|r| r.id != request);
        true
    }

    pub fn finish(mut self, turn: &mut Turn, result: &Result<String>, agent: &str, ended: u64) {
        self.clear(turn);
        turn.ended = Some(ended);
        let (status, error) = match result.as_deref() {
            Ok("end_turn") => ("complete", None),
            Ok("cancelled") if turn.idle => ("complete", None),
            Ok("cancelled") => ("cancelled", None),
            Ok("refusal") => (
                "failed",
                Some(format!(
                    "{agent} declined this request. It is not part of the conversation's context."
                )),
            ),
            Ok("max_tokens") => (
                "failed",
                Some(format!("{agent} stopped at its output token limit.")),
            ),
            Ok("max_turn_requests") => (
                "failed",
                Some(format!(
                    "{agent} stopped after its maximum number of model requests for one turn."
                )),
            ),
            Ok(other) => ("failed", Some(format!("{agent} stopped: {other}"))),
            Err(_) if self.cancel.is_cancelled() && turn.idle => ("complete", None),
            Err(_) if self.cancel.is_cancelled() => ("cancelled", None),
            Err(error) if self.disconnected() => ("interrupted", Some(format!("{error:#}"))),
            Err(error) => ("failed", Some(format!("{error:#}"))),
        };
        turn.status = status;
        turn.error = error;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Listener, Part};
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Session(AtomicBool);

    #[async_trait::async_trait]
    impl AgentSession for Session {
        fn id(&self) -> &str {
            "agent-session"
        }
        fn model(&self) -> &str {
            "scripted"
        }
        fn connected(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
        async fn prompt(&self, _: Vec<Part>, _: Listener, _: CancellationToken) -> Result<String> {
            unreachable!()
        }
    }

    fn begin(thread: &str) -> (Turn, Activity, TurnScope, Arc<Session>) {
        let turn = Turn::new("Question".into(), Vec::new(), 1);
        let (mut activity, scope, _) = Activity::new(thread.into(), turn.id.clone());
        let session = Arc::new(Session(AtomicBool::new(true)));
        activity.bind(&scope, session.clone()).unwrap();
        (turn, activity, scope, session)
    }

    fn options() -> Vec<OptionChoice> {
        vec![
            OptionChoice {
                id: "1".into(),
                name: "Allow".into(),
                kind: "allow_once".into(),
            },
            OptionChoice {
                id: "2".into(),
                name: "Deny".into(),
                kind: "reject_once".into(),
            },
        ]
    }

    #[test]
    fn matching_option_ids_in_concurrent_sessions_cannot_cross_threads() {
        let (mut first, mut a, first_scope, _) = begin("first");
        let (mut second, mut b, second_scope, _) = begin("second");
        let (a_send, mut a_recv) = oneshot::channel();
        let (b_send, mut b_recv) = oneshot::channel();
        let a_request = a
            .permission(
                &first_scope,
                &mut first,
                Tool::default(),
                options(),
                a_send,
                CancellationToken::new(),
            )
            .unwrap();
        let b_request = b
            .permission(
                &second_scope,
                &mut second,
                Tool::default(),
                options(),
                b_send,
                CancellationToken::new(),
            )
            .unwrap();
        let policy = Policy::new(PermissionPolicy::Ask, PermissionPolicy::AllowAll);

        assert!(!a.accepts_event(&second_scope, false));
        assert!(a
            .decide(&mut first, &policy, &b_request.id, Some("1".into()))
            .is_err());
        assert!(a
            .decide(&mut first, &policy, &a_request.id, Some("unoffered".into()))
            .is_err());
        assert!(a
            .decide(&mut second, &policy, &a_request.id, Some("1".into()))
            .is_err());
        assert!(a_recv.try_recv().is_err());
        assert!(b_recv.try_recv().is_err());
        a.decide(&mut first, &policy, &a_request.id, Some("1".into()))
            .unwrap();
        assert_eq!(a_recv.try_recv().unwrap().as_deref(), Some("1"));
        assert!(a
            .decide(&mut first, &policy, &a_request.id, Some("1".into()))
            .is_err());
        b.decide(&mut second, &policy, &b_request.id, Some("2".into()))
            .unwrap();
        assert_eq!(b_recv.try_recv().unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn policy_reload_denies_live_permissions_and_cannot_weaken_origin() {
        let (mut turn, mut activity, scope, _) = begin("thread");
        let (send, mut recv) = oneshot::channel();
        let request = activity
            .permission(
                &scope,
                &mut turn,
                Tool::default(),
                options(),
                send,
                CancellationToken::new(),
            )
            .unwrap();
        let mut policy = Policy::new(PermissionPolicy::Ask, PermissionPolicy::AllowAll);
        assert_eq!(policy.current(), PermissionPolicy::Ask);
        assert!(!policy.apply(PermissionPolicy::DenyRequests));
        assert!(activity
            .decide(&mut turn, &policy, &request.id, Some("1".into()))
            .is_err());
        let decisions = activity.deny_permissions(&mut turn);
        assert_eq!(decisions[0].id, request.id);
        assert!(decisions[0].automatic);
        assert_eq!(recv.try_recv().unwrap().as_deref(), Some("2"));
        assert_eq!(turn.decisions.len(), 1);

        let mut originally_permissive =
            Policy::new(PermissionPolicy::AllowAll, PermissionPolicy::AllowAll);
        assert!(originally_permissive.apply(PermissionPolicy::Ask));
        assert!(!originally_permissive.apply(PermissionPolicy::DenyRequests));
    }

    #[test]
    fn only_valid_form_answers_consume_the_responder() {
        let (mut turn, mut activity, scope, _) = begin("thread");
        let (send, mut recv) = oneshot::channel();
        let form = ElicitationForm::from_schema(
            "Choose a size",
            &serde_json::json!({
                "type": "object",
                "properties": { "size": { "type": "integer", "minimum": 1, "maximum": 5 } },
                "required": ["size"]
            }),
        )
        .unwrap();
        let question = activity
            .question(&scope, &mut turn, form, send, CancellationToken::new())
            .unwrap();
        let answer = |size| ElicitationAnswer::Accept {
            content: serde_json::json!({ "size": size })
                .as_object()
                .unwrap()
                .clone(),
        };
        assert!(activity.elicit(&mut turn, &question.id, answer(9)).is_err());
        assert!(activity.has_requests());
        activity.elicit(&mut turn, &question.id, answer(2)).unwrap();
        let ElicitationAnswer::Accept { content } = recv.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(content["size"], 2);
        assert!(activity
            .elicit(&mut turn, &question.id, ElicitationAnswer::Decline)
            .is_err());
    }

    #[test]
    fn expiry_stop_and_disconnect_invalidate_requests() {
        let (mut turn, mut activity, scope, _) = begin("thread");
        let (send, mut recv) = oneshot::channel();
        let closed = CancellationToken::new();
        let request = activity
            .permission(
                &scope,
                &mut turn,
                Tool::default(),
                options(),
                send,
                closed.clone(),
            )
            .unwrap();
        closed.cancel();
        let policy = Policy::new(PermissionPolicy::Ask, PermissionPolicy::Ask);
        assert!(activity
            .decide(&mut turn, &policy, &request.id, None)
            .is_err());
        assert!(activity.expire(&scope, &mut turn, &request.id));
        assert!(matches!(
            recv.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));

        let (send, mut recv) = oneshot::channel();
        let request = activity
            .permission(
                &scope,
                &mut turn,
                Tool::default(),
                options(),
                send,
                CancellationToken::new(),
            )
            .unwrap();
        activity.stop(&mut turn).unwrap();
        assert!(activity
            .decide(&mut turn, &policy, &request.id, None)
            .is_err());
        assert!(matches!(
            recv.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));

        let (mut turn, activity, _, session) = begin("peer");
        session.0.store(false, Ordering::SeqCst);
        activity.finish(&mut turn, &Err(anyhow::anyhow!("Agent exited")), "Agent", 2);
        assert_eq!(turn.status, "interrupted");
        assert_eq!(turn.error.as_deref(), Some("Agent exited"));
    }
}
