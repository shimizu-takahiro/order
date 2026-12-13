use super::{restore, Activity, PermissionDecision, Policy, ThreadView, Turn, TurnScope};
use crate::agent::{AgentSession, CancellationToken, ProviderProfile};
use crate::workspace::WorkspaceId;
use anyhow::{ensure, Context, Result};
use order_core::{catalog::Attachment, settings::PermissionPolicy};
use std::{path::PathBuf, sync::Arc};

/// Open conversations. The caller owns durable storage and attachment leases.
pub struct Book<B> {
    pub threads: Vec<Thread<B>>,
    pub selected: usize,
}

impl<B> Default for Book<B> {
    fn default() -> Self {
        Self {
            threads: Vec::new(),
            selected: 0,
        }
    }
}

impl<B> Book<B> {
    pub fn thread(&mut self, id: &str) -> Result<&mut Thread<B>> {
        self.threads
            .iter_mut()
            .find(|thread| thread.view.id == id)
            .context("Conversation is no longer open")
    }

    pub fn selected(&self) -> Option<&Thread<B>> {
        self.threads.get(self.selected)
    }

    pub fn select(&mut self, id: &str) -> Result<()> {
        self.selected = self
            .threads
            .iter()
            .position(|thread| thread.view.id == id)
            .context("Conversation is no longer available")?;
        Ok(())
    }

    /// Keep the selected, incoming, active and unread conversations. The host
    /// can drop the resources associated with the evicted conversation IDs.
    pub fn evict(&mut self, keep: &str) -> Vec<String> {
        const OPEN_THREADS: usize = 12;
        let mut closed = Vec::new();
        while self.threads.len() > OPEN_THREADS {
            let Some(index) = self
                .threads
                .iter()
                .enumerate()
                .filter(|(i, thread)| {
                    *i != self.selected
                        && thread.view.id != keep
                        && thread.activity.is_none()
                        && !thread.unread
                })
                .min_by_key(|(_, thread)| {
                    thread
                        .view
                        .turns
                        .last()
                        .map_or(0, |turn| turn.ended.unwrap_or(turn.started))
                })
                .map(|(i, _)| i)
            else {
                break;
            };
            closed.push(self.threads.remove(index).view.id);
            if index < self.selected {
                self.selected -= 1;
            }
        }
        closed
    }
}

pub struct Thread<B> {
    pub provider_id: String,
    pub view: ThreadView,
    pub cwd: PathBuf,
    pub workspace_id: Option<WorkspaceId>,
    pub edge: u32,
    pub preferred: Option<String>,
    pub policy: Policy,
    pub profile: Option<ProviderProfile>,
    pub batches: Vec<B>,
    pub checkpoint: Option<String>,
    pub activity: Option<Activity>,
    pub unread: bool,
    session: Option<Arc<dyn AgentSession>>,
}

impl<B> Thread<B> {
    pub fn new(
        view: ThreadView,
        provider_id: String,
        cwd: PathBuf,
        edge: u32,
        preferred: Option<String>,
        policy: Policy,
    ) -> Self {
        Self {
            provider_id,
            view,
            cwd,
            workspace_id: None,
            edge,
            preferred,
            policy,
            profile: None,
            batches: Vec::new(),
            session: None,
            checkpoint: None,
            activity: None,
            unread: false,
        }
    }

    pub fn enforce(
        &mut self,
        configured: PermissionPolicy,
        latest: Option<&ProviderProfile>,
    ) -> (bool, Vec<PermissionDecision>) {
        let previous = self.policy.current();
        let tightened = self.policy.apply(configured);
        let profile_changed = self.profile.as_ref().is_some_and(|old| Some(old) != latest);
        let discard_session = tightened || profile_changed;
        let mut denied = Vec::new();
        if let Some((activity, turn)) = self.activity.as_mut().zip(self.view.turns.last_mut()) {
            if self.policy.current() == PermissionPolicy::DenyRequests {
                denied = activity.deny_permissions(turn);
            }
            if discard_session {
                let _ = activity.stop(turn);
            }
        }
        if discard_session {
            if tightened || self.session.is_some() {
                self.checkpoint = None;
            }
            self.session = None;
            self.profile = None;
        }
        (previous != self.policy.current() || discard_session, denied)
    }

