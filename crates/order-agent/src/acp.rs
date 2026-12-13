use crate::{
    process, AgentAdapter, AgentSession, CancellationToken, ElicitationAnswer, ElicitationForm,
    Event, Listener, OptionChoice, Part, ProviderProfile, ResumeUnavailable, Tool,
};
use agent_client_protocol::{
    v1::ConnectionTo, Agent, ByteStreams, Client, Error as RpcError, UntypedMessage,
};
use anyhow::{anyhow, ensure, Context, Result};
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    sync::oneshot,
    time::{sleep_until, timeout, Instant},
};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use tokio_util::task::AbortOnDropHandle;

type Connection = ConnectionTo<Agent>;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Requests admitted for this turn whose response has not been queued yet.
#[derive(Default)]
struct Pending {
    count: AtomicUsize,
    idle: tokio::sync::Notify,
}
struct PendingGuard(Arc<Pending>);
impl Pending {
    fn enter(self: &Arc<Self>) -> PendingGuard {
        self.count.fetch_add(1, Ordering::SeqCst);
        PendingGuard(self.clone())
    }
    async fn settled(&self) {
        loop {
            let idle = self.idle.notified();
            if self.count.load(Ordering::SeqCst) == 0 {
                return;
            }
            idle.await;
        }
    }
}
impl Drop for PendingGuard {
    fn drop(&mut self) {
        if self.0.count.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.idle.notify_waiters();
        }
    }
}
#[derive(Clone)]
struct Route {
    listener: Listener,
    cancel: CancellationToken,
    lifetime: CancellationToken,
    pending: Arc<Pending>,
}
type Routes = Arc<Mutex<HashMap<String, Route>>>;
/// Removes a turn's route however its prompt ends, including when the caller
/// drops the prompt future.
struct RouteGuard<'a> {
    routes: &'a Routes,
    session: &'a str,
}
impl Drop for RouteGuard<'_> {
    fn drop(&mut self) {
        let route = self.routes.lock().unwrap().remove(self.session);
        if let Some(route) = route {
            route.lifetime.cancel();
        }
    }
}
/// How the provider exposes its permission mode, learned from any session
/// response, so a resumed session that omits it can still be set explicitly.
#[derive(Clone)]
enum ModeControl {
    Config { id: Value, options: Value },
    Modes(Value),
}
struct Server {
    cx: Connection,
    caps: Value,
    provider: Arc<ProviderProfile>,
    routes: Routes,
    driver: AbortOnDropHandle<()>,
    /// Set once Order gives up on this process. Aborting the driver closes the
    /// job, which terminates the provider and its descendants.
    dead: Arc<AtomicBool>,
    closed: CancellationToken,
    model_lists: Mutex<HashMap<PathBuf, Vec<crate::ModelChoice>>>,
    prepared: Mutex<HashMap<PathBuf, Value>>,
    modes: Mutex<Option<ModeControl>>,
    stderr: crate::process::Tail,
}
impl Server {
    fn alive(&self) -> bool {
        !self.dead.load(Ordering::SeqCst)
            && self.cx.termination().is_none()
            && !self.driver.is_finished()
    }
    fn kill(&self) {
        self.dead.store(true, Ordering::SeqCst);
        self.closed.cancel();
        self.driver.abort();
    }
    /// The agent's last stderr lines, for errors after it stopped.
    fn diagnostics(&self) -> String {
        let tail = self.stderr.text();
        if tail.is_empty() {
            String::new()
        } else {
            format!("\n{} reported:\n{tail}", self.provider.title)
        }
    }
    /// Release a session Order will not use. Agents without `session/close`
    /// keep it until their process exits.
    fn close_session(self: &Arc<Self>, info: &Value) {
        let Some(id) = info["sessionId"].as_str().map(str::to_owned) else {
            return;
        };
        if !self.caps["sessionCapabilities"]["close"].is_object() || !self.alive() {
            return;
        }
        let server = self.clone();
        tokio::spawn(async move {
            let _ = timeout(
                Duration::from_secs(10),
                rpc(
                    &server.provider,
                    &server.cx,
                    "session/close",
                    json!({"sessionId": id}),
                ),
            )
            .await;
        });
    }
    /// A bounded request. An agent that does not answer in time is wedged:
    /// stop it so the next request starts a fresh process.
    async fn call(&self, method: &str, params: Value, secs: u64) -> Result<Value> {
        match timeout(
            Duration::from_secs(secs),
            rpc(&self.provider, &self.cx, method, params),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => {
                self.kill();
                Err(anyhow!(
                    "{} did not answer {method} within {secs} s and was restarted. Retry.",
                    self.provider.title
                ))
            }
        }
    }
}
pub struct AcpAdapter {
    provider: Arc<ProviderProfile>,
    server: tokio::sync::Mutex<Option<Arc<Server>>>,
}
impl AcpAdapter {
    pub fn new(provider: ProviderProfile) -> Self {
        Self {
            provider: Arc::new(provider),
            server: Default::default(),
        }
    }
    async fn server(&self) -> Result<Arc<Server>> {
        let mut slot = self.server.lock().await;
        if let Some(s) = slot.as_ref().filter(|s| s.alive()) {
            return Ok(s.clone());
        }
        let server = connect(self.provider.clone()).await?;
        *slot = Some(server.clone());
        Ok(server)
    }
}
#[derive(Debug)]
struct LoginRequired {
    title: String,
    hint: Option<String>,
}
impl std::fmt::Display for LoginRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(login) = &self.hint {
            write!(f, "Sign in with `{login}` in a terminal, then retry.")
        } else {
            write!(f, "Sign in to {}, then retry.", self.title)
        }
    }
}
impl std::error::Error for LoginRequired {}
/// The connection ended before the agent answered: not a reply from the agent.
#[derive(Debug)]
struct ConnectionLost(String);
impl std::fmt::Display for ConnectionLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ConnectionLost {}
async fn rpc(
    provider: &ProviderProfile,
    cx: &Connection,
    method: &str,
    params: Value,
) -> Result<Value> {
    let reply = cx
        .send_request(UntypedMessage::new(method, params)?)
        .block_task()
        .await;
    reply.map_err(|e| {
        let msg = e.to_string();
        let setup = matches!(
            method,
            "initialize" | "session/new" | "session/load" | "session/resume"
        );
        let lower = msg.to_lowercase();
        if e.code == agent_client_protocol::ErrorCode::AUTH_REQUIRED
            || (setup && (lower.contains("authentication") || lower.contains("not logged in")))
        {
            LoginRequired {
                title: provider.title.clone(),
                hint: provider.login_hint.clone(),
            }
            .into()
        } else if agent_client_protocol::is_incoming_transport_closed(&e)
            || agent_client_protocol::is_connection_terminated(&e)
        {
            ConnectionLost(format!("{} {method}: {msg}", provider.title)).into()
        } else {
            anyhow!("{} {method}: {msg}", provider.title)
        }
    })
}
fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_owned)
}
fn tool(v: &Value) -> Tool {
    let mut details = vec![];
    for item in v["content"].as_array().into_iter().flatten() {
        if item["type"] == "diff" {
            let removed = item["oldText"]
                .as_str()
                .unwrap_or("")
                .lines()
                .map(|s| format!("- {s}"));
            let added = item["newText"]
                .as_str()
                .unwrap_or("")
                .lines()
                .map(|s| format!("+ {s}"));
            details.push(format!(
                "{}\n{}",
                item["path"].as_str().unwrap_or(""),
                removed.chain(added).collect::<Vec<_>>().join("\n")
            ));
        } else if let Some(t) = item["content"]["text"].as_str() {
            details.push(t.into())
        }
    }
    if details.is_empty() {
        for key in ["rawOutput", "rawInput"] {
            if let Some(val) = v.get(key).filter(|v| !v.is_null()) {
                let body = val
                    .get("diff")
                    .or_else(|| val.get("command"))
                    .or_else(|| val.get("detailedContent"))
                    .and_then(Value::as_str);
                details.push(
                    body.map(str::to_owned)
                        .unwrap_or_else(|| serde_json::to_string_pretty(val).unwrap_or_default()),
                );
                break;
            }
        }
    }
    Tool {
        kind: string(v, "kind"),
        paths: v["locations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| string(l, "path"))
            .collect(),
        id: string(v, "toolCallId").unwrap_or_default(),
        title: string(v, "title"),
        status: string(v, "status"),
        detail: (!details.is_empty()).then(|| details.join("\n")),
    }
}
fn request_route(routes: &Routes, params: &Value) -> Option<(Route, PendingGuard)> {
    let routes = routes.lock().unwrap();
    let route = routes.get(params["sessionId"].as_str()?)?;
    if route.cancel.is_cancelled() || route.lifetime.is_cancelled() {
        return None;
    }
    Some((route.clone(), route.pending.enter()))
}
/// After `session/cancel` the agent may still report its tools' final state.
/// Text and new permission requests stop at the cancel.
fn late_route(routes: &Routes, params: &Value) -> Option<Route> {
    routes
        .lock()
        .unwrap()
        .get(params["sessionId"].as_str()?)
        .filter(|r| !r.lifetime.is_cancelled())
        .cloned()
}
fn notification(copilot_session_events: bool, msg: &UntypedMessage) -> Option<Event> {
    if copilot_session_events && msg.method == "github.com/copilot/sessionEvent" {
        return (msg.params["type"] == "assistant.idle" && msg.params["agentId"].is_null())
            .then_some(Event::Idle);
    }
    if msg.method != "session/update" {
        return None;
    }
    let update = &msg.params["update"];
    match update["sessionUpdate"].as_str()? {
        "agent_message_chunk" => string(&update["content"], "text").map(Event::Text),
        "agent_thought_chunk" => string(&update["content"], "text").map(Event::Thought),
        "tool_call" | "tool_call_update" => Some(Event::Tool(tool(update))),
        _ => None,
    }
}
fn pending_request(route: &Route, expires: Instant) -> bool {
    !route.cancel.is_cancelled() && !route.lifetime.is_cancelled() && Instant::now() < expires
}

async fn await_answer<T>(
    route: &Route,
    peer_cancelled: impl Future<Output = ()>,
    expires: Instant,
    answer: oneshot::Receiver<T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = route.cancel.cancelled() => None,
        _ = route.lifetime.cancelled() => None,
        _ = peer_cancelled => None,
        _ = sleep_until(expires) => None,
        answer = answer => answer.ok(),
    }
}

