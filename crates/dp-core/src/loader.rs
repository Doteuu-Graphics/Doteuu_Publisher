//! Latest stable loader versions from the loaders' official metadata.

use std::time::Duration;

use serde::Deserialize;

use crate::error::{Error, Result, invalid};

#[derive(Deserialize)]
struct FabricEntry {
    loader: FabricLoader,
}

#[derive(Deserialize)]
struct FabricLoader {
    version: String,
    #[serde(default)]
    stable: bool,
}

/// Newest stable Fabric loader for a game version (meta.fabricmc.net)
pub fn fabric_latest(game: &str) -> Result<String> {
    if game.is_empty() || !game.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)) {
        return Err(invalid(format!("not a game version: {game:?}")));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(concat!(
            "Doteuu-Graphics/Dot-Publisher/",
            env!("CARGO_PKG_VERSION"),
            " (+https://doteuu.com)"
        ))
        .build()
        .into();
    let mut response = agent
        .get(format!("https://meta.fabricmc.net/v2/versions/loader/{game}"))
        .call()
        .map_err(|e| Error::Network(format!("Fabric: {e}")))?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| Error::Network(format!("Fabric: {e}")))?;
    let list: Vec<FabricEntry> = serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("Fabric: {e}")))?;
    list.into_iter()
        .find(|e| e.loader.stable)
        .map(|e| e.loader.version)
        .ok_or_else(|| Error::NotFound(format!("Fabric loader for {game}")))
}
