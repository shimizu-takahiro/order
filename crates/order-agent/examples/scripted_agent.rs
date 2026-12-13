//! ACP test peer for the private-desktop integration driver.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    path::PathBuf,
    time::{Duration, Instant},
};
fn send(v: Value) {
    let mut out = io::stdout().lock();
    writeln!(out, "{v}").unwrap();
    out.flush().unwrap()
}
fn reply(id: &Value, result: Value) {
    send(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
fn chunk(session: &str, text: &str) {
    send(
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}}),
    )
}
fn done(s: &str, id: &Value) {
    send(
        json!({"jsonrpc":"2.0","method":"github.com/copilot/sessionEvent","params":{"sessionId":s,"type":"assistant.idle"}}),
    );
    reply(id, json!({"stopReason":"end_turn"}))
}
struct Fixture {
    id: &'static str,
    args: &'static [&'static str],
    mode_key: &'static str,
    manual: &'static str,
    full: &'static str,
    copilot_events: bool,
    remove_env: &'static [&'static str],
}

const FIXTURES: [Fixture; 5] = [
    Fixture {
        id: "copilot",
        args: &["--acp", "--no-auto-update", "--disable-builtin-mcps"],
        mode_key: "allow_all",
        manual: "off",
        full: "on",
        copilot_events: true,
        remove_env: &["COPILOT_ALLOW_ALL", "COPILOT_ASSISTED_APPROVAL"],
    },
    Fixture {
        id: "gemini",
        args: &["--acp"],
        mode_key: "mode",
        manual: "default",
        full: "yolo",
        copilot_events: false,
        remove_env: &[],
    },
    Fixture {
        id: "claude",
        args: &[],
        mode_key: "mode",
        manual: "default",
        full: "bypassPermissions",
        copilot_events: false,
        remove_env: &[],
    },
    Fixture {
        id: "codex",
        args: &[],
        mode_key: "mode",
        manual: "read-only",
        full: "agent-full-access",
        copilot_events: false,
        remove_env: &[],
    },
    Fixture {
        id: "custom",
        args: &["one argument", ""],
        mode_key: "review",
        manual: "manual",
        full: "unrestricted",
        copilot_events: false,
        remove_env: &[],
    },
];

struct Session {
    turns: u32,
    cwd: String,
    model: String,
    allow: String,
    pending: Option<Value>,
}
struct Question {
    session: String,
    prompt: Value,
    label: String,
}

fn question(request: &str, sid: &str, label: &str) {
    send(json!({
        "jsonrpc": "2.0", "id": request, "method": "elicitation/create", "params": {
            "mode": "form", "sessionId": sid, "message": format!("Choose a strategy for {label}."),
            "requestedSchema": {"type": "object", "required": ["strategy"], "properties": {
                "strategy": {"type": "string", "title": "Strategy", "default": "careful", "oneOf": [
                    {"const": "careful", "title": "Careful"}, {"const": "quick", "title": "Quick"}
                ]},
                "details": {"type": "string", "title": "Details", "maxLength": 64},
                "checks": {"type": "array", "title": "Checks", "items": {"anyOf": [
                    {"const": "lint", "title": "Lint"}, {"const": "tests", "title": "Tests"}
                ]}}
            }}
        }
    }));
}
fn options(s: &Session, fixture: &Fixture) -> Value {
    let (key, manual, full) = (fixture.mode_key, fixture.manual, fixture.full);
    json!([{"id":"model","category":"model","currentValue":s.model,"options":[{"group":"standard","options":[{"value":"fixture","name":"Fixture default"},{"value":"fixture-alt","name":"Fixture alternate"}]}]},{"id":key,"currentValue":s.allow,"options":[{"value":manual,"name":"Manual"},{"value":full,"name":"Full"}]}])
}
fn main() {
    let root = PathBuf::from(std::env::var_os("APPDATA").unwrap());
    let exe = std::env::current_exe().unwrap();
    let stem = exe.file_stem().unwrap().to_str().unwrap();
    let provider = stem.strip_prefix("fixture-").unwrap_or("copilot");
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    run(root, provider, &args);
}