async fn permission(
    route: Option<Route>,
    params: Value,
    peer_cancelled: impl Future<Output = ()>,
    expires: Instant,
) -> Value {
    if let (Some(route), Some(options)) = (
        route.filter(|r| pending_request(r, expires)),
        permission_options(&params["options"]),
    ) {
        let ids: HashSet<_> = options.iter().map(|o| o.id.clone()).collect();
        let (answer, rx) = oneshot::channel();
        let closed = route.lifetime.child_token();
        let _close = closed.clone().drop_guard();
        (route.listener)(Event::Permission {
            tool: tool(&params["toolCall"]),
            options,
            answer,
            closed,
        });
        let selected = await_answer(&route, peer_cancelled, expires, rx)
            .await
            .flatten();
        if let Some(id) = selected.filter(|id| ids.contains(id)) {
            return json!({"outcome":"selected","optionId":id});
        }
    }
    json!({"outcome":"cancelled"})
}

fn permission_options(value: &Value) -> Option<Vec<OptionChoice>> {
    let offered = value.as_array().filter(|items| !items.is_empty())?;
    let mut seen = HashSet::new();
    offered
        .iter()
        .map(|option| {
            let id = option["optionId"]
                .as_str()
                .filter(|id| !id.trim().is_empty())?;
            let kind = string(option, "kind").filter(|kind| !kind.trim().is_empty())?;
            let name = string(option, "name").filter(|name| !name.trim().is_empty())?;
            seen.insert(id).then(|| OptionChoice {
                id: id.to_owned(),
                kind,
                name,
            })
        })
        .collect()
}

