//! Incremental Markdown rendering for the selected presenter transcript.
use super::*;
use order_app::{
    chat::wire::{AnswerView, CachedTurn, ChatSnapshot, ThreadOut, TurnOut, ViewTurn},
    presenter::PresentedThread,
};

pub(super) fn schedule(app: &AppHandle, id: &str) {
    if !app
        .state::<Chats>()
        .rendering
        .lock()
        .unwrap()
        .insert(id.to_owned())
    {
        return;
    }
    let app = app.clone();
    let id = id.to_owned();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let _ = tauri::async_runtime::spawn_blocking(move || stream_answers(&app, &id)).await;
    });
}

#[derive(Default)]
pub(super) struct TurnRender {
    answer: Arc<Mutex<Markdown>>,
    fed: usize,
    shown: usize,
    tail: String,
    finished: bool,
}

struct Feed {
    turn: String,
    answer: Arc<Mutex<Markdown>>,
    fresh: String,
    finished: bool,
}

/// Capture only fresh bytes. The renderer may read local images off-lock.
fn feeds(thread: &PresentedThread, output: &mut ThreadOutput, all: bool) -> Vec<Feed> {
    let mut work = Vec::new();
    let last = thread.turns.len().saturating_sub(1);
    for (index, turn) in thread.turns.iter().enumerate() {
        let finished = turn.turn.ended.is_some();
        let render = output.turns.entry(turn.turn.id.clone()).or_default();
        let changed = turn.answer.len() != render.fed || finished != render.finished;
        // The final answer may still need to be streamed after a snapshot fed
        // the renderer. Keep earlier turns with unread bytes in the same pass.
        if !changed && (all || index != last) {
            continue;
        }
        let fresh = turn.answer.suffix(render.fed);
        render.fed = turn.answer.len();
        render.finished = finished;
        work.push(Feed {
            turn: turn.turn.id.clone(),
            answer: render.answer.clone(),
            fresh,
            finished,
        });
    }
    work
}

fn render(app: &AppHandle, feeds: &[Feed], sources: Option<(PathBuf, Vec<Batch>)>) {
    for feed in feeds {
        let mut md = feed.answer.lock().unwrap_or_else(|e| e.into_inner());
        if !feed.fresh.is_empty() {
            md.push(&feed.fresh);
        }
        md.render(feed.finished, |target| {
            let (cwd, batches) = sources.as_ref()?;
            local_image(app, cwd, batches, target)
        });
    }
}

fn stream_answers(app: &AppHandle, id: &str) {
    let state = app.state::<Chats>();
    let _gate = state.render.lock().unwrap_or_else(|e| e.into_inner());
    // Text arriving from here on schedules another pass.
    state.rendering.lock().unwrap().remove(id);
    let work = {
        let mut popup = state.popup.lock().unwrap();
        if !popup.showing(id) {
            return;
        }
        let PopupProjection { source, output } = &mut *popup;
        let Some(thread) = source.threads.get(id) else {
            return;
        };
        feeds(thread, output.entry(id.into()).or_default(), false)
    };
    let sources = state.render_sources.lock().unwrap().get(id).cloned();
    render(app, &work, sources);
    let mut popup = state.popup.lock().unwrap();
    let Some(output) = popup.output.get_mut(id) else {
        return;
    };
    let mut changes = Vec::new();
    for feed in &work {
        let Some(turn) = output.turns.get_mut(&feed.turn) else {
            continue;
        };
        let md = feed.answer.lock().unwrap_or_else(|e| e.into_inner());
        for (index, html) in md.blocks.iter().enumerate().skip(turn.shown) {
            changes.push(Change::Block {
                turn: feed.turn.clone(),
                index,
                html: html.clone(),
            });
        }
        turn.shown = md.blocks.len();
        if md.tail != turn.tail {
            turn.tail.clone_from(&md.tail);
            changes.push(Change::Tail {
                turn: feed.turn.clone(),
                html: md.tail.clone(),
            });
        }
    }
    for change in changes {
        popup.output(&state, id, change);
    }
}

