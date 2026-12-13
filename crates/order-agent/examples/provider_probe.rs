//! Opt-in upstream adapter check with a disposable working directory.
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use order_agent::{
    AcpAdapter, AgentAdapter, AgentSession, CancellationToken, ElicitationAnswer, Event, Part,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

async fn answer(session: &dyn AgentSession, parts: Vec<Part>) -> Result<String> {
    let text = Arc::new(Mutex::new(String::new()));
    let out = text.clone();
    let listener = Arc::new(move |event| match event {
        Event::Text(s) => out.lock().unwrap().push_str(&s),
        Event::Permission { answer, .. } => {
            let _ = answer.send(None);
        }
        Event::Elicitation { answer, .. } => {
            let _ = answer.send(ElicitationAnswer::Decline);
        }
        _ => {}
    });
    tokio::time::timeout(
        Duration::from_secs(90),
        session.prompt(parts, listener, CancellationToken::new()),
    )
    .await
    .context("Timed out waiting for the model turn to finish")??;
    let result = text.lock().unwrap().to_uppercase();
    Ok(result)
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let provider = args.next().context(
        "usage: provider_probe <provider> <absolute ACP entry|auto> [--turn | --resume]",
    )?;
    let mut profile = order_core::settings::Settings::default().provider(&provider)?;
    profile.command = PathBuf::from(args.next().context("Missing ACP entry point")?);
    let mode = args.next();
    ensure!(
        matches!(mode.as_deref(), None | Some("--turn" | "--resume")),
        "Unknown probe mode"
    );
    let work = tempfile::tempdir()?;
    let adapter = AcpAdapter::new(profile.clone());
    adapter.warm_up().await?;
    println!("{}: ACP v1 handshake passed", adapter.name());
    let models = adapter.models(work.path()).await?;
    let model = models
        .iter()
        .find(|m| m.name.to_lowercase().contains("haiku"))
        .map(|m| m.id.as_str());
    let session = adapter.open(work.path(), None, model, false).await?;
    println!(
        "{}: opened session, {} model choices, current model {}",
        adapter.name(),
        models.len(),
        session.model()
    );
    if mode.is_some() {
        let bytes = STANDARD.decode(include_str!("../../../tools/fixtures/red.b64").trim())?;
        let reply=answer(session.as_ref(),vec![Part::Text("Remember the word BASIL. Reply with just BASIL and the color of the attached image. Do not use tools.".into()),Part::Image{mime:"image/png".into(),bytes}]).await?;
        ensure!(
            reply.contains("BASIL") && reply.contains("RED"),
            "Missing fixture word or image color in the response"
        );
        println!("{}: received streamed image answer", adapter.name());
    }
    if mode.as_deref() == Some("--resume") {
        let id = session.id().to_owned();
        drop(session);
        drop(adapter);
        let fresh = AcpAdapter::new(profile);
        let restored = fresh.open(work.path(), Some(&id), model, false).await?;
        println!("{}: reopened provider session", fresh.name());
        let reply=answer(restored.as_ref(),vec![Part::Text("Reply with just the word I asked you to remember in the previous turn. Do not use tools.".into())]).await?;
        ensure!(
            reply.contains("BASIL"),
            "Previous conversation was not recovered"
        );
        println!("{}: resumed on a fresh connection", fresh.name());
    }
    Ok(())
}