fn elicitation_form(params: &Value) -> Result<ElicitationForm> {
    ensure!(params["mode"] == "form", "Unsupported elicitation mode");
    ensure!(
        params["sessionId"].as_str().is_some_and(|s| !s.is_empty())
            && params.get("requestId").is_none()
            && (params["toolCallId"].is_null()
                || params["toolCallId"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty())),
        "Elicitation requires a session scope"
    );
    let message = params["message"].as_str().context("Missing message")?;
    ElicitationForm::from_schema(message, &params["requestedSchema"])
}

async fn elicitation(
    route: Option<Route>,
    form: ElicitationForm,
    peer_cancelled: impl Future<Output = ()>,
    expires: Instant,
) -> Result<Value, RpcError> {
    let response = if let Some(route) = route.filter(|r| pending_request(r, expires)) {
        let (answer, rx) = oneshot::channel();
        let closed = route.lifetime.child_token();
        let _close = closed.clone().drop_guard();
        (route.listener)(Event::Elicitation {
            form: form.clone(),
            answer,
            closed,
        });
        let response = await_answer(&route, peer_cancelled, expires, rx)
            .await
            .unwrap_or(ElicitationAnswer::Cancel);
        if let ElicitationAnswer::Accept { content } = &response {
            form.validate(content).map_err(|_| {
                RpcError::invalid_params().data("The answer does not match the form")
            })?;
        }
        response
    } else {
        ElicitationAnswer::Cancel
    };
    Ok(json!(response))
}

