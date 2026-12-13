use super::{sources::generated_name, Attachments};
use crate::shell::{
    native, on_ui, present_notice, resume_after_capture, window, LauncherWindow, Notifications,
    Runtime,
};
use anyhow::Result;
use order_app::presenter::{ApplicationEvent, Outcome};
use order_core::catalog::Attachment;
use tauri::{AppHandle, Manager};

pub(crate) struct CaptureSelection(pub fn() -> Result<Option<Vec<u8>>>);

struct Surfaces {
    launcher_focused: bool,
    popup_visible: bool,
    chat_visible: bool,
}

impl Surfaces {
    fn restore(self, app: &AppHandle, outcome: Outcome) {
        app.state::<Runtime>()
            .update(|_, _, launcher| launcher.finish_capture());
        let notice = app.state::<Notifications>().current();
        resume_after_capture(app, self.launcher_focused);
        let chat_visible = app.state::<crate::chat::Chats>().visible();
        if chat_visible && (self.popup_visible || !self.chat_visible) {
            crate::chat::show(app);
        }
        if let Some(notice) = notice {
            present_notice(app, notice.id);
        }
        crate::presenter::emit(app, ApplicationEvent::CaptureFinished(outcome));
    }
}

struct Suspension {
    app: AppHandle,
    surfaces: Option<Surfaces>,
}

impl Suspension {
    fn start(app: &AppHandle, epoch: u64) -> Result<Self> {
        let launcher = native(&window(app, "launcher"));
        let popup = window(app, "popup");
        let chat_visible = app.state::<crate::chat::Chats>().visible();
        let retired_picker = app
            .state::<Runtime>()
            .update(|_, _, launcher| launcher.start_capture(epoch))?;
        let suspension = Self {
            app: app.clone(),
            surfaces: Some(Surfaces {
                launcher_focused: launcher.foreground(),
                popup_visible: popup.is_visible().unwrap_or(false),
                chat_visible,
            }),
        };
        let surface = app.state::<LauncherWindow>();
        if !launcher.dismiss(surface.cloaked()) {
            surface.set_cloaked(false);
        }
        native(&popup).dismiss(false);
        drop(retired_picker);
        crate::presenter::emit(app, ApplicationEvent::CaptureStarted);
        Ok(suspension)
    }

    fn restore(mut self, app: &AppHandle, outcome: Outcome) {
        if let Some(surfaces) = self.surfaces.take() {
            surfaces.restore(app, outcome);
        }
    }
}

impl Drop for Suspension {
    fn drop(&mut self) {
        if let Some(surfaces) = self.surfaces.take() {
            let owner = self.app.clone();
            let _ = self
                .app
                .run_on_main_thread(move || surfaces.restore(&owner, Outcome::Cancelled));
        }
    }
}

async fn run(app: AppHandle, epoch: u64) -> Result<Option<Attachment>> {
    let suspension = on_ui(&app, move |app| Suspension::start(app, epoch)).await??;
    let owner = app.clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    let worker = std::thread::Builder::new()
        .name("Order capture".into())
        .spawn(move || {
            let result = (owner.state::<CaptureSelection>().0)().and_then(|answer| {
                answer
                    .map(|bytes| {
                        owner.state::<Attachments>().staged(
                            bytes.as_slice(),
                            generated_name(&owner.state::<Runtime>()),
                            true,
                        )
                    })
                    .transpose()
            });
            // Keep the file private until the caller restores the surfaces.
            // If the caller leaves early, the file drops along with this result.
            let _ = send.send(result);
        });
    let result = match worker {
        Ok(_) => receive.await.unwrap_or_else(|error| Err(error.into())),
        Err(error) => Err(error.into()),
    };
    let outcome = match &result {
        Ok(Some(_)) => Outcome::Succeeded,
        Ok(None) => Outcome::Cancelled,
        Err(_) => Outcome::Failed,
    };
    on_ui(&app, move |app| suspension.restore(app, outcome)).await?;
    Ok(result?.map(|item| app.state::<Attachments>().insert(vec![item]).pop().unwrap()))
}

#[tauri::command]
pub async fn start_capture(app: AppHandle, epoch: u64) -> Result<Option<Attachment>, String> {
    run(app, epoch).await.map_err(|error| format!("{error:#}"))
}
