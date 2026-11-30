//! Modrinth API v2 (https://docs.modrinth.com/api/). Read-only, no key needed.
//!
//! Modrinth asks for a User-Agent that identifies the program; we send the product name and the
//! public site only (no personal contact).

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// What the browser screen asks for (Modrinth's own search filters and sorting)
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Browse {
    pub query: String,
    /// `mod`, `plugin`, `resourcepack`, `shader`, `datapack`
    pub project_type: String,
    pub categories: Vec<String>,
    pub loaders: Vec<String>,
    /// Empty: every game version
    pub versions: Vec<String>,
    /// `client` or `server`: must run there
    pub environment: Option<String>,
    pub open_source: bool,
    /// `relevance`, `downloads`, `follows`, `newest`, `updated`
    pub index: String,
    pub offset: u32,
    pub limit: u32,
}

impl Browse {
    /// Modrinth `facets`: lists are AND-ed, entries inside a list OR-ed
    pub fn facets(&self) -> String {
        let mut facets: Vec<Vec<String>> = Vec::new();
        if !self.project_type.is_empty() {
            facets.push(vec![format!("project_type:{}", self.project_type)]);
        }
        // every chosen category must match; of the chosen loaders, any
        for c in &self.categories {
            facets.push(vec![format!("categories:{c}")]);
        }
        if !self.loaders.is_empty() {
            facets.push(self.loaders.iter().map(|l| format!("categories:{l}")).collect());
        }
        if !self.versions.is_empty() {
            facets.push(self.versions.iter().map(|v| format!("versions:{v}")).collect());
        }
        match self.environment.as_deref() {
            Some("client") => facets.push(vec!["client_side:required".into(), "client_side:optional".into()]),
            Some("server") => facets.push(vec!["server_side:required".into(), "server_side:optional".into()]),
            _ => {}
        }
        if self.open_source {
            facets.push(vec!["open_source:true".into()]);
        }
        serde_json::to_string(&facets).expect("facets serialize")
    }
}

/// Modrinth allows 300 requests a minute per address; stay a little below
const RATE_LIMIT: usize = 280;

