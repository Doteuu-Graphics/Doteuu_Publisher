//! Development bridge: `POST /rpc {"method", "params"}` → `dp_core::api::call`.
//!
//! Listens on 127.0.0.1 only. Requests must carry `X-Dot-Dev: 1` (a custom header makes
//! browsers send a CORS preflight, which this server never answers, so other web pages cannot
//! call it) and a loopback `Host` (no DNS rebinding). Vite proxies `/rpc` here (apps/web).
//! The desktop app does not use this: it calls the core through Tauri IPC.

use std::io::Read;
use std::sync::Arc;

use dp_core::api::{Ctx, call};
use dp_core::store::Store;
use serde_json::{Value, json};
use tiny_http::{Header, Method, Response, Server};

const MAX_BODY: u64 = 8 * 1024 * 1024;

fn main() {
    let port: u16 = std::env::var("DP_DEV_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(25590);
    let store = Store::detect().expect("data folder");
    eprintln!("dp-dev: data {}", store.root().display());
    let mut ctx = Ctx::new(store);
    // a fake GitHub on this PC, for trying the screens (dp-core `fake_github_to_look_at`)
    if let Some(base) = std::env::var("DP_DEV_GITHUB").ok().filter(|b| b.starts_with("http://127.0.0.1:")) {
        ctx.github = dp_core::github::Endpoints { api: base.clone(), uploads: base.clone(), web: base };
        ctx.secrets = Box::new(dp_core::secrets::MemorySecrets::default());
    }
    let ctx = Arc::new(ctx);
    let server = Server::http(("127.0.0.1", port)).expect("listen");
    eprintln!("dp-dev: http://127.0.0.1:{port}/rpc");
    for request in server.incoming_requests() {
        let ctx = ctx.clone();
        std::thread::spawn(move || handle(&ctx, request, port));
    }
}

fn header<'a>(request: &'a tiny_http::Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}

fn handle(ctx: &Ctx, mut request: tiny_http::Request, port: u16) {
    let host_ok =
        header(&request, "Host").is_some_and(|h| h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}"));
    let allowed = request.method() == &Method::Post
        && request.url() == "/rpc"
        && header(&request, "X-Dot-Dev") == Some("1")
        && host_ok;
    if !allowed {
        let _ = request.respond(Response::empty(403));
        return;
    }
    let mut body = Vec::new();
    if request.as_reader().take(MAX_BODY).read_to_end(&mut body).is_err() {
        let _ = request.respond(Response::empty(400));
        return;
    }
    let answer = match serde_json::from_slice::<Value>(&body) {
        Ok(v) => {
            let method = v["method"].as_str().unwrap_or_default().to_owned();
            let params = v.get("params").cloned().unwrap_or(json!({}));
            match call(ctx, &method, params) {
                Ok(result) => json!({ "ok": true, "result": result }),
                Err(error) => json!({ "ok": false, "error": error }),
            }
        }
        Err(e) => json!({ "ok": false, "error": { "kind": "invalid", "message": e.to_string() } }),
    };
    let json_type = Header::from_bytes("Content-Type", "application/json; charset=utf-8").expect("header");
    let _ = request.respond(Response::from_data(serde_json::to_vec(&answer).expect("json")).with_header(json_type));
}