pub(super) fn snapshot(
    app: &AppHandle,
    have: &[String],
    have_seq: Option<u64>,
) -> serde_json::Value {
    let state = app.state::<Chats>();
    let _gate = state.render.lock().unwrap_or_else(|e| e.into_inner());
    let mut snapshot = loop {
        let (id, work) = {
            let mut popup = state.popup.lock().unwrap();
            let PopupProjection { source, output } = &mut *popup;
            let id = source.display.thread.clone();
            let work = id
                .as_ref()
                .and_then(|id| {
                    let thread = source.threads.get(id)?;
                    Some(feeds(thread, output.entry(id.clone()).or_default(), true))
                })
                .unwrap_or_default();
            (id, work)
        };
        if !work.is_empty() {
            let sources = id
                .as_ref()
                .and_then(|id| state.render_sources.lock().unwrap().get(id).cloned());
            render(app, &work, sources);
        }
        let popup = state.popup.lock().unwrap();
        if popup.source.display.thread != id {
            continue;
        }
        break capture(&popup, have, have_seq);
    };
    if let Some(thread) = &snapshot.thread {
        snapshot.visibility = state
            .book
            .lock()
            .unwrap()
            .surfaces
            .popup_visibility(&thread.id)
            .map(str::to_owned);
    }
    serde_json::to_value(snapshot).unwrap_or_default()
}

fn capture(popup: &PopupProjection, have: &[String], have_seq: Option<u64>) -> ChatSnapshot {
    let display = &popup.source.display;
    let selected = display
        .thread
        .as_ref()
        .and_then(|id| Some((id, popup.source.threads.get(id)?, popup.output.get(id)?)));
    let seq = selected.map_or(0, |(_, _, output)| output.seq);
    let thread = selected.map(|(id, thread, output)| {
        let turns = thread
            .turns
            .iter()
            .map(|turn| {
                let render = output.turns.get(&turn.turn.id);
                let md = render.map(|r| r.answer.lock().unwrap_or_else(|e| e.into_inner()));
                let current = render.zip(md.as_ref()).is_some_and(|(r, md)| {
                    r.shown == md.blocks.len()
                        && r.tail == md.tail
                        && r.fed == turn.answer.len()
                        && r.finished
                });
                if current && have_seq == Some(seq) && have.contains(&turn.turn.id) {
                    TurnOut::Cached(CachedTurn::new(turn.turn.id.clone()))
                } else {
                    TurnOut::Full(Box::new(ViewTurn::new(
                        &turn.turn,
                        md.map(|md| AnswerView {
                            blocks: md.blocks.clone(),
                            tail: md.tail.clone(),
                        })
                        .unwrap_or_default(),
                    )))
                }
            })
            .collect();
        ThreadOut {
            id: id.clone(),
            workspace: thread.workspace.clone(),
            provider: thread.provider.clone(),
            model: thread.model.clone(),
            turns,
        }
    });
    ChatSnapshot {
        visible: display.thread.is_some(),
        writer_error: popup.source.writer_error.clone(),
        thread,
        index: display.index,
        count: display.count,
        seq,
        visibility: None,
    }
}

fn local_image(app: &AppHandle, cwd: &Path, batches: &[Batch], target: &str) -> Option<String> {
    if target.starts_with(r"\\") || target.starts_with("//") {
        return None;
    }
    // Prefer an already owned preview (including a virtual file's display name).
    for batch in batches.iter().rev() {
        if let Some(preview) = batch.image_preview(target) {
            return Some(preview);
        }
    }
    let base = reqwest::Url::from_directory_path(dunce::simplified(cwd)).ok()?;
    let url = base.join(target).ok()?;
    if url.scheme() != "file" || url.host().is_some() {
        return None;
    }
    let local = url.to_file_path().ok()?;
    if !local.starts_with(cwd)
        || !matches!(
            local.extension()?.to_str()?.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
        )
    {
        return None;
    }
    let resolved = dunce::canonicalize(local).ok()?;
    if !resolved.starts_with(dunce::canonicalize(cwd).ok()?) || !resolved.is_file() {
        return None;
    }
    app.asset_protocol_scope().allow_file(&resolved).ok()?;
    let mut src = reqwest::Url::parse("http://asset.localhost").ok()?;
    src.path_segments_mut().ok()?.push(resolved.to_str()?);
    Some(src.into())
}
