// ABOUTME: The "Pair iPhone" window: shows the pairing QR code, or the tunnel error when there is no URL.
// ABOUTME: Data goes in with eval, so the window needs no IPC permission; screen capture shows it blank.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use tauri::webview::PageLoadEvent;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use crate::receive::pairing;

const LABEL: &str = "pair";

pub fn show_pairing(app: &tauri::AppHandle, link: &str) -> tauri::Result<()> {
    let qr = format!(
        "data:image/png;base64,{}",
        STANDARD.encode(pairing::qr_png(link))
    );
    show(app, serde_json::json!({ "qr": qr, "link": link }))
}

pub fn show_error(app: &tauri::AppHandle, error: &str) -> tauri::Result<()> {
    show(app, serde_json::json!({ "error": error }))
}

fn show(app: &tauri::AppHandle, payload: serde_json::Value) -> tauri::Result<()> {
    let script = format!("window.__glitchSpotPair({payload})");
    crate::activate_application();
    if let Some(window) = app.get_webview_window(LABEL) {
        window.eval(&script)?;
        window.show()?;
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("pair.html".into()))
        .title("Pair iPhone")
        .inner_size(400.0, 560.0)
        .resizable(false)
        .content_protected(true)
        .on_page_load(move |window, load| {
            if load.event() == PageLoadEvent::Finished {
                let _ = window.eval(&script);
            }
        })
        .build()?;
    Ok(())
}
