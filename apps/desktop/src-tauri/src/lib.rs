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
        .manage(Arc::new(Ctx::new(store).with_self_install()))
        .invoke_handler(tauri::generate_handler![rpc, open_url, quit_for_update])
        .run(tauri::generate_context!())
        .expect("Dot Publisher failed to start");
}
