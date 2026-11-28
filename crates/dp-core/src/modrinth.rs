//! Modrinth API v2 (https://docs.modrinth.com/api/). Read-only, no key needed.
//!
//! Modrinth asks for a User-Agent that identifies the program; we send the product name and the
//! public site only (no personal contact).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

const API: &str = "https://api.modrinth.com/v2";
const MAX_JSON: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub project_type: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub downloads: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub total_hits: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModProject {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub project_type: String,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub license: Option<License>,
}

/// SPDX id (`MIT`, `LGPL-3.0-only`), `LicenseRef-All-Rights-Reserved`, or a custom `LicenseRef-…`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct License {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    pub version_number: String,
    /// `release` | `beta` | `alpha`
    pub version_type: String,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// Where the version runs (`client_only`, `server_only`, `unknown`, …); plugins say `unknown`
    #[serde(default)]
    pub environment: Option<String>,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    pub files: Vec<VersionFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dependency {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub version_id: Option<String>,
    /// `required` | `optional` | `incompatible` | `embedded`
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionFile {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    pub size: u64,
    pub hashes: FileHashes,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileHashes {
    pub sha512: String,
    #[serde(default)]
    pub sha1: String,
}

impl Version {
    /// The file to install: the primary one, else the first
    pub fn main_file(&self) -> Option<&VersionFile> {
        self.files.iter().find(|f| f.primary).or_else(|| self.files.first())
    }
}

/// Search filter by what the admin is looking for
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Mod,
    Plugin,
    Resourcepack,
    Shader,
}

pub struct Client {
    agent: ureq::Agent,
    base: String,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(API)
    }
}

impl Client {
    pub fn new(base: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(base.starts_with("https://"))
            .max_redirects(3)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(concat!(
                "Doteuu-Graphics/Dot-Publisher/",
                env!("CARGO_PKG_VERSION"),
                " (+https://doteuu.com)"
            ))
            .build()
            .into();
        Self {
            agent,
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    fn get<T: for<'de> Deserialize<'de>>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        let mut request = self.agent.get(format!("{}{path}", self.base));
        for (k, v) in query {
            request = request.query(*k, v);
        }
        let mut response = request.call().map_err(|e| match e {
            ureq::Error::StatusCode(404) => Error::NotFound(format!("Modrinth {path}")),
            other => Error::Network(format!("Modrinth: {other}")),
        })?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_JSON)
            .read_to_vec()
            .map_err(|e| Error::Network(format!("Modrinth: {e}")))?;
        serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("Modrinth sent an unexpected answer ({e})")))
    }

    /// Projects for `game_version`; mods are filtered by the client loader
    pub fn search(
        &self,
        query: &str,
        kind: Kind,
        game_version: &str,
        loader: Option<&str>,
        offset: u32,
    ) -> Result<SearchResult> {
        let mut facets = vec![vec![format!("versions:{game_version}")]];
        match kind {
            Kind::Mod => {
                facets.push(vec!["project_type:mod".into()]);
                if let Some(l) = loader {
                    facets.push(vec![format!("categories:{l}")]);
                }
            }
            Kind::Plugin => facets.push(vec!["project_type:plugin".into()]),
            Kind::Resourcepack => facets.push(vec!["project_type:resourcepack".into()]),
            Kind::Shader => facets.push(vec!["project_type:shader".into()]),
        }
        let facets = serde_json::to_string(&facets).expect("facets serialize");
        self.get(
            "/search",
            &[
                ("query", query.to_owned()),
                ("facets", facets),
                ("limit", "20".into()),
                ("offset", offset.to_string()),
            ],
        )
    }

    pub fn project(&self, id_or_slug: &str) -> Result<ModProject> {
        check_ref(id_or_slug)?;
        self.get(&format!("/project/{id_or_slug}"), &[])
    }

    /// Versions for one game version, newest first (all loaders)
    pub fn versions(&self, project: &str, game_version: &str) -> Result<Vec<Version>> {
        check_ref(project)?;
        let games = serde_json::to_string(&[game_version]).expect("serialize");
        self.get(&format!("/project/{project}/version"), &[("game_versions", games)])
    }

    pub fn version(&self, id: &str) -> Result<Version> {
        check_ref(id)?;
        self.get(&format!("/version/{id}"), &[])
    }
}

/// Ids and slugs go into the URL path
fn check_ref(s: &str) -> Result<()> {
    let ok = !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(format!("not a Modrinth id: {s:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_odd_ids() {
        assert!(check_ref("AANobbMI").is_ok());
        assert!(check_ref("simple-voice-chat").is_ok());
        assert!(check_ref("../x").is_err());
        assert!(check_ref("a/b").is_err());
    }

    #[test]
    fn reads_a_version() {
        let v: Version = serde_json::from_str(
            r#"{"id":"x9jLR94Q","project_id":"9eGKb6K1","version_number":"fabric-2.6.27+26.3","version_type":"beta",
            "loaders":["fabric"],"environment":"client_or_server_prefers_both","dependencies":[{"project_id":"Vebnzrzj","dependency_type":"optional"}],
            "files":[{"url":"https://cdn.modrinth.com/a.jar","filename":"a.jar","primary":true,"size":5,"hashes":{"sha1":"aa","sha512":"bb"}}]}"#,
        )
        .unwrap();
        assert_eq!(v.main_file().unwrap().filename, "a.jar");
        assert_eq!(v.environment.as_deref(), Some("client_or_server_prefers_both"));
    }
}
