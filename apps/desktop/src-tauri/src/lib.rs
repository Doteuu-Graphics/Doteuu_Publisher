//! Dot Publisher desktop shell (Tauri 2).
//!
//! Thin: one command `rpc(method, params)` forwards to `dp_core::api::call` on a blocking
//! thread (network, disk), and `open_url` opens Modrinth pages in the system browser.

use std::sync::Arc;

use dp_core::api::{Ctx, call};
use dp_core::store::Store;
use serde_json::{Value, json};

#[tauri::command]
async fn rpc(ctx: tauri::State<'_, Arc<Ctx>>, method: String, params: Value) -> Result<Value, Value> {
    let ctx = ctx.inner().clone();
    tauri::async_runtime::spawn_blocking(move || call(&ctx, &method, params))
        .await
        .map_err(|e| json!({ "kind": "internal", "message": e.to_string() }))?
}

/// "다른 이름으로 저장": a text file the page made (a language file to translate, launcher.json).
/// The admin picks where; `None` when they cancel. Only a file name is suggested, never a folder.
#[tauri::command]
async fn save_text(app: tauri::AppHandle, name: String, text: String) -> Result<Option<String>, String> {
    save_as(app, name, text.into_bytes()).await
}

/// The same for a picture the page drew (the guide for players); `data` is base64
#[tauri::command]
async fn save_image(app: tauri::AppHandle, name: String, data: String) -> Result<Option<String>, String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    save_as(app, name, bytes).await
}

async fn save_as(app: tauri::AppHandle, name: String, bytes: Vec<u8>) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let name: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " ._-()[]".contains(c) { c } else { '_' })
        .take(120)
        .collect();
    let name = if name.trim_matches(['.', ' ']).is_empty() { "file.txt".to_owned() } else { name };
    // the dialog blocks: keep it off the main thread
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app.dialog().file().set_file_name(&name).blocking_save_file() else {
            return Ok(None);
        };
        let path = path.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        Ok(Some(path.display().to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// After `update.install` handed the new version to the helper: quit, the helper installs it
/// and starts the app again
#[tauri::command]
fn quit_for_update(app: tauri::AppHandle) {
    app.exit(0);
}

/// Only Modrinth project pages and this build's release pages; anything else is refused
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    let releases = dp_core::app_update::release_page_prefix();
    if !url.starts_with("https://modrinth.com/") && !releases.is_some_and(|p| url.starts_with(&p)) {
        return Err("only Modrinth and release pages can be opened".into());
    }
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
}

pub fn run() {
    let store = match Store::detect() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Dot Publisher: {e}");
            std::process::exit(1);
        }
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::new(Ctx::new(store).with_self_install()))
        .invoke_handler(tauri::generate_handler![rpc, open_url, quit_for_update, save_text, save_image])
        .run(tauri::generate_context!())
        .expect("Dot Publisher failed to start");
}
