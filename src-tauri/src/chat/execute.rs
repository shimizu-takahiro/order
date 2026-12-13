//! Runs an accepted turn using the thread-owned state and portable ACP contract.
use super::*;

/// Where a turn's agent session came from.
enum Opened {
    /// The conversation's live session.
    Reused,
    /// The saved session, reopened by the agent.
    Resumed,
    /// A new session: none was saved, or Order closed it.
    New,
    /// A new session because the agent could not reopen the saved one.
    Replaced(String),
}
pub(super) struct Run {
    scope: TurnScope,
    text: String,
    prepared: oneshot::Receiver<Result<Batch>>,
    edge: u32,
    token: CancellationToken,
    adapter: Arc<dyn AgentAdapter>,
    session: Option<Arc<dyn AgentSession>>,
    cwd: PathBuf,
    resume: Option<String>,
    preferred: Option<String>,
    policy: PermissionPolicy,
}
impl Run {
    pub(super) fn begin(
        t: &mut Thread,
        chats: &Chats,
        adapter: Arc<dyn AgentAdapter>,
        replaces: Option<String>,
    ) -> Self {
        let store = &chats.store;

        let turn = t.view.turns.last().unwrap();
        let batch = t.batches.last().unwrap().clone();
        let assets = batch.descriptors(&t.cwd);
        store.record(
            &t.view.id,
            Record::Begin {
                id: turn.id.clone(),
                text: turn.text.clone(),
                assets: assets.clone(),
                started: turn.started,
                retry: replaces.is_some(),
            },
        );
        chats.publish(
            &t.view.id,
            Change::Turn {
                turn: Box::new(turn.snapshot()),
                replaces,
            },
        );
        let text = turn.text.clone();
        let (scope, token, session) = t.begin();
        Self {
            scope,
            text,
            prepared: store.prepare(&t.view.id, batch, assets),
            edge: t.edge,
            token,
            adapter,
            session,
            cwd: t.cwd.clone(),
            resume: t.checkpoint.clone(),
            preferred: t.preferred.clone(),
            policy: t.policy.current(),
        }
    }
    pub(super) fn start(mut self, app: &AppHandle) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let result = self.execute(&app).await;
            let focused = shell::native(&shell::window(&app, "popup")).foreground();
            {
                let chats = app.state::<Chats>();
                let mut b = chats.book.lock().unwrap();
                let read = focused && showing(&b, &self.scope.thread);
                let Ok(t) = b.book.thread(&self.scope.thread) else {
                    return;
                };
                if !t.finish(&self.scope, &result, self.adapter.name(), now_ms(), read) {
                    return;
                }
                let turn = t.view.turns.last().unwrap();
                if let Some(message) = &turn.error {
                    let _ = app.state::<Files>().log.send(serde_json::json!({
                        "event": "turn-failed",
                        "thread": self.scope.thread,
                        "agent": self.adapter.name(),
                        "message": message,
                    }));
                }
                let (ended, cleared, cleared_forms) = (
                    Change::status(turn),
                    Change::approvals(turn),
                    Change::forms(turn),
                );
                chats.store.record(
                    &self.scope.thread,
                    Record::End {
                        status: if turn.status == "interrupted" {
                            "failed"
                        } else {
                            turn.status
                        }
                        .into(),
                        interrupted: turn.status == "interrupted",
                        error: turn.error.clone(),
                        at: turn.ended.unwrap(),
                        session: t.checkpoint.clone(),
                    },
                );
                chats.publish(&t.view.id, cleared);
                chats.publish(&t.view.id, cleared_forms);
                chats.publish(&t.view.id, ended);
            }
            tray(&app);
            let seconds = app.state::<Runtime>().config().popup.auto_hide_seconds;
            if seconds > 0 {
                auto_hide(&app, self.scope.thread, self.scope.turn, seconds);
            }
        });
    }
    async fn open(&self) -> Result<(Arc<dyn AgentSession>, Opened)> {
        let preferred = self.preferred.as_deref();
        let allow = self.policy == PermissionPolicy::AllowAll;
        let Some(resume) = self.resume.as_deref() else {
            let session = self.adapter.open(&self.cwd, None, preferred, allow).await?;
            return Ok((session, Opened::New));
        };
        match self
            .adapter
            .open(&self.cwd, Some(resume), preferred, allow)
            .await
        {
            Ok(session) => Ok((session, Opened::Resumed)),
            // The agent is running but cannot reopen the saved session. A new one
            // continues the conversation from history. Sign-in, launch and crash
            // failures stay errors: the saved session may open once they are fixed.
            Err(e) if e.is::<ResumeUnavailable>() => {
                let session = self.adapter.open(&self.cwd, None, preferred, allow).await?;
                Ok((session, Opened::Replaced(format!("{e:#}"))))
            }
            Err(e) => Err(e),
        }
    }
    async fn execute(&mut self, app: &AppHandle) -> Result<String> {
        let folder = self.cwd.clone();
        ensure!(
            tauri::async_runtime::spawn_blocking(move || folder.is_dir()).await?,
            "Workspace does not exist: {}",
            self.cwd.display()
        );
        let text = self.text.clone();
        let edge = self.edge;
        let durable = tokio::select! {
            biased;
            _ = self.token.cancelled() => return Ok("cancelled".into()),
            result = &mut self.prepared => result.context("History writer stopped")??,
        };
        let (session, opened) = if let Some(s) = self.session.as_ref().filter(|s| s.connected()) {
            (s.clone(), Opened::Reused)
        } else {
            tokio::select! {r=self.open()=>r?,_=self.token.cancelled()=>return Ok("cancelled".into())}
        };
        let chats = app.state::<Chats>();
        let runtime = app.state::<Runtime>();
        let preface = chats.with_runtime(&runtime, |context, b| {
            let t = b.book.thread(&self.scope.thread)?;
            enforce(t, &context.config, &context.prefs, &chats.store);
            let restoring = t.bind_session(
                &self.scope,
                session.clone(),
                self.policy,
                matches!(opened, Opened::New | Opened::Replaced(_)),
                matches!(opened, Opened::Replaced(_)),
            )?;
            if let Opened::Replaced(reason) = &opened {
                let _ = app.state::<Files>().log.send(serde_json::json!({
                    "event": "session-restarted",
                    "thread": self.scope.thread,
                    "agent": self.adapter.name(),
                    "reason": reason,
                }));
            }
            t.view.model = session.model().into();
            chats.store.record(
                &self.scope.thread,
                Record::Model {
                    model: t.view.model.clone(),
                },
            );
            *t.batches.last_mut().unwrap() = durable.clone();
            chats.refresh_render_sources(t);
            let turn = t.view.turns.last_mut().unwrap();
            turn.status = "working";
            let restored = restoring.as_ref().map(|&(_, r)| {
                chats.store.record(
                    &self.scope.thread,
                    Record::Restored {
                        turns: r.turns,
                        omitted: r.omitted,
                    },
                );
                let _ = app.state::<Files>().log.send(serde_json::json!({
                    "event": "context-restored",
                    "thread": self.scope.thread,
                    "turns": r.turns,
                    "omitted": r.omitted,
                }));
                Change::Restored {
                    turn: turn.id.clone(),
                    restored: r,
                }
            });
            let working = Change::status(turn);
            let model = Change::Model {
                model: t.view.model.clone(),
            };
            chats.publish(&t.view.id, model);
            if let Some(change) = restored {
                chats.publish(&t.view.id, change);
            }
            chats.publish(&t.view.id, working);
            Ok::<_, anyhow::Error>(restoring.map(|(text, _)| text))
        })?;
        let mut parts =
            tauri::async_runtime::spawn_blocking(move || durable.prompt(text, edge)).await??;
        if let Some(text) = preface {
            parts.insert(0, Part::Text(text));
        }
        let scope = self.scope.clone();
        let owner = app.clone();
        session
            .prompt(
                parts,
                Arc::new(move |event| update(&owner, &scope, event)),
                self.token.clone(),
            )
            .await
    }
}
fn update(app: &AppHandle, scope: &TurnScope, event: Event) {
    let id = &scope.thread;
    let state = app.state::<Chats>();
    let mut b = state.book.lock().unwrap();
    let Ok(t) = b.book.thread(id) else { return };
    let Some(turn) = t.view.turns.last_mut().filter(|t| t.id == scope.turn) else {
        return;
    };
    let Some(activity) = t.activity.as_mut() else {
        return;
    };
    if !activity.accepts_event(scope, matches!(event, Event::Tool(_))) {
        return;
    }
    let mut wait = None;
    let change = match event {
        Event::Text(s) => {
            turn.text_delta(&s);
            state.presenters.text(id, &s);
            state.store.record(id, Record::Text { text: s });
            None
        }
        Event::Thought(s) => {
            turn.thought.push_str(&s);
            state.store.record(id, Record::Thought { text: s.clone() });
            Some(Change::Thought {
                turn: turn.id.clone(),
                text: s,
            })
        }
        Event::Idle => {
            turn.idle = true;
            turn.status = "finishing";
            Some(Change::status(turn))
        }
        Event::Tool(v) => {
            state.store.record(id, Record::Tool { tool: v.clone() });
            Some(Change::Tool {
                turn: turn.id.clone(),
                tool: turn.tool(v),
            })
        }
        Event::Permission {
            tool,
            options,
            answer,
            closed,
        } => {
            let Some(approval) =
                activity.permission(scope, turn, tool, options, answer, closed.clone())
            else {
                return;
            };
            let request = approval.id.clone();
            state.publish(
                id,
                Change::Tool {
                    turn: turn.id.clone(),
                    tool: approval.tool.clone(),
                },
            );
            state
                .store
                .record(id, Record::Permission { request: approval });
            if t.policy.current() == PermissionPolicy::DenyRequests {
                record_decisions(&state.store, id, activity.deny_permissions(turn));
            } else {
                wait = Some((request, closed));
            }
            Some(Change::approvals(turn))
        }
        Event::Elicitation {
            form,
            answer,
            closed,
        } => {
            let Some(question) = activity.question(scope, turn, form, answer, closed.clone())
            else {
                return;
            };
            state.store.record(
                id,
                Record::Question {
                    id: question.id.clone(),
                    message: question.form.message.clone(),
                },
            );
            wait = Some((question.id, closed));
            Some(Change::forms(turn))
        }
    };
    if let Some(change) = change {
        state.publish(id, change);
    }
    let reveal = wait.is_some() && b.surfaces.popup_thread().is_none();
    if reveal {
        let _ = b.book.select(id);
    }
    drop(b);
    if let Some((request, closed)) = wait {
        wait_for_request_close(app, scope.clone(), request, closed);
        tray(app);
    }
    if reveal {
        let owner = app.clone();
        let _ = app.run_on_main_thread(move || show(&owner));
    }
}

fn wait_for_request_close(
    app: &AppHandle,
    scope: TurnScope,
    request: String,
    closed: CancellationToken,
) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        closed.cancelled().await;
        let chats = app.state::<Chats>();
        {
            let mut book = chats.book.lock().unwrap();
            let Ok(t) = book.book.thread(&scope.thread) else {
                return;
            };
            let Some((turn, activity)) = t.view.turns.last_mut().zip(t.activity.as_mut()) else {
                return;
            };
            if !activity.expire(&scope, turn, &request) {
                return;
            }
            let changes = [Change::approvals(turn), Change::forms(turn)];
            for change in changes {
                chats.publish(&t.view.id, change);
            }
        }
        tray(&app);
    });
}
