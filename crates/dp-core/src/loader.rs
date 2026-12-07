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

fn check_game(game: &str) -> Result<()> {
    if game.is_empty() || !game.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)) {
        return Err(invalid(format!("not a game version: {game:?}")));
    }
    Ok(())
}

/// A JSON document from a loader's official server
fn get(what: &str, url: &str) -> Result<Vec<u8>> {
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
    response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| Error::Network(format!("{what}: {e}")))
}

/// Newest stable Fabric loader for a game version (meta.fabricmc.net)
pub fn fabric_latest(game: &str) -> Result<String> {
    check_game(game)?;
    let bytes = get("Fabric", &format!("https://meta.fabricmc.net/v2/versions/loader/{game}"))?;
    let list: Vec<FabricEntry> = serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("Fabric: {e}")))?;
    list.into_iter()
        .find(|e| e.loader.stable)
        .map(|e| e.loader.version)
        .ok_or_else(|| Error::NotFound(format!("Fabric loader for {game}")))
}

/// Numbers of a dotted version (`21.1.268-beta` → [21, 1, 268])
fn numbers(v: &str) -> Option<Vec<u64>> {
    v.split(['-', '+']).next()?.split('.').map(|p| p.parse().ok()).collect()
}

/// The game version of a NeoForge version (`21.1.268` → `1.21.1`, `26.3.0.119` → `26.3`)
fn neoforge_game(version: &str) -> Option<String> {
    match numbers(version)?.as_slice() {
        [minor, patch, _] if (20..25).contains(minor) => {
            Some(if *patch == 0 { format!("1.{minor}") } else { format!("1.{minor}.{patch}") })
        }
        [year, drop, hotfix, _] if *year >= 25 => {
            Some(if *hotfix == 0 { format!("{year}.{drop}") } else { format!("{year}.{drop}.{hotfix}") })
        }
        _ => None,
    }
}

/// The newest NeoForge release for a game version from the version list; a beta only when
/// there is no release yet
pub fn pick_neoforge(list: &serde_json::Value, game: &str) -> Option<String> {
    let candidates = list["versions"].as_array()?.iter().filter_map(|v| v.as_str()).filter(|v| {
        !v.contains("alpha") && !v.contains("snapshot") && !v.contains('+') && neoforge_game(v).as_deref() == Some(game)
    });
    candidates.max_by_key(|v| (!v.contains('-'), numbers(v).unwrap_or_default())).map(str::to_owned)
}

/// Forge's recommended version for a game version, else its latest
pub fn pick_forge(promotions: &serde_json::Value, game: &str) -> Option<String> {
    [format!("{game}-recommended"), format!("{game}-latest")]
        .iter()
        .find_map(|k| promotions["promos"][k].as_str())
        .map(str::to_owned)
}

/// Newest NeoForge release for a game version (maven.neoforged.net)
pub fn neoforge_latest(game: &str) -> Result<String> {
    check_game(game)?;
    let bytes = get("NeoForge", "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge")?;
    let list = serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("NeoForge: {e}")))?;
    pick_neoforge(&list, game).ok_or_else(|| Error::NotFound(format!("NeoForge for {game}")))
}

/// Forge's recommended (else latest) version for a game version (files.minecraftforge.net)
pub fn forge_latest(game: &str) -> Result<String> {
    check_game(game)?;
    let bytes = get("Forge", "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json")?;
    let promos = serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("Forge: {e}")))?;
    pick_forge(&promos, game).ok_or_else(|| Error::NotFound(format!("Forge for {game}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_neoforge_and_forge_versions() {
        let list = json!({"versions": ["21.1.268", "21.1.270-beta", "26.3.0.118", "26.3.0.119", "26.3.1.1-beta",
            "26.3.0.121+snapshot", "0.25w14craftmine.3-beta"]});
        assert_eq!(pick_neoforge(&list, "1.21.1").as_deref(), Some("21.1.268"));
        assert_eq!(pick_neoforge(&list, "26.3").as_deref(), Some("26.3.0.119"));
        assert_eq!(pick_neoforge(&list, "26.3.1").as_deref(), Some("26.3.1.1-beta"));
        assert!(pick_neoforge(&list, "1.20.1").is_none());
        let promos = json!({"promos": {"26.3-latest": "66.1.10", "26.3-recommended": "66.1.9", "1.21-latest": "51.0.33"}});
        assert_eq!(pick_forge(&promos, "26.3").as_deref(), Some("66.1.9"));
        assert_eq!(pick_forge(&promos, "1.21").as_deref(), Some("51.0.33"));
        assert!(pick_forge(&promos, "1.20").is_none());
    }
}
