//! Loader versions to fill in for a new project, from the loaders' official metadata.
//! Which version to choose is decided in Doteuu_Core `dot-loader`, the same rule the Server
//! Engine and the Launcher use.

use std::time::Duration;

use dot_loader::{fabric, forge, neoforge};

use crate::error::{Error, Result, invalid};

fn check_game(game: &str) -> Result<()> {
    if !dot_loader::is_safe_version(game) {
        return Err(invalid(format!("not a game version: {game:?}")));
    }
    Ok(())
}

/// A JSON document from a loader's official server
fn get(what: &str, url: &str) -> Result<serde_json::Value> {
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
    let mut response = agent.get(url).call().map_err(|e| Error::Network(format!("{what}: {e}")))?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| Error::Network(format!("{what}: {e}")))?;
    serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("{what}: {e}")))
}

/// The stable Fabric loader for a game version (meta.fabricmc.net)
pub fn fabric_latest(game: &str) -> Result<String> {
    check_game(game)?;
    let list = get("Fabric", &fabric::loaders_url(game))?;
    fabric::pick(&list).ok_or_else(|| Error::NotFound(format!("Fabric loader for {game}")))
}

/// Newest NeoForge release for a game version (maven.neoforged.net)
pub fn neoforge_latest(game: &str) -> Result<String> {
    check_game(game)?;
    let list = get("NeoForge", neoforge::VERSIONS_URL)?;
    neoforge::pick(&list, game).ok_or_else(|| Error::NotFound(format!("NeoForge for {game}")))
}

/// Forge's recommended (else latest) version for a game version (files.minecraftforge.net);
/// Minecraft 1.17 and later, like the Server Engine and the Launcher
pub fn forge_latest(game: &str) -> Result<String> {
    check_game(game)?;
    if !forge::supported(game) {
        return Err(Error::NotFound(format!("Forge for {game} (1.17 and later only)")));
    }
    let promos = get("Forge", forge::PROMOTIONS_URL)?;
    forge::pick(&promos, game).ok_or_else(|| Error::NotFound(format!("Forge for {game}")))
}
