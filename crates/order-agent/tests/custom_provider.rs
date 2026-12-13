//! Exercise config loading and ACP startup against the native scripted agent.
use order_agent::{AcpAdapter, AgentAdapter, CancellationToken, Event, Part};
use order_core::settings::Settings;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[allow(dead_code)]
#[path = "../examples/scripted_agent.rs"]
mod scripted_agent;

const FIXTURE: &str = "--order-scripted-agent";

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [marker, root, args @ ..] = args.as_slice() {
        if marker == FIXTURE {
            scripted_agent::run(PathBuf::from(root), "custom", args);
            return;
        }
    }
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("order-test-profile"), "").unwrap();
    let executable = std::env::current_exe().unwrap();
    let command = serde_json::to_string(&executable).unwrap();
    let arguments =
        serde_json::to_string(&[FIXTURE, root.path().to_str().unwrap(), "one argument", ""])
            .unwrap();
    let settings = Settings::parse(&format!(
        "[agents.local-test]\ncommand={command}\ntitle='Local test'\nargs={arguments}\n\
         permission_mode_key='review'\nask_modes=['manual']\nallow_all_modes=['unrestricted']\n\
         [actions.ask]\nagent='local-test'\n\
         [[workspaces]]\nname='temporary'\npath='~'\nagent='local-test'"
    ))
    .unwrap();
    assert_eq!(settings.default_agent(), "local-test");
    let profile = settings.provider("local-test").unwrap();
    let adapter = AcpAdapter::new(profile.clone());
    assert_eq!(adapter.name(), "Local test");
    let cwd = dunce::canonicalize(root.path()).unwrap();
    for (allow, mode) in [(false, "manual"), (true, "unrestricted")] {
        let session = adapter.open(&cwd, None, None, allow).await.unwrap();
        let observed = Arc::new(Mutex::new((String::new(), false)));
        let capture = observed.clone();
        assert_eq!(
            session
                .prompt(
                    vec![Part::Text("custom profile".into())],
                    Arc::new(move |event| {
                        let mut capture = capture.lock().unwrap();
                        match event {
                            Event::Text(chunk) => capture.0.push_str(&chunk),
                            Event::Idle => capture.1 = true,
                            _ => {}
                        }
                    }),
                    CancellationToken::new(),
                )
                .await
                .unwrap(),
            "end_turn"
        );
        let observed = observed.lock().unwrap();
        assert!(observed.0.contains("custom profile"), "{observed:?}");
        assert!(
            !observed.1,
            "custom agent received Copilot's event semantics"
        );
        let file = root
            .path()
            .join(format!("fixture-session-{}.json", session.id()));
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved["allow"], mode);
    }
    let mut manual_only = profile;
    manual_only.allow_all_modes.clear();
    assert!(AcpAdapter::new(manual_only)
        .open(&cwd, None, None, true)
        .await
        .is_err());
}