async fn initialize(provider: &ProviderProfile, cx: &Connection) -> Result<Value> {
    let mut caps = json!({
        "fs": {"readTextFile": false, "writeTextFile": false},
        "terminal": false,
        "elicitation": {"form": {}}
    });
    if provider.copilot_session_events {
        caps["_meta"] = json!({"github.com/copilot":{"events":["assistant.turn_start","assistant.idle","session.idle"]}});
    }
    let init=rpc(provider,cx,"initialize",json!({"protocolVersion":1,"clientCapabilities":caps,"clientInfo":{"name":"order","version":env!("CARGO_PKG_VERSION")}})).await?;
    ensure!(
        init["protocolVersion"] == 1,
        "Unsupported {} ACP version",
        provider.title
    );
    Ok(init["agentCapabilities"].clone())
}
async fn connect(provider: Arc<ProviderProfile>) -> Result<Arc<Server>> {
    let (mut child, job, stderr) = process::launch(&provider)?;
    let io = ByteStreams::new(
        child
            .stdin
            .take()
            .context("Missing agent stdin")?
            .compat_write(),
        child
            .stdout
            .take()
            .context("Missing agent stdout")?
            .compat(),
    );
    let routes = Routes::default();
    let updates = routes.clone();
    let requests = routes.clone();
    let (ready, rx) = oneshot::channel();
    let dead = Arc::new(AtomicBool::new(false));
    let exited = dead.clone();
    let closed = CancellationToken::new();
    let close = closed.clone().drop_guard();
    let init_profile = provider.clone();
    let copilot_session_events = provider.copilot_session_events;
    let driver = tokio::spawn(async move {
        let _close = close;
        let client = Client
            .v1()
            .on_receive_notification(
                async move |msg: UntypedMessage, _| {
                    if let Some(route) = late_route(&updates, &msg.params) {
                        match notification(copilot_session_events, &msg) {
                            Some(event @ Event::Tool(_)) => (route.listener)(event),
                            Some(event) if !route.cancel.is_cancelled() => (route.listener)(event),
                            _ => {}
                        }
                    }
                    Ok(())
                },
                agent_client_protocol::on_receive_notification!(),
            )
            .on_receive_request(
                async move |msg: UntypedMessage, responder, cx| {
                    let expires = Instant::now() + REQUEST_TIMEOUT;
                    let form = match msg.method.as_str() {
                        "session/request_permission" => None,
                        "elicitation/create" => match elicitation_form(&msg.params) {
                            Ok(form) => Some(form),
                            Err(error) => return responder.respond_with_error(
                                RpcError::invalid_params().data(error.to_string()),
                            ),
                        },
                        _ => return responder.respond_with_error(RpcError::method_not_found()),
                    };
                    let (route, answering) = request_route(&requests, &msg.params).unzip();
                    let peer = responder.cancellation();
                    cx.spawn(async move {
                        let route = route.filter(|_| !peer.is_cancelled());
                        let response = match form {
                            Some(form) => elicitation(route, form, peer.cancelled(), expires).await,
                            None => Ok(json!({"outcome": permission(route, msg.params, peer.cancelled(), expires).await})),
                        };
                        let sent = responder.respond_with_result(response);
                        drop(answering);
                        sent
                    })
                },
                agent_client_protocol::on_receive_request!(),
            );
        let protocol = client.connect_with(io, async move |cx| {
            let init = initialize(&init_profile, &cx)
                .await
                .map(|caps| (cx.clone(), caps));
            if ready.send(init).is_ok() {
                cx.terminated().await;
            }
            Ok(())
        });
        tokio::pin!(protocol);
        tokio::select! {
            _ = &mut protocol => {},
            _ = child.wait() => {
                // No new request may start on this connection.
                exited.store(true, Ordering::SeqCst);
                // Read what the agent wrote before it exited, such as a final error reply.
                let _ = timeout(Duration::from_secs(1), &mut protocol).await;
            }
        }
        drop(job);
    });
    let driver = AbortOnDropHandle::new(driver);
    match timeout(Duration::from_secs(30), rx).await {
        Ok(Ok(Ok((cx, caps)))) => Ok(Arc::new(Server {
            provider,
            caps,
            cx,
            routes,
            driver,
            dead,
            closed,
            model_lists: Default::default(),
            prepared: Default::default(),
            modes: Default::default(),
            stderr,
        })),
        other => {
            driver.abort();
            // Let the reader collect what the process printed before it exited.
            tokio::time::sleep(Duration::from_millis(50)).await;
            let tail = stderr.text();
            let detail = if tail.is_empty() {
                String::new()
            } else {
                format!("\n{} reported:\n{tail}", provider.title)
            };
            Err(match other {
                Ok(Ok(Err(e))) => e.context(detail.trim().to_owned()),
                Err(_) => anyhow!("{} initialization timed out{detail}", provider.title),
                _ => anyhow!(
                    "{} exited before initialization. Check agents.{}.command and retry.{detail}",
                    provider.title,
                    provider.id
                ),
            })
        }
    }
}
#[async_trait]
impl AgentAdapter for AcpAdapter {
    fn name(&self) -> &str {
        &self.provider.title
    }
    async fn warm_up(&self) -> Result<()> {
        self.server().await.map(drop)
    }
    async fn models(&self, cwd: &Path) -> Result<Vec<crate::ModelChoice>> {
        let server = self.server().await?;
        if let Some(list) = server.model_lists.lock().unwrap().get(cwd) {
            return Ok(list.clone());
        }
        // No lock is held across the request: an ASK in any workspace must not
        // wait for a model picker. Concurrent pickers may each prepare a session;
        // only the last is kept and the others are closed.
        let preview = server.caps["sessionCapabilities"]["options"].is_object();
        let info = if preview {
            server
                .call(
                    "session/options",
                    json!({"cwd":dunce::simplified(cwd),"additionalDirectories":[]}),
                    60,
                )
                .await?
        } else {
            self.session_info(&server, cwd, None).await?
        };
        let list = model_choices(&info);
        learn_modes(&server, &info);
        if !preview {
            let replaced = server.prepared.lock().unwrap().insert(cwd.into(), info);
            if let Some(old) = replaced {
                server.close_session(&old);
            }
        }
        if !list.is_empty() {
            server
                .model_lists
                .lock()
                .unwrap()
                .insert(cwd.into(), list.clone());
        }
        Ok(list)
    }
    async fn open(
        &self,
        cwd: &Path,
        resume: Option<&str>,
        model: Option<&str>,
        allow_all: bool,
    ) -> Result<Arc<dyn AgentSession>> {
        let server = self.server().await?;
        let prepared = if resume.is_none() {
            server.prepared.lock().unwrap().remove(cwd)
        } else {
            None
        };
        let info = match prepared {
            Some(info) => info,
            None => self.session_info(&server, cwd, resume).await?,
        };
        let id = resume
            .or_else(|| info["sessionId"].as_str())
            .context("Agent returned no session ID")?
            .to_owned();
        let reported = model_choices(&info);
        // `session/load` may omit models: keep the list learned earlier.
        let choices = if reported.is_empty() {
            server
                .model_lists
                .lock()
                .unwrap()
                .get(cwd)
                .cloned()
                .unwrap_or_default()
        } else {
            server
                .model_lists
                .lock()
                .unwrap()
                .insert(cwd.into(), reported.clone());
            reported
        };
        let options = info["configOptions"].as_array().into_iter().flatten();
        learn_modes(&server, &info);
        configure_permissions(&server, &info, &id, allow_all).await?;
        let silent =
            resume.is_some() && info["configOptions"].is_null() && info["models"].is_null();
        let option = options
            .clone()
            .find(|o| o["category"] == "model" || o["id"] == "model");
        let mut current = option
            .and_then(|o| o["currentValue"].as_str())
            .or_else(|| info["models"]["currentModelId"].as_str())
            .unwrap_or("")
            .to_owned();
        // A resumed session that reports no model keeps the one it had.
        if let Some(wanted) = model.filter(|m| !m.is_empty() && *m != current && !silent) {
            ensure!(
                choices.iter().any(|c| c.id == wanted),
                "{} does not currently offer model {wanted}",
                self.name()
            );
            if let Some(opt) = option {
                let result = server
                    .call(
                        "session/set_config_option",
                        json!({"sessionId":id,"configId":opt["id"],"value":wanted}),
                        30,
                    )
                    .await?;
                ensure!(
                    result["configOptions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|o| o["id"] == opt["id"] && o["currentValue"] == wanted),
                    "{} did not confirm model {wanted}",
                    self.name()
                );
            } else {
                server
                    .call(
                        "session/set_model",
                        json!({"sessionId":id,"modelId":wanted}),
                        30,
                    )
                    .await?;
            }
            current = wanted.to_owned();
        }
        Ok(Arc::new(Session {
            server,
            id,
            model: current,
        }))
    }
}
/// Use only an advertised native policy. The client never turns a request into
/// an approval to emulate a provider mode.
async fn configure_permissions(
    server: &Server,
    info: &Value,
    session: &str,
    allow_all: bool,
) -> Result<()> {
    let provider = &server.provider;
    let wanted = if allow_all {
        &provider.allow_all_modes
    } else {
        &provider.ask_modes
    };
    ensure!(
        !wanted.is_empty(),
        "{} does not have a configured {} mode",
        provider.title,
        if allow_all { "allow-all" } else { "ask" }
    );
    let key = &provider.permission_mode_key;
    // Manual policies also accept a planning mode, which edits nothing.
    let satisfied =
        |current: &Value| wanted.iter().any(|w| current == w) || (!allow_all && current == "plan");
    let cached = server.modes.lock().unwrap().clone();
    let options = info["configOptions"].as_array().into_iter().flatten();
    let opt = options
        .clone()
        .find(|o| o["id"] == key.as_str())
        .or_else(|| {
            options
                .clone()
                .find(|o| key == "mode" && o["category"] == "mode")
        });
    if let Some(opt) = opt {
        if satisfied(&opt["currentValue"]) {
            return Ok(());
        }
        let desired = pick(wanted, |w| offers(&opt["options"], w));
        set_option(server, session, &opt["id"], &opt["options"], desired).await?;
    } else if key == "mode" && info["modes"]["availableModes"].is_array() {
        if satisfied(&info["modes"]["currentModeId"]) {
            return Ok(());
        }
        let available = &info["modes"]["availableModes"];
        let desired = pick(wanted, |w| mode_offered(available, w));
        set_mode(server, session, available, desired).await?;
    } else if let Some(control) = cached {
        // The response did not say which mode this (resumed) session is in. It may
        // still be in a mode chosen earlier, so set the wanted one explicitly.
        match control {
            ModeControl::Config { id, options } => {
                let desired = pick(wanted, |w| offers(&options, w));
                set_option(server, session, &id, &options, desired).await?
            }
            ModeControl::Modes(available) => {
                let desired = pick(wanted, |w| mode_offered(&available, w));
                set_mode(server, session, &available, desired).await?
            }
        }
    } else {
        ensure!(
            !allow_all,
            "{} does not advertise a native allow-all mode. Choose ask or deny-requests.",
            provider.title
        );
    }
    Ok(())
}
/// The permission mode control a provider advertises, if any.
fn mode_control(provider: &ProviderProfile, info: &Value) -> Option<ModeControl> {
    let key = &provider.permission_mode_key;
    let options = info["configOptions"].as_array().into_iter().flatten();
    if let Some(opt) = options
        .clone()
        .find(|o| o["id"] == key.as_str())
        .or_else(|| {
            options
                .clone()
                .find(|o| key == "mode" && o["category"] == "mode")
        })
    {
        return Some(ModeControl::Config {
            id: opt["id"].clone(),
            options: opt["options"].clone(),
        });
    }
    (key == "mode" && info["modes"]["availableModes"].is_array())
        .then(|| ModeControl::Modes(info["modes"]["availableModes"].clone()))
}
fn learn_modes(server: &Server, info: &Value) {
    if let Some(control) = mode_control(&server.provider, info) {
        *server.modes.lock().unwrap() = Some(control);
    }
}
/// The first wanted value the provider offers; otherwise the preferred one,
/// which the setter then reports as unavailable (failing closed).
fn pick(wanted: &[String], offered: impl Fn(&str) -> bool) -> &str {
    wanted.iter().find(|w| offered(w)).unwrap_or(&wanted[0])
}
/// Whether a select option list (possibly grouped) offers a value.
fn offers(list: &Value, id: &str) -> bool {
    list.as_array()
        .into_iter()
        .flatten()
        .any(|o| o["value"] == id || offers(&o["options"], id))
}
fn mode_offered(available: &Value, id: &str) -> bool {
    available
        .as_array()
        .into_iter()
        .flatten()
        .any(|m| m["id"] == id)
}
async fn set_option(
    server: &Server,
    session: &str,
    id: &Value,
    options: &Value,
    desired: &str,
) -> Result<()> {
    // Some providers use grouped lists. Only select a provider-offered mode.
    let provider = &server.provider;
    ensure!(
        offers(options, desired),
        "{} does not offer the requested permission mode ({desired})",
        provider.title
    );
    let changed = server
        .call(
            "session/set_config_option",
            json!({"sessionId":session,"configId":id,"value":desired}),
            30,
        )
        .await?;
    ensure!(
        changed["configOptions"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|o| &o["id"] == id && o["currentValue"] == desired),
        "{} did not confirm permission mode {desired}",
        provider.title
    );
    Ok(())
}
async fn set_mode(server: &Server, session: &str, available: &Value, desired: &str) -> Result<()> {
    ensure!(
        mode_offered(available, desired),
        "{} does not offer the requested permission mode ({desired})",
        server.provider.title
    );
    server
        .call(
            "session/set_mode",
            json!({"sessionId":session,"modeId":desired}),
            30,
        )
        .await?;
    Ok(())
}
fn model_choices(info: &Value) -> Vec<crate::ModelChoice> {
    fn collect(items: &Value, list: &mut Vec<crate::ModelChoice>) {
        for item in items.as_array().into_iter().flatten() {
            if let Some(id) = item["value"].as_str().or_else(|| item["modelId"].as_str()) {
                if !list.iter().any(|m| m.id == id) {
                    list.push(crate::ModelChoice {
                        id: id.into(),
                        name: item["name"].as_str().unwrap_or(id).into(),
                    });
                }
            } else if item["options"].is_array() {
                collect(&item["options"], list)
            }
        }
    }
    let mut result = vec![];
    if let Some(opt) = info["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["id"] == "model" || o["category"] == "model")
    {
        collect(&opt["options"], &mut result);
    }
    if result.is_empty() {
        collect(&info["models"]["availableModels"], &mut result);
    }
    result
}
impl AcpAdapter {
    async fn session_info(
        &self,
        server: &Arc<Server>,
        cwd: &Path,
        resume: Option<&str>,
    ) -> Result<Value> {
        let mut params = json!({"cwd":dunce::simplified(cwd),"mcpServers":[]});
        let method = if let Some(id) = resume {
            params["sessionId"] = id.into();
            if server.caps["sessionCapabilities"]["resume"].is_object() {
                "session/resume"
            } else {
                if server.caps["loadSession"] != true {
                    return Err(ResumeUnavailable(format!(
                        "{} does not advertise session/load or session/resume",
                        self.name()
                    ))
                    .into());
                }
                "session/load"
            }
        } else {
            "session/new"
        };
        let result = server.call(method, params, 60).await;
        if result.as_ref().is_err_and(|e| e.is::<LoginRequired>()) {
            // A freshly signed-in CLI needs a fresh handshake. Existing healthy sessions keep their lease.
            let mut slot = self.server.lock().await;
            if slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, server)) {
                slot.take();
            }
        }
        match result {
            // An agent that answers a load or resume with an error has refused or
            // forgotten the session. One that died (a crash, or killed after a
            // timeout) may still reopen it after a restart.
            Err(e)
                if resume.is_some()
                    && !e.is::<LoginRequired>()
                    && !e.is::<ConnectionLost>()
                    && server.alive() =>
            {
                Err(ResumeUnavailable(format!("{e:#}")).into())
            }
            other => other,
        }
    }
}
struct Session {
    server: Arc<Server>,
    id: String,
    model: String,
}
#[async_trait]
impl AgentSession for Session {
    fn id(&self) -> &str {
        &self.id
    }
    fn connected(&self) -> bool {
        self.server.alive()
    }
    fn model(&self) -> &str {
        &self.model
    }
    async fn prompt(
        &self,
        parts: Vec<Part>,
        listener: Listener,
        cancel: CancellationToken,
    ) -> Result<String> {
        ensure!(
            !parts.iter().any(|p| matches!(p, Part::Image { .. }))
                || self.server.caps["promptCapabilities"]["image"] == true,
            "{} does not advertise image input",
            self.server.provider.title
        );
        let blocks=parts.into_iter().map(|p| -> Result<Value> { Ok(match p {
            Part::Text(t)=>json!({"type":"text","text":t}),
            Part::Image{mime,bytes}=>json!({"type":"image","mimeType":mime,"data":STANDARD.encode(bytes)}),
            Part::File{name,path,mime}=>{
                let uri=url::Url::from_file_path(dunce::simplified(&path)).map_err(|_|anyhow!("Invalid attachment path"))?;
                json!({"type":"resource_link","uri":uri.as_str(),"name":name,"mimeType":mime})
            }
        })}).collect::<Result<Vec<_>>>()?;
        if cancel.is_cancelled() {
            return Ok("cancelled".into());
        }
        let pending = Arc::new(Pending::default());
        {
            let mut routes = self.server.routes.lock().unwrap();
            ensure!(
                !routes.contains_key(&self.id),
                "A prompt is already running on this session"
            );
            routes.insert(
                self.id.clone(),
                Route {
                    listener,
                    cancel: cancel.clone(),
                    lifetime: self.server.closed.child_token(),
                    pending: pending.clone(),
                },
            );
        }
        let route = RouteGuard {
            routes: &self.server.routes,
            session: &self.id,
        };
        let send = rpc(
            &self.server.provider,
            &self.server.cx,
            "session/prompt",
            json!({"sessionId":self.id,"prompt":blocks}),
        );
        tokio::pin!(send);
        let disconnected = || {
            ConnectionLost(format!(
                "{} disconnected during the prompt",
                self.server.provider.title
            ))
            .into()
        };
        let result = tokio::select! {
            biased;
            result = &mut send => result,
            _ = self.server.closed.cancelled() => Err(disconnected()),
            _ = cancel.cancelled() => {
                // Admission takes this lock and checks cancellation before counting.
                // Once this barrier passes, all earlier requests are counted and new ones are refused.
                drop(self.server.routes.lock().unwrap());
                let _ = timeout(Duration::from_secs(2), pending.settled()).await;
                let _ = self.server.cx.send_notification(UntypedMessage::new(
                    "session/cancel",
                    json!({"sessionId": self.id}),
                )?);
                // The agent must still answer the prompt, with stopReason "cancelled".
                // One that does not would keep working unseen, and a later turn on
                // this session would receive its updates: stop the process instead.
                match timeout(Duration::from_secs(10), async {
                    tokio::select! {
                        biased;
                        result = send => result,
                        _ = self.server.closed.cancelled() => Err(disconnected()),
                    }
                }).await {
                    Ok(result) => result,
                    Err(_) => {
                        self.server.kill();
                        Ok(json!({"stopReason": "cancelled"}))
                    }
                }
            }
        };
        drop(route);
        let reply = match result {
            Ok(reply) => reply,
            Err(e) => {
                // A closed transport usually means the agent exited: give the exit
                // and its last stderr a moment to arrive, then explain it.
                for _ in 0..20 {
                    if !self.server.alive() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                let detail = if self.server.alive() {
                    String::new()
                } else {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    self.server.diagnostics()
                };
                return Err(if detail.is_empty() {
                    e
                } else {
                    e.context(detail.trim().to_owned())
                });
            }
        };
        Ok(reply["stopReason"]
            .as_str()
            .unwrap_or("end_turn")
            .to_owned())
    }
}
#[cfg(test)]
mod request_tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn unanswered_form_expires_and_closes_the_responder() {
        let form = ElicitationForm::from_schema(
            "Choose a label",
            &json!({"type":"object","properties":{"label":{"type":"string"}}}),
        )
        .unwrap();
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let route = Route {
            listener: Arc::new(move |event| assert!(send.send(event).is_ok())),
            cancel: CancellationToken::new(),
            lifetime: CancellationToken::new(),
            pending: Arc::new(Pending::default()),
        };
        let run = tokio::spawn(elicitation(
            Some(route),
            form,
            std::future::pending(),
            Instant::now() + REQUEST_TIMEOUT,
        ));
        let Some(Event::Elicitation { answer, closed, .. }) = receive.recv().await else {
            panic!("Missing live elicitation");
        };
        tokio::time::advance(REQUEST_TIMEOUT - Duration::from_secs(1)).await;
        assert!(!closed.is_cancelled());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(run.await.unwrap().unwrap(), json!({"action":"cancel"}));
        assert!(closed.is_cancelled());
        assert!(answer.send(ElicitationAnswer::Decline).is_err());
    }