pub struct Client {
    agent: ureq::Agent,
    base: String,
    /// Times of recent requests (rate limit)
    recent: Mutex<VecDeque<Instant>>,
    /// Tag lists (`category`, `loader`, `game_version`), kept for a day
    tags: Mutex<HashMap<String, (Instant, Value)>>,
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
            recent: Mutex::new(VecDeque::new()),
            tags: Mutex::new(HashMap::new()),
        }
    }

    /// Waits when the last minute already used the request budget
    fn pace(&self) {
        let wait = {
            let mut recent = self.recent.lock().expect("rate lock");
            let now = Instant::now();
            while recent.front().is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(60)) {
                recent.pop_front();
            }
            let wait = if recent.len() >= RATE_LIMIT {
                recent.front().map(|t| Duration::from_secs(60).saturating_sub(now.saturating_duration_since(*t)))
            } else {
                None
            };
            recent.push_back(now + wait.unwrap_or_default());
            wait
        };
        if let Some(d) = wait {
            std::thread::sleep(d);
        }
    }

    fn get<T: for<'de> Deserialize<'de>>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        self.pace();
        let mut request = self.agent.get(format!("{}{path}", self.base));
        for (k, v) in query {
            request = request.query(*k, v);
        }
        let response = request.call().map_err(|e| match e {
            ureq::Error::StatusCode(404) => Error::NotFound(format!("Modrinth {path}")),
            other => Error::Network(format!("Modrinth: {other}")),
        })?;
        read_json(response)
    }

    fn post<T: for<'de> Deserialize<'de>>(&self, path: &str, body: &Value) -> Result<T> {
        self.pace();
        let response = self
            .agent
            .post(format!("{}{path}", self.base))
            .header("Content-Type", "application/json")
            .send(&serde_json::to_vec(body).expect("json body"))
            .map_err(|e| Error::Network(format!("Modrinth: {e}")))?;
        read_json(response)
    }

    /// Search as on the Modrinth site: filters, sorting and pages, results as Modrinth sends them
    pub fn browse(&self, b: &Browse) -> Result<Value> {
        let index = match b.index.as_str() {
            i @ ("relevance" | "downloads" | "follows" | "newest" | "updated") => i,
            _ => "relevance",
        };
        self.get(
            "/search",
            &[
                ("query", b.query.clone()),
                ("facets", b.facets()),
                ("index", index.to_owned()),
                ("limit", b.limit.clamp(1, 100).to_string()),
                ("offset", b.offset.to_string()),
            ],
        )
    }

    /// `category`, `loader` or `game_version` tag lists, fetched once a day
    pub fn tags(&self, kind: &str) -> Result<Value> {
        if !matches!(kind, "category" | "loader" | "game_version") {
            return Err(Error::Invalid(format!("unknown tag list {kind}")));
        }
        if let Some((at, v)) = self.tags.lock().expect("tags lock").get(kind)
            && at.elapsed() < Duration::from_secs(24 * 60 * 60)
        {
            return Ok(v.clone());
        }
        let v: Value = self.get(&format!("/tag/{kind}"), &[])?;
        self.tags.lock().expect("tags lock").insert(kind.to_owned(), (Instant::now(), v.clone()));
        Ok(v)
    }

    /// A project page as Modrinth sends it (body, gallery, links…)
    pub fn project_page(&self, id_or_slug: &str) -> Result<Value> {
        check_ref(id_or_slug)?;
        self.get(&format!("/project/{id_or_slug}"), &[])
    }

    /// Versions of a project with changelogs, optionally only for some loaders / game versions
    pub fn version_list(&self, project: &str, loaders: &[String], game_versions: &[String]) -> Result<Value> {
        check_ref(project)?;
        let mut q = Vec::new();
        if !loaders.is_empty() {
            q.push(("loaders", serde_json::to_string(loaders).expect("serialize")));
        }
        if !game_versions.is_empty() {
            q.push(("game_versions", serde_json::to_string(game_versions).expect("serialize")));
        }
        self.get(&format!("/project/{project}/version"), &q)
    }

    /// Several projects at once
    pub fn projects(&self, ids: &[String]) -> Result<Vec<ModProject>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        for id in ids {
            check_ref(id)?;
        }
        self.get("/projects", &[("ids", serde_json::to_string(ids).expect("serialize"))])
    }

    /// Several versions at once
    pub fn versions_by_id(&self, ids: &[String]) -> Result<Vec<Version>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        for id in ids {
            check_ref(id)?;
        }
        self.get("/versions", &[("ids", serde_json::to_string(ids).expect("serialize"))])
    }

    /// For each file (sha512), the newest version of its project for these loaders and game
    /// versions (a file with nothing newer maps to its own version or is left out)
    pub fn latest(&self, sha512: &[String], loaders: &[String], game_versions: &[String]) -> Result<HashMap<String, Version>> {
        if sha512.is_empty() {
            return Ok(HashMap::new());
        }
        let mut body = serde_json::json!({ "hashes": sha512, "algorithm": "sha512", "game_versions": game_versions });
        if !loaders.is_empty() {
            body["loaders"] = serde_json::json!(loaders);
        }
        self.post("/version_files/update", &body)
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

fn read_json<T: for<'de> Deserialize<'de>>(mut response: ureq::http::Response<ureq::Body>) -> Result<T> {
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_JSON)
        .read_to_vec()
        .map_err(|e| Error::Network(format!("Modrinth: {e}")))?;
    serde_json::from_slice(&bytes).map_err(|e| Error::Network(format!("Modrinth sent an unexpected answer ({e})")))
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
    fn browse_filters_become_facets() {
        let b = Browse {
            project_type: "mod".into(),
            categories: vec!["optimization".into()],
            loaders: vec!["fabric".into(), "quilt".into()],
            versions: vec!["26.3".into()],
            environment: Some("client".into()),
            open_source: true,
            ..Browse::default()
        };
        let f: Vec<Vec<String>> = serde_json::from_str(&b.facets()).unwrap();
        assert_eq!(f[0], vec!["project_type:mod"]);
        assert_eq!(f[1], vec!["categories:optimization"]);
        assert_eq!(f[2], vec!["categories:fabric", "categories:quilt"]);
        assert_eq!(f[3], vec!["versions:26.3"]);
        assert_eq!(f[4], vec!["client_side:required", "client_side:optional"]);
        assert_eq!(f[5], vec!["open_source:true"]);
    }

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
