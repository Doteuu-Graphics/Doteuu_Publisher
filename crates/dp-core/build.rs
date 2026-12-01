//! Build-time settings for official builds.
//!
//! `DP_GITHUB_CLIENT_ID` (the Doteuu GitHub App's client id, for "Sign in with GitHub" by device
//! code) comes from the environment (CI secrets) or, for local builds, from the repository's
//! `.env` file, which is never committed. Without it the Publisher builds fine and the account
//! screen offers pasting a personal access token instead.

use std::path::Path;

const KEYS: [&str; 3] = ["DP_GITHUB_CLIENT_ID", "DP_UPDATE_REPO", "DP_UPDATE_TOKEN"];

fn main() {
    let env_file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.env");
    println!("cargo:rerun-if-changed={}", env_file.display());
    for key in KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        if std::env::var_os(key).is_some() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&env_file) else {
            continue;
        };
        let value = text.lines().find_map(|line| {
            // Notepad may save UTF-8 with a byte order mark
            let (k, v) = line.trim_start_matches('\u{feff}').trim().split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned())
        });
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            println!("cargo:rustc-env={key}={value}");
        }
    }
}