    #[test]
    fn malformed_permissions_cannot_offer_an_ambiguous_decision() {
        let valid = json!({"optionId":"yes","name":"Yes","kind":"allow_once"});
        assert!(permission_options(&json!([valid])).is_some());
        assert!(permission_options(
            &json!([valid, {"optionId":"yes","name":"No","kind":"reject_once"}])
        )
        .is_none());
        assert!(permission_options(&json!([valid, {"name":"No","kind":"reject_once"}])).is_none());
        assert!(permission_options(
            &json!([valid, {"optionId":" ","name":"No","kind":"reject_once"}])
        )
        .is_none());
    }
}

#[cfg(test)]
mod codex_modes {
    use super::*;
    #[test]
    fn codex_ask_is_read_only_and_full_access_matches_either_adapter() {
        let profile = order_core::settings::Settings::default()
            .provider("codex")
            .unwrap();
        assert_eq!(profile.permission_mode_key, "mode");
        assert_eq!(profile.ask_modes, ["read-only"]);
        let full = &profile.allow_all_modes;
        let old = json!([{"value":"read-only"},{"value":"auto"},{"value":"full-access"}]);
        let new = json!([{"value":"read-only"},{"value":"workspace-write"},{"value":"agent"},{"value":"agent-full-access"}]);
        assert_eq!(pick(full, |w| offers(&old, w)), "full-access");
        assert_eq!(pick(full, |w| offers(&new, w)), "agent-full-access");
        // Nothing offered: the preferred value, which set_option then refuses.
        assert_eq!(pick(full, |w| offers(&json!([]), w)), "agent-full-access");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_choices_flatten_groups_and_fall_back_to_models() {
        let info = json!({"configOptions":[{"id":"model","options":[
            {"value":"a","name":"A"},{"options":[{"value":"b"}]},{"value":"a"}]}]});
        let ids: Vec<_> = model_choices(&info).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["a", "b"]);
        let legacy = json!({"models":{"availableModels":[{"modelId":"m","name":"M"}]}});
        assert_eq!(model_choices(&legacy)[0].name, "M");
        assert!(model_choices(&json!({"sessionId":"s"})).is_empty());
    }
    #[test]
    fn permission_controls_are_recognised_per_provider() {
        let settings = order_core::settings::Settings::default();
        let custom_key = settings.provider("copilot").unwrap();
        let standard_key = settings.provider("claude").unwrap();
        let copilot = json!({"configOptions":[{"id":"allow_all","options":[{"value":"on"}]}]});
        assert!(matches!(
            mode_control(&custom_key, &copilot),
            Some(ModeControl::Config { .. })
        ));
        assert!(mode_control(&standard_key, &copilot).is_none());
        let modes =
            json!({"modes":{"currentModeId":"default","availableModes":[{"id":"default"}]}});
        assert!(matches!(
            mode_control(&standard_key, &modes),
            Some(ModeControl::Modes(_))
        ));
        assert!(mode_control(&custom_key, &modes).is_none());
    }
    #[tokio::test]
    async fn pending_answers_settle_only_after_every_guard_drops() {
        let pending = Arc::new(Pending::default());
        let (a, b) = (pending.enter(), pending.enter());
        let waiter = tokio::spawn({
            let p = pending.clone();
            async move { p.settled().await }
        });
        drop(a);
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());
        drop(b);
        timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
    }
    #[test]
    fn stderr_tail_keeps_the_last_lines() {
        let tail = crate::process::Tail::default();
        for i in 0..40 {
            tail.push_for_test(format!("line {i}\n").as_bytes());
        }
        let text = tail.text();
        assert!(
            text.starts_with("line 20") && text.ends_with("line 39"),
            "{text}"
        );
    }
}
