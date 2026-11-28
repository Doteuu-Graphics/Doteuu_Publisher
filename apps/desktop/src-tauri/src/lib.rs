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

/// Only project pages; anything else from the page is refused
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://modrinth.com/") {
        return Err("only Modrinth pages can be opened".into());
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
        .manage(Arc::new(Ctx::new(store)))
        .invoke_handler(tauri::generate_handler![rpc, open_url])
        .run(tauri::generate_context!())
        .expect("Dot Publisher failed to start");
}
