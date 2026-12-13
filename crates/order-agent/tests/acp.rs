//! ACP turn handling against a scripted Node.js agent: stop reasons, late tool
//! updates after cancel, and an agent that ignores cancel.
use order_agent::{
    AcpAdapter, AgentAdapter, AgentSession, CancellationToken, ElicitationAnswer, ElicitationForm,
    Event, Part, ResumeUnavailable,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

const AGENT: &str = r#"
const rl = require('readline').createInterface({ input: process.stdin });
const send = (v) => process.stdout.write(JSON.stringify(v) + '\n');
const update = (sessionId, update) =>
  send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } });
const chunk = (sessionId, text) => update(sessionId, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text } });
const done = (id, stopReason = 'end_turn') => send({ jsonrpc: '2.0', id, result: { stopReason } });
const pending = {};
const forms = new Map();
let questionId = 0;
let n = 0;
rl.on('line', (line) => {
  const msg = JSON.parse(line);
  const p = msg.params || {};
  if (msg.id === 'perm-1' && !msg.method) {
    for (const t of Object.values(pending)) if (t.order) t.order.push('answer:' + msg.result.outcome.outcome);
    return;
  }
  if (forms.has(msg.id) && !msg.method) {
    const turn = forms.get(msg.id);
    forms.delete(msg.id);
    const action = msg.result?.action;
    if (turn.text === 'form-stop') {
      pending[turn.session].order.push('answer:' + action);
      return;
    }
    if (turn.text === 'form-early-finish') return;
    const decision = msg.error ? `error:${msg.error.code}` :
      action === 'accept' ? `${action}:${msg.result.content.strategy}` : action;
    chunk(turn.session, `${turn.text}:${decision}`);
    return done(turn.id);
  }
  switch (msg.method) {
    case 'initialize':
      require('node:assert/strict').deepEqual(p.clientCapabilities.elicitation, { form: {} });
      return send({ jsonrpc: '2.0', id: msg.id, result: { protocolVersion: 1, agentCapabilities: {}, authMethods: [] } });
    case 'session/new':
      return send({ jsonrpc: '2.0', id: msg.id, result: { sessionId: `s${process.pid}-${++n}` } });
    case 'session/prompt': {
      const s = p.sessionId;
      const text = p.prompt[0].text;
      if (text === 'refuse') return send({ jsonrpc: '2.0', id: msg.id, result: { stopReason: 'refusal' } });
      if (text === 'cancel-tool') {
        update(s, { sessionUpdate: 'tool_call', toolCallId: 't1', title: 'Run', status: 'in_progress' });
        pending[s] = { id: msg.id, tool: true };
        return;
      }
      if (text === 'ask-then-cancel') {
        pending[s] = { id: msg.id, order: [] };
        return send({ jsonrpc: '2.0', id: 'perm-1', method: 'session/request_permission', params: {
          sessionId: s, toolCall: { toolCallId: 't9', title: 'Write' },
          options: [{ optionId: 'ok', name: 'Allow', kind: 'allow_once' }] } });
      }
      if (text.startsWith('form-')) {
        const id = `form-${++questionId}`;
        const params = {
          mode: 'form', sessionId: s, message: `Strategy for ${text}`, requestedSchema: {
            type: 'object', required: ['strategy'], properties: {
              strategy: { type: 'string', oneOf: [{const: 'slow', title: 'Slow'}, {const: 'fast', title: 'Fast'}] }
            }
          }
        };
        if (text === 'form-malformed') params.requestedSchema.properties.strategy = {type: 'object', properties: {}};
        if (text === 'form-sensitive') params.requestedSchema.properties.strategy.title = 'Private key';
        if (text === 'form-url') Object.assign(params, {mode: 'url', url: 'https://example.test'});
        if (text === 'form-request-scope') { delete params.sessionId; params.requestId = msg.id; }
        if (text === 'form-other-session') params.sessionId = `${s}-unknown`;
        if (text === 'form-stop') pending[s] = { id: msg.id, order: [] };
        forms.set(id, { id: msg.id, session: s, text });
        send({ jsonrpc: '2.0', id, method: 'elicitation/create', params });
        return;
      }
      if (text === 'cancel-remote-form') {
        const target = [...forms].find(([, form]) => form.text === 'form-remote-cancel');
        send({ jsonrpc: '2.0', method: '$/cancel_request', params: { requestId: target[0] } });
        return done(msg.id);
      }
      if (text === 'finish-remote-form') {
        const target = [...forms.values()].find(form => form.text === 'form-early-finish');
        done(target.id);
        return done(msg.id);
      }
      if (text === 'crash') {
        process.stderr.write('fatal: token expired\n');
        process.exit(3);
      }
      if (text === 'ignore-cancel') {
        update(s, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'working' } });
        return; // never answers, even after session/cancel
      }
      update(s, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: `echo ${text}` } });
      return send({ jsonrpc: '2.0', id: msg.id, result: { stopReason: 'end_turn' } });
    }
    case 'session/cancel': {
      const turn = pending[p.sessionId];
      if (!turn) return;
      delete pending[p.sessionId];
      if (turn.order) {
        turn.order.push('cancel');
        update(p.sessionId, { sessionUpdate: 'tool_call_update', toolCallId: 't9', title: turn.order.join(','), status: 'cancelled' });
        return send({ jsonrpc: '2.0', id: turn.id, result: { stopReason: 'cancelled' } });
      }
      update(p.sessionId, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'after cancel' } });
      update(p.sessionId, { sessionUpdate: 'tool_call_update', toolCallId: 't1', status: 'cancelled' });
      return send({ jsonrpc: '2.0', id: turn.id, result: { stopReason: 'cancelled' } });
    }
  }
});
"#;