pub(crate) fn run(root: PathBuf, provider: &str, args: &[String]) {
    assert!(
        root.join("order-test-profile").is_file(),
        "Order.IsolatedScriptedAgentFixture.v1: expected disposable application data"
    );
    let fixture = FIXTURES
        .iter()
        .find(|fixture| fixture.id == provider)
        .expect("known fixture provider");
    assert_eq!(args, fixture.args);
    assert!(fixture
        .remove_env
        .iter()
        .all(|name| std::env::var_os(name).is_none()));
    std::fs::write(root.join("agent-pid"), std::process::id().to_string()).unwrap();
    let mut sessions = HashMap::<String, Session>::new();
    let mut approvals = HashMap::<String, (String, Value)>::new();
    let mut questions = HashMap::<String, Question>::new();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let msg: Value = serde_json::from_str(&line).unwrap();
        let id = &msg["id"];
        let p = &msg["params"];
        let sid = p["sessionId"].as_str().unwrap_or("");
        match msg["method"].as_str() {
            Some("initialize") => {
                assert_eq!(p["clientCapabilities"]["elicitation"], json!({"form": {}}));
                assert_eq!(
                    p["clientCapabilities"]["_meta"]["github.com/copilot"].is_object(),
                    fixture.copilot_events
                );
                reply(
                    id,
                    json!({"protocolVersion":1,"agentCapabilities":{"loadSession":!root.join("no-load").exists(),"promptCapabilities":{"image":!root.join("no-image").exists()}},"authMethods":[]}),
                )
            }
            Some("session/new" | "session/load") => {
                if root.join("signed-out").exists() {
                    send(
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"Authentication required"}}),
                    );
                    continue;
                }
                let s = if sid.is_empty() {
                    format!("s{}-{}", std::process::id(), sessions.len() + 1)
                } else {
                    sid.into()
                };
                let previous = root.join(format!("fixture-session-{s}.json"));
                let stored: Value = if !sid.is_empty() {
                    serde_json::from_slice(&std::fs::read(previous).unwrap()).unwrap()
                } else {
                    Value::Null
                };
                if !sid.is_empty() {
                    assert_eq!(stored["cwd"], p["cwd"]);
                    assert_eq!(stored["provider"], provider);
                    chunk(sid, "REPLAY SHOULD NOT APPEAR");
                }
                sessions.insert(
                    s.clone(),
                    Session {
                        turns: stored["turns"].as_u64().unwrap_or(0) as u32,
                        cwd: p["cwd"].as_str().unwrap().into(),
                        model: stored["model"].as_str().unwrap_or("fixture").into(),
                        allow: if fixture.copilot_events {
                            "off"
                        } else {
                            "initial"
                        }
                        .into(),
                        pending: None,
                    },
                );
                reply(
                    id,
                    json!({"sessionId":s,"models":{"currentModelId":sessions[&s].model},"configOptions":options(&sessions[&s], fixture)}),
                )
            }
            Some("session/set_config_option") => {
                let session = sessions.get_mut(sid).unwrap();
                match p["configId"].as_str() {
                    Some("model") => session.model = p["value"].as_str().unwrap().into(),
                    Some(key) if key == fixture.mode_key => {
                        session.allow = p["value"].as_str().unwrap().into()
                    }
                    _ => panic!("Unknown setting"),
                }
                reply(id, json!({"configOptions":options(session, fixture)}));
            }
            Some("session/prompt") => {
                let session = sessions.get_mut(sid).unwrap();
                session.turns += 1;
                std::fs::write(root.join(format!("fixture-session-{sid}.json")),json!({"provider":provider,"cwd":session.cwd,"model":session.model,"allow":session.allow,"turns":session.turns,"prompt":p["prompt"]}).to_string()).unwrap();
                let blocks = p["prompt"].as_array().unwrap();
                // Order's restored conversation comes first; answer the new message.
                let text = blocks
                    .iter()
                    .filter_map(|b| b["text"].as_str())
                    .find(|t| !t.starts_with("Order restored this conversation"))
                    .unwrap_or("image");
                if matches!(text, "Approval" | "No deny option") {
                    let request = format!("permission-{sid}-{}", session.turns);
                    approvals.insert(request.clone(), (sid.into(), id.clone()));
                    let mut choices = vec![
                        json!({"kind":"allow_once","name":"Allow once","optionId":"yes-opaque"}),
                    ];
                    if text == "Approval" {
                        choices.push(
                            json!({"kind":"reject_once","name":"Deny once","optionId":"no-opaque"}),
                        );
                    }
                    send(
                        json!({"jsonrpc":"2.0","id":request,"method":"session/request_permission","params":{"sessionId":sid,"toolCall":{"toolCallId":"edit","title":"Edit example.txt","content":[{"type":"diff","path":"example.txt","oldText":"before","newText":"after"}]},"options":choices}}),
                    )
                } else if let Some(label @ ("alpha" | "beta" | "stop" | "disconnect")) =
                    text.strip_prefix("Elicitation ")
                {
                    let request = format!("elicitation-{sid}-{}", session.turns);
                    questions.insert(
                        request.clone(),
                        Question {
                            session: sid.into(),
                            prompt: id.clone(),
                            label: label.into(),
                        },
                    );
                    let hold = root.join("hold-beta-elicitation");
                    if label == "beta" && hold.is_file() {
                        let sid = sid.to_owned();
                        std::thread::spawn(move || {
                            let deadline = Instant::now() + Duration::from_secs(30);
                            while hold.is_file() {
                                assert!(Instant::now() < deadline, "Beta fixture gate timed out");
                                std::thread::sleep(Duration::from_millis(20));
                            }
                            question(&request, &sid, "beta");
                        });
                    } else {
                        question(&request, sid, label);
                    }
                    if label == "stop" {
                        session.pending = Some(id.clone());
                    }
                } else if text == "Disconnect now" {
                    eprintln!("Scripted peer disconnected");
                    std::process::exit(3);
                } else if text == "Hold" {
                    chunk(sid, "First chunk");
                    session.pending = Some(id.clone())
                } else {
                    let n = session.turns;
                    let id = id.clone();
                    let s = sid.to_owned();
                    let text = text.to_string();
                    let image = blocks.iter().any(|b| {
                        b["type"] == "image" && b["data"].as_str().is_some_and(|s| !s.is_empty())
                    });
                    let file = blocks.iter().any(|b| {
                        b["type"] == "resource_link"
                            && b["uri"].as_str().is_some_and(|u| u.starts_with("file:"))
                    });
                    std::thread::spawn(move || {
                        chunk(&s, "**First chunk** ");
                        std::thread::sleep(Duration::from_millis(if n == 1 { 220 } else { 30 }));
                        chunk(&s,&format!("{text} / {s} turn {n} / image {image} file {file}\n\n<script>bad()</script> [unsafe](javascript:bad)"));
                        if text == "Markdown" {
                            chunk(&s,"\n\n![local](palette.png) ![external](https://example.test/not-loaded.png)\n\n```rust\nlet n = 3;\n```");
                        }
                        done(&s, &id);
                    });
                }
            }
            Some("session/cancel") => {
                assert!(!questions
                    .values()
                    .any(|q| q.session == sid && q.label == "stop"));
                if let Some(id) = sessions.get_mut(sid).and_then(|s| s.pending.take()) {
                    reply(&id, json!({"stopReason":"cancelled"}))
                }
            }
            None => {
                if let Some((s, prompt)) = id.as_str().and_then(|i| approvals.remove(i)) {
                    chunk(
                        &s,
                        msg["result"]["outcome"]["optionId"]
                            .as_str()
                            .unwrap_or("cancelled"),
                    );
                    done(&s, &prompt)
                } else if let Some(q) = id.as_str().and_then(|id| questions.remove(id)) {
                    let result = &msg["result"];
                    let action = result["action"].as_str().unwrap();
                    if q.label == "stop" {
                        assert_eq!(action, "cancel");
                        continue;
                    }
                    let decision = match action {
                        "accept" => {
                            let strategy = result["content"]["strategy"].as_str().unwrap();
                            assert!(matches!(strategy, "careful" | "quick"));
                            if let Some(details) = result["content"].get("details") {
                                assert!(details.as_str().is_some_and(|s| s.chars().count() <= 64));
                            }
                            if let Some(checks) = result["content"].get("checks") {
                                assert!(checks
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .all(|c| c == "lint" || c == "tests"));
                            }
                            format!("accept {strategy}")
                        }
                        "decline" | "cancel" => action.to_owned(),
                        _ => panic!("Unrecognized decision"),
                    };
                    chunk(&q.session, &format!("elicitation {}: {decision}", q.label));
                    done(&q.session, &q.prompt);
                }
            }
            _ => {}
        }
    }
}