    pub fn current(&self, id: &str) -> Result<&Turn> {
        self.view
            .turns
            .last()
            .filter(|turn| turn.id == id)
            .context("This turn is no longer current")
    }

    pub fn completed_answer(&self) -> Option<&Turn> {
        self.view
            .turns
            .iter()
            .rev()
            .find(|turn| turn.status == "complete" && !turn.raw.trim().is_empty())
    }

    pub fn can_continue(&self) -> Result<()> {
        ensure!(
            self.activity.is_none(),
            "This conversation is still working"
        );
        ensure!(
            self.view
                .turns
                .last()
                .is_none_or(|turn| turn.status != "interrupted"),
            "Retry the interrupted turn to continue"
        );
        Ok(())
    }

    pub fn push(&mut self, text: String, attachments: Vec<Attachment>, batch: B, started: u64) {
        self.view.turns.push(Turn::new(text, attachments, started));
        self.batches.push(batch);
    }

    pub fn retry(&mut self, id: &str, started: u64) -> Result<String> {
        ensure!(
            self.activity.is_none() && matches!(self.current(id)?.status, "failed" | "interrupted"),
            "This turn cannot be retried"
        );
        let turn = self.view.turns.last_mut().unwrap();
        let old = turn.id.clone();
        *turn = Turn::new(turn.text.clone(), turn.attachments.clone(), started);
        Ok(old)
    }

    pub fn begin(&mut self) -> (TurnScope, CancellationToken, Option<Arc<dyn AgentSession>>) {
        let turn = self.view.turns.last().expect("chosen run has a turn");
        let (activity, scope, cancel) = Activity::new(self.view.id.clone(), turn.id.clone());
        self.activity = Some(activity);
        self.unread = false;
        (scope, cancel, self.session.clone())
    }

    pub fn bind_session(
        &mut self,
        scope: &TurnScope,
        session: Arc<dyn AgentSession>,
        previous_policy: PermissionPolicy,
        new: bool,
        replaced: bool,
    ) -> Result<Option<(String, restore::Restored)>> {
        ensure!(
            self.profile.is_some(),
            "The agent profile or workspace permission policy changed. Retry the turn."
        );
        ensure!(
            previous_policy != PermissionPolicy::AllowAll
                || self.policy.current() == PermissionPolicy::AllowAll,
            "The workspace permission policy changed. Retry to continue under the new policy."
        );
        self.activity
            .as_mut()
            .context("This turn is no longer current")?
            .bind(scope, session.clone())?;
        if replaced {
            self.checkpoint = None;
        }
        self.view.model = session.model().into();
        self.session = Some(session);
        if !new {
            return Ok(None);
        }
        let earlier = &self.view.turns[..self.view.turns.len() - 1];
        let past: Vec<_> = earlier
            .iter()
            .map(|turn| restore::Past {
                question: &turn.text,
                files: turn
                    .attachments
                    .iter()
                    .map(|attachment| attachment.name.as_str())
                    .collect(),
                answer: &turn.raw,
                stopped: turn.status != "complete",
            })
            .collect();
        let restored = restore::transcript(&past, restore::BUDGET);
        if let Some((_, counts)) = &restored {
            self.view.turns.last_mut().unwrap().restored = Some(*counts);
        }
        Ok(restored)
    }

    pub fn finish(
        &mut self,
        scope: &TurnScope,
        result: &Result<String>,
        agent: &str,
        ended: u64,
        read: bool,
    ) -> bool {
        if !self
            .activity
            .as_ref()
            .is_some_and(|activity| activity.matches(scope))
        {
            return false;
        }
        let turn = self.view.turns.last_mut().expect("active run has a turn");
        self.activity
            .take()
            .unwrap()
            .finish(turn, result, agent, ended);
        if result.is_err() {
            self.session = None;
        }
        if turn.status == "complete" {
            self.checkpoint = self.session.as_ref().map(|session| session.id().to_owned());
        }
        self.unread = !read;
        true
    }
}
