use super::sources::open_reference;
use super::Attachments;
use anyhow::Result;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

#[tauri::command]
pub async fn focus_after_drop(app: AppHandle, epoch: Option<u64>) -> Result<(), String> {
    crate::shell::on_ui(&app, move |app| {
        if let Some(epoch) = epoch {
            crate::shell::refocus_after_drop(app, epoch);
        }
    })
    .await
    .map_err(|error| error.to_string())
}

pub fn install_bridge(window: &WebviewWindow) -> tauri::Result<()> {
    use webview2_com::{
        CoTaskMemPWSTR, Microsoft::Web::WebView2::Win32::*, WebMessageReceivedEventHandler,
    };
    use windows::core::{Interface, PWSTR};
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    window.with_webview(move |platform| unsafe {
        let web = platform
            .controller()
            .CoreWebView2()
            .expect("WebView2 controller");
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            // A panic must not unwind into WebView2.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || -> windows::core::Result<()> {
                    let Some(args) = args else { return Ok(()) };
                    let mut source = PWSTR::null();
                    args.Source(&mut source)?;
                    let source = CoTaskMemPWSTR::from(source).to_string();
                    let local = source.starts_with("http://tauri.localhost/")
                        || source.starts_with("https://tauri.localhost/");
                    let dev =
                        cfg!(debug_assertions) && source.starts_with("http://127.0.0.1:1420/");
                    if !local && !dev {
                        return Ok(());
                    }
                    let mut msg = PWSTR::null();
                    if args.TryGetWebMessageAsString(&mut msg).is_err() {
                        return Ok(());
                    }
                    let msg = CoTaskMemPWSTR::from(msg).to_string();
                    let Some(seq) = msg
                        .strip_prefix("order-intake:")
                        .and_then(|n| n.parse::<u64>().ok())
                    else {
                        return Ok(());
                    };
                    // Only COM calls happen here, on the UI thread. Resolving and opening the
                    // path can wait on a network share, so it happens on a worker below.
                    let inspect = || -> Result<Option<PathBuf>> {
                        let Ok(args) = args.cast::<ICoreWebView2WebMessageReceivedEventArgs2>()
                        else {
                            return Ok(None);
                        };
                        let objects = args.AdditionalObjects()?;
                        let Ok(object) = objects.GetValueAtIndex(0)?.cast::<ICoreWebView2File>()
                        else {
                            return Ok(None);
                        };
                        let mut p = PWSTR::null();
                        object.Path(&mut p)?;
                        let p = CoTaskMemPWSTR::from(p).to_string();
                        Ok((!p.is_empty()).then(|| p.into()))
                    };
                    let opened = inspect();
                    let label = label.clone();
                    let owner = app.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let attachments = owner.state::<Attachments>();
                        let result = opened.and_then(|entry| {
                            entry
                                .map(|p| {
                                    open_reference(p).and_then(|(p, f)| attachments.file(p, f))
                                })
                                .transpose()
                        });
                        let (payload, published) = match result {
                            Ok(Some(item)) => {
                                let chip = attachments.insert(vec![item]).pop().unwrap();
                                (serde_json::json!({"seq": seq, "chip": chip}), Some(chip.id))
                            }
                            Ok(None) => (serde_json::json!({"seq": seq}), None),
                            Err(e) => (
                                serde_json::json!({"seq": seq, "error": e.to_string()}),
                                None,
                            ),
                        };
                        let ready = owner.emit_to(
                            tauri::EventTarget::webview_window(label),
                            "order-file",
                            payload,
                        );
                        if let (Err(_), Some(id)) = (ready, published) {
                            attachments.remove(&[id]);
                        }
                    });
                    Ok(())
                },
            ))
            .unwrap_or(Ok(()))
        }));
        let mut token = 0;
        web.add_WebMessageReceived(&handler, &mut token)
            .expect("install file bridge");
    })
}