#[derive(Default)]
struct Seen {
    text: String,
    tools: Vec<(String, Option<String>)>,
}

fn listener(seen: &Arc<Mutex<Seen>>, first: Option<CancellationToken>) -> order_agent::Listener {
    let seen = seen.clone();
    Arc::new(move |event| {
        let mut s = seen.lock().unwrap();
        match event {
            Event::Text(t) => s.text.push_str(&t),
            Event::Tool(t) => s.tools.push((t.id, t.status)),
            Event::Permission { answer, .. } => {
                let _ = answer.send(None);
            }
            _ => {}
        }
        // Stop as soon as the agent has started working.
        if let Some(c) = &first {
            c.cancel();
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn turns_report_stop_reasons_and_stop_a_wedged_agent() {
    if which("node.exe").is_none() {
        eprintln!("skipped: Node.js is not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("agent.js");
    std::fs::write(&script, AGENT).unwrap();
    let adapter = fixture_adapter(script);
    let cwd = dunce::canonicalize(dir.path()).unwrap();
    let text = |t: &str| vec![Part::Text(t.into())];

    // A normal turn ends with end_turn.
    let session = adapter.open(&cwd, None, None, false).await.unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let reason = session
        .prompt(
            text("hello"),
            listener(&seen, None),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(reason, "end_turn");
    assert_eq!(seen.lock().unwrap().text, "echo hello");

    // A refusal is reported, not treated as a finished answer.
    let reason = session
        .prompt(
            text("refuse"),
            listener(&seen, None),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(reason, "refusal");

    // After Stop, text is dropped but the tool's final state still arrives.
    let seen = Arc::new(Mutex::new(Seen::default()));
    let stop = CancellationToken::new();
    let reason = session
        .prompt(
            text("cancel-tool"),
            listener(&seen, Some(stop.clone())),
            stop,
        )
        .await
        .unwrap();
    assert_eq!(reason, "cancelled");
    {
        let s = seen.lock().unwrap();
        assert!(
            !s.text.contains("after cancel"),
            "text after cancel: {}",
            s.text
        );
        assert_eq!(
            s.tools.last(),
            Some(&("t1".to_owned(), Some("cancelled".to_owned())))
        );
    }
    assert!(session.connected());

    // An agent that never answers a cancelled prompt is stopped, and the next
    // session starts on a fresh process.
    let other_session = adapter.open(&cwd, None, None, false).await.unwrap();
    let mut other = FormTurn::start(other_session.clone(), "form-beta", CancellationToken::new());
    let (_, other_answer, other_closed) = other.question().await;
    let seen = Arc::new(Mutex::new(Seen::default()));
    let stop = CancellationToken::new();
    let started = std::time::Instant::now();
    let reason = tokio::time::timeout(
        Duration::from_secs(30),
        session.prompt(
            text("ignore-cancel"),
            listener(&seen, Some(stop.clone())),
            stop,
        ),
    )
    .await
    .expect("Stop must not hang")
    .unwrap();
    assert_eq!(reason, "cancelled");
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(!session.connected());
    assert!(other.result().await.is_err());
    assert!(other_closed.is_cancelled());
    assert_closed(other_answer).await;
    assert!(!other_session.connected());
    let fresh = adapter.open(&cwd, None, None, false).await.unwrap();
    let old_pid = session.id().split('-').next().unwrap();
    assert_ne!(fresh.id().split('-').next().unwrap(), old_pid);
    let reason = fresh
        .prompt(
            text("again"),
            listener(&seen, None),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(reason, "end_turn");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_answers_pending_permission_first_and_crashes_show_stderr() {
    if which("node.exe").is_none() {
        eprintln!("skipped: Node.js is not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("agent.js");
    std::fs::write(&script, AGENT).unwrap();
    let adapter = fixture_adapter(script);
    let cwd = dunce::canonicalize(dir.path()).unwrap();
    let session = adapter.open(&cwd, None, None, false).await.unwrap();
    let stop = CancellationToken::new();
    let titles = Arc::new(Mutex::new(Vec::new()));
    let held = Arc::new(Mutex::new(Vec::new()));
    let (sink, cancel, keep) = (titles.clone(), stop.clone(), held.clone());
    let reason = session
        .prompt(
            vec![Part::Text("ask-then-cancel".into())],
            Arc::new(move |event| match event {
                // The user has not answered yet when Stop is pressed.
                Event::Permission { answer, .. } => {
                    keep.lock().unwrap().push(answer);
                    cancel.cancel();
                }
                Event::Tool(t) => sink.lock().unwrap().extend(t.title),
                _ => {}
            }),
            stop,
        )
        .await
        .unwrap();
    assert_eq!(reason, "cancelled");
    assert_eq!(
        titles.lock().unwrap().last().map(String::as_str),
        Some("answer:cancelled,cancel")
    );
    let error = session
        .prompt(
            vec![Part::Text("crash".into())],
            Arc::new(|_| {}),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(format!("{error:#}").contains("token expired"), "{error:#}");
}

/// Advertises `session/load`: "gone" is refused, "crash" kills the agent.
const LOADING_AGENT: &str = r#"
const rl = require('readline').createInterface({ input: process.stdin });
const send = (v) => process.stdout.write(JSON.stringify(v) + '\n');
rl.on('line', (line) => {
  const msg = JSON.parse(line);
  const p = msg.params || {};
  switch (msg.method) {
    case 'initialize':
      return send({ jsonrpc: '2.0', id: msg.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true }, authMethods: [] } });
    case 'session/new':
      return send({ jsonrpc: '2.0', id: msg.id, result: { sessionId: 'fresh' } });
    case 'session/load':
      if (p.sessionId === 'crash') process.exit(4);
      if (p.sessionId === 'gone')
        return send({ jsonrpc: '2.0', id: msg.id, error: { code: -32002, message: 'Session not found' } });
      return send({ jsonrpc: '2.0', id: msg.id, result: {} });
  }
});
"#;

#[tokio::test(flavor = "multi_thread")]
async fn only_a_running_agent_that_cannot_reopen_a_session_reports_resume_unavailable() {
    if which("node.exe").is_none() {
        eprintln!("skipped: Node.js is not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cwd = dunce::canonicalize(dir.path()).unwrap();
    let unavailable = |e: &anyhow::Error| e.is::<ResumeUnavailable>();

    // No load or resume capability.
    let plain = dir.path().join("plain.js");
    std::fs::write(&plain, AGENT).unwrap();
    let adapter = fixture_adapter(plain);
    let Err(error) = adapter.open(&cwd, Some("old"), None, false).await else {
        panic!("old opened");
    };
    assert!(unavailable(&error), "{error:#}");
    assert!(format!("{error:#}").contains("session/load"), "{error:#}");

    let loading = dir.path().join("loading.js");
    std::fs::write(&loading, LOADING_AGENT).unwrap();
    let adapter = fixture_adapter(loading);
    // A session the agent knows still reopens.
    let session = adapter.open(&cwd, Some("kept"), None, false).await.unwrap();
    assert_eq!(session.id(), "kept");
    // A refusal from the running agent.
    let Err(error) = adapter.open(&cwd, Some("gone"), None, false).await else {
        panic!("gone opened");
    };
    assert!(unavailable(&error), "{error:#}");
    assert!(
        format!("{error:#}").contains("Session not found"),
        "{error:#}"
    );
    // An agent that dies while loading may reopen the session after a restart.
    let Err(error) = adapter.open(&cwd, Some("crash"), None, false).await else {
        panic!("crash opened");
    };
    assert!(!unavailable(&error), "{error:#}");
}

fn fixture_adapter(command: PathBuf) -> AcpAdapter {
    let mut profile = order_core::settings::Settings::default()
        .provider("gemini")
        .unwrap();
    profile.command = command;
    AcpAdapter::new(profile)
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

type FormRequest = (
    ElicitationForm,
    oneshot::Sender<ElicitationAnswer>,
    CancellationToken,
);

struct FormTurn {
    run: JoinHandle<anyhow::Result<(String, String)>>,
    requests: mpsc::UnboundedReceiver<FormRequest>,
}

impl FormTurn {
    fn start(session: Arc<dyn AgentSession>, prompt: &str, stop: CancellationToken) -> Self {
        let (tx, requests) = mpsc::unbounded_channel();
        let shown = Arc::new(Mutex::new(String::new()));
        let sink = shown.clone();
        let listen = Arc::new(move |event| match event {
            Event::Elicitation {
                form,
                answer,
                closed,
            } => assert!(tx.send((form, answer, closed)).is_ok()),
            Event::Text(text) => sink.lock().unwrap().push_str(&text),
            Event::Tool(tool) => sink.lock().unwrap().extend(tool.title),
            _ => {}
        });
        let parts = vec![Part::Text(prompt.to_owned())];
        let run = tokio::spawn(async move {
            let reason = session.prompt(parts, listen, stop).await?;
            let shown = shown.lock().unwrap().clone();
            Ok((reason, shown))
        });
        Self { run, requests }
    }

    async fn question(&mut self) -> FormRequest {
        tokio::time::timeout(Duration::from_secs(5), self.requests.recv())
            .await
            .expect("Timed out waiting for the form")
            .expect("No form reached the turn")
    }

    async fn result(&mut self) -> anyhow::Result<(String, String)> {
        tokio::time::timeout(Duration::from_secs(5), &mut self.run)
            .await
            .expect("Timed out waiting for the prompt")
            .unwrap()
    }
}

fn scripted_adapter() -> Option<(tempfile::TempDir, PathBuf, AcpAdapter)> {
    if which("node.exe").is_none() {
        eprintln!("skipped: Node.js is not on PATH");
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("agent.js");
    std::fs::write(&script, AGENT).unwrap();
    let cwd = dunce::canonicalize(dir.path()).unwrap();
    Some((dir, cwd, fixture_adapter(script)))
}

fn choice(strategy: &str) -> ElicitationAnswer {
    ElicitationAnswer::Accept {
        content: json!({"strategy":strategy}).as_object().unwrap().clone(),
    }
}

async fn assert_closed(mut answer: oneshot::Sender<ElicitationAnswer>) {
    tokio::time::timeout(Duration::from_secs(5), answer.closed())
        .await
        .expect("The responder did not close");
    assert!(answer.send(choice("slow")).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_forms_stay_with_their_turn_and_stop_invalidates_only_its_request() {
    let Some((_dir, cwd, adapter)) = scripted_adapter() else {
        return;
    };
    let left = adapter.open(&cwd, None, None, false).await.unwrap();
    let right = adapter.open(&cwd, None, None, false).await.unwrap();
    assert_ne!(left.id(), right.id());
    assert_eq!(left.id().split('-').next(), right.id().split('-').next());

    let mut alpha = FormTurn::start(left.clone(), "form-alpha", CancellationToken::new());
    let mut beta = FormTurn::start(right.clone(), "form-beta", CancellationToken::new());
    let (alpha_form, alpha_answer, alpha_closed) = alpha.question().await;
    let (beta_form, beta_answer, beta_closed) = beta.question().await;
    assert_eq!(alpha_form.message, "Strategy for form-alpha");
    assert_eq!(beta_form.message, "Strategy for form-beta");
    assert_eq!(alpha_form.fields[0].name, beta_form.fields[0].name);
    beta_answer.send(choice("fast")).unwrap();
    assert_eq!(
        beta.result().await.unwrap(),
        ("end_turn".into(), "form-beta:accept:fast".into())
    );
    assert!(beta_closed.is_cancelled());
    assert!(!alpha_closed.is_cancelled());
    let conflict = left
        .prompt(
            vec![Part::Text("other".into())],
            Arc::new(|_| {}),
            CancellationToken::new(),
        )
        .await;
    assert!(
        conflict.is_err(),
        "A second prompt replaced the pending session route"
    );
    alpha_answer.send(choice("slow")).unwrap();
    assert_eq!(alpha.result().await.unwrap().1, "form-alpha:accept:slow");
    assert!(alpha_closed.is_cancelled());

    let stop = CancellationToken::new();
    let mut stopped = FormTurn::start(left.clone(), "form-stop", stop.clone());
    let mut other = FormTurn::start(right.clone(), "form-beta", CancellationToken::new());
    let (_, answer, closed) = stopped.question().await;
    let (_, other_answer, other_closed) = other.question().await;
    stop.cancel();
    assert_eq!(
        stopped.result().await.unwrap(),
        ("cancelled".into(), "answer:cancel,cancel".into())
    );
    assert!(closed.is_cancelled());
    assert!(answer.send(choice("slow")).is_err());
    assert!(!other_closed.is_cancelled());
    other_answer.send(ElicitationAnswer::Decline).unwrap();
    assert_eq!(other.result().await.unwrap().1, "form-beta:decline");

    let mut dismissed = FormTurn::start(left, "form-alpha", CancellationToken::new());
    let (_, answer, _) = dismissed.question().await;
    answer.send(ElicitationAnswer::Cancel).unwrap();
    assert_eq!(dismissed.result().await.unwrap().1, "form-alpha:cancel");
    assert!(right.connected());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_forms_and_answers_return_errors_and_cancelled_requests_close() {
    let Some((_dir, cwd, adapter)) = scripted_adapter() else {
        return;
    };
    let session = adapter.open(&cwd, None, None, false).await.unwrap();
    for (prompt, expected) in [
        ("form-malformed", "error:-32602"),
        ("form-sensitive", "error:-32602"),
        ("form-url", "error:-32602"),
        ("form-request-scope", "error:-32602"),
        ("form-other-session", "cancel"),
    ] {
        let mut turn = FormTurn::start(session.clone(), prompt, CancellationToken::new());
        assert_eq!(
            turn.result().await.unwrap().1,
            format!("{prompt}:{expected}")
        );
        assert!(
            turn.requests.try_recv().is_err(),
            "An unsupported form became visible"
        );
    }
    let mut bad_answer = FormTurn::start(session.clone(), "form-alpha", CancellationToken::new());
    let (_, answer, closed) = bad_answer.question().await;
    answer.send(choice("Fast")).unwrap();
    assert_eq!(
        bad_answer.result().await.unwrap().1,
        "form-alpha:error:-32602"
    );
    assert!(closed.is_cancelled());

    let trigger = adapter.open(&cwd, None, None, false).await.unwrap();
    for (prompt, command, final_text) in [
        (
            "form-remote-cancel",
            "cancel-remote-form",
            "form-remote-cancel:cancel",
        ),
        ("form-early-finish", "finish-remote-form", ""),
    ] {
        let mut cancelled = FormTurn::start(session.clone(), prompt, CancellationToken::new());
        let (_, answer, closed) = cancelled.question().await;
        let mut send = FormTurn::start(trigger.clone(), command, CancellationToken::new());
        send.result().await.unwrap();
        assert_eq!(cancelled.result().await.unwrap().1, final_text);
        tokio::time::timeout(Duration::from_secs(5), closed.cancelled())
            .await
            .unwrap();
        assert_closed(answer).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnect_interrupts_all_turns_on_the_shared_process_and_expires_their_forms() {
    let Some((_dir, cwd, adapter)) = scripted_adapter() else {
        return;
    };
    let alpha = adapter.open(&cwd, None, None, false).await.unwrap();
    let beta = adapter.open(&cwd, None, None, false).await.unwrap();
    let trigger = adapter.open(&cwd, None, None, false).await.unwrap();
    let mut a = FormTurn::start(alpha.clone(), "form-alpha", CancellationToken::new());
    let mut b = FormTurn::start(beta.clone(), "form-beta", CancellationToken::new());
    let (_, answer_a, closed_a) = a.question().await;
    let (_, answer_b, closed_b) = b.question().await;
    let mut crash = FormTurn::start(trigger, "crash", CancellationToken::new());
    for turn in [&mut crash, &mut a, &mut b] {
        let error = turn.result().await.unwrap_err();
        assert!(format!("{error:#}").contains("token expired"), "{error:#}");
    }
    assert!(closed_a.is_cancelled() && closed_b.is_cancelled());
    assert_closed(answer_a).await;
    assert_closed(answer_b).await;
    assert!(!alpha.connected() && !beta.connected());
    let fresh = adapter.open(&cwd, None, None, false).await.unwrap();
    assert_ne!(fresh.id().split('-').next(), alpha.id().split('-').next());
}
