//! Official Dot mods and plugins ("도트 모드"): the public list `index.json` of
//! Doteuu-Graphics/Dot_Plugins, whose files are release assets of that repository.
//!
//! One mod has a file per loader or server kind. Adding it puts every file where the project can
//! use it; manifests point at the original release files with their hashes.

use std::cmp::Ordering;
use std::time::Duration;

use serde::Deserialize;

use crate::error::{Error, Result, invalid};
use crate::jar::{JarInfo, Kind, Side};
use crate::project::{FileDependency, Item, ItemSource, Placement, Project, RemoteFile};

pub const PAGE: &str = "https://github.com/Doteuu-Graphics/Dot_Plugins";
const INDEX: &str = "https://raw.githubusercontent.com/Doteuu-Graphics/Dot_Plugins/main/index.json";
/// The only place files may come from, whatever the list says
const FILES: &str = "https://github.com/Doteuu-Graphics/Dot_Plugins/releases/download/";
const SCHEMA: u32 = 1;
const MAX_INDEX: u64 = 4 * 1024 * 1024;
const MAX_FILE: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    schema_version: u32,
    #[serde(default)]
    pub mods: Vec<DotMod>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DotMod {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub name_ko: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub versions: Vec<DotVersion>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DotVersion {
    pub version: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    files: Vec<DotFile>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DotFile {
    /// `fabric`, `quilt`, `neoforge`, `forge`, `paper` or `velocity`; others are left out
    kind: String,
    #[serde(default)]
    side: Option<String>,
    name: String,
    url: String,
    size: u64,
    sha512: String,
    /// Modrinth projects it needs
    #[serde(default)]
    requires: Vec<String>,
}

impl DotMod {
    pub fn title(&self) -> &str {
        self.name_ko.as_deref().filter(|n| !n.trim().is_empty()).unwrap_or(&self.name)
    }

    /// The newest version for a game version
    pub fn newest(&self, minecraft: &str) -> Option<&DotVersion> {
        self.versions.iter().filter(|v| v.game_versions.iter().any(|g| g == minecraft)).max_by(|a, b| order(&a.version, &b.version))
    }
}

/// `1.10.0` is newer than `1.9.0`; `1.0.0-beta` is older than `1.0.0`
fn order(a: &str, b: &str) -> Ordering {
    let split = |v: &str| {
        let v = v.split('+').next().unwrap_or(v);
        let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p.to_owned())));
        (core.split('.').map(|n| n.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>(), pre)
    };
    let ((a, a_pre), (b, b_pre)) = (split(a), split(b));
    a.cmp(&b).then_with(|| match (a_pre, b_pre) {
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (x, y) => x.cmp(&y),
    })
}

pub fn parse(bytes: &[u8]) -> Result<Index> {
    let index: Index = serde_json::from_slice(bytes).map_err(|e| Error::Network(format!("Dot Plugins index.json: {e}")))?;
    if index.schema_version != SCHEMA {
        return Err(invalid("도트 모드 목록이 더 새로운 형식이에요. 퍼블리셔를 업데이트해 주세요."));
    }
    Ok(index)
}

pub fn fetch() -> Result<Index> {
    let fail = |e: ureq::Error| Error::Network(format!("Dot Plugins: {e}"));
    let mut response = crate::l10n::agent()
        .get(INDEX)
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .call()
        .map_err(fail)?;
    parse(&response.body_mut().with_config().limit(MAX_INDEX).read_to_vec().map_err(fail)?)
}

fn check_file(f: &DotFile) -> Result<()> {
    crate::jar::check_file_name(&f.name)?;
    let bad = |what: &str| Err(invalid(format!("{}: {what}", f.name)));
    if !f.url.starts_with(FILES) || f.url.contains("..") || f.url.contains(['?', '#', '\\']) {
        return bad("도트 모드 저장소의 릴리스 파일이 아니에요");
    }
    if f.size == 0 || f.size > MAX_FILE {
        return bad("파일 크기가 맞지 않아요");
    }
    if f.sha512.len() != 128 || !f.sha512.bytes().all(|b| b.is_ascii_hexdigit()) {
        return bad("파일 확인값이 맞지 않아요");
    }
    Ok(())
}

/// Where the files of a version go in this project: each where the jar itself would
pub fn placements(project: &Project, m: &DotMod, v: &DotVersion) -> Result<Vec<Placement>> {
    let mut out: Vec<Placement> = Vec::new();
    for f in &v.files {
        let side = match f.side.as_deref() {
            Some("client") => Side::Client,
            Some("server") => Side::Server,
            _ => Side::Both,
        };
        let kind = match f.kind.as_str() {
            "fabric" => Kind::Mod { loader: "fabric", side },
            "quilt" => Kind::Mod { loader: "quilt", side },
            "neoforge" => Kind::Mod { loader: "neoforge", side },
            "forge" => Kind::Mod { loader: "forge", side },
            "paper" => Kind::PaperPlugin,
            "velocity" => Kind::VelocityPlugin,
            _ => continue, // a kind this program does not know yet
        };
        check_file(f)?;
        let info = JarInfo { id: None, name: m.title().to_owned(), version: None, kinds: vec![kind] };
        // not for this project's loader or servers
        let Ok((list, _)) = crate::jar::placements(project, &info, &f.name) else { continue };
        for mut p in list {
            if out.iter().any(|o| o.target == p.target) {
                continue;
            }
            p.file = Some(RemoteFile {
                version_id: format!("{}@{}", m.id, v.version),
                version_number: v.version.clone(),
                loaders: vec![f.kind.clone()],
                url: f.url.clone(),
                filename: f.name.clone(),
                size: f.size,
                sha512: f.sha512.to_ascii_lowercase(),
                sha1: String::new(),
                game_versions: v.game_versions.clone(),
                version_type: "release".into(),
                dependencies: f
                    .requires
                    .iter()
                    .map(|id| FileDependency { project_id: Some(id.clone()), version_id: None, kind: "required".into() })
                    .collect(),
            });
            out.push(p);
        }
    }
    Ok(out)
}

/// The item of a Dot mod in the project
pub fn item<'a>(project: &'a Project, id: &str) -> Option<&'a Item> {
    project.items.iter().find(|i| matches!(&i.source, ItemSource::Dot { mod_id, .. } if mod_id == id))
}

/// Puts the newest fitting version in, or changes the one there to it. What the admin chose stays:
/// the optional group, and places the mod was taken out of. Returns the Modrinth projects it needs.
pub fn put(project: &mut Project, index: &Index, id: &str) -> Result<Vec<String>> {
    let m = index.mods.iter().find(|m| m.id == id).ok_or_else(|| Error::NotFound(id.to_owned()))?;
    if m.id.is_empty() || m.id.len() > 64 || !m.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err(invalid(format!("bad mod id: {:?}", m.id)));
    }
    let v = m
        .newest(&project.minecraft)
        .ok_or_else(|| invalid(format!("{}: 게임 {}에 맞는 판이 없어요.", m.title(), project.minecraft)))?;
    let mut list = placements(project, m, v)?;
    let before = project.items.iter().position(|i| matches!(&i.source, ItemSource::Dot { mod_id, .. } if mod_id == id));
    if let Some(at) = before {
        let old = &project.items[at].placements;
        list.retain(|p| old.iter().any(|o| o.target == p.target));
        for p in &mut list {
            if let Some(o) = old.iter().find(|o| o.target == p.target) {
                p.group = o.group.clone();
                p.sync = o.sync;
            }
        }
    }
    if list.is_empty() {
        return Err(invalid(format!("{}: 이 서버에는 넣을 곳이 없어요(모드 로더·서버 종류를 확인하세요).", m.title())));
    }
    let mut needs: Vec<String> = list.iter().filter_map(|p| p.file.as_ref()).flat_map(|f| &f.dependencies).filter_map(|d| d.project_id.clone()).collect();
    needs.sort();
    needs.dedup();
    let fresh = Item {
        id: format!("dot:{id}"),
        name: m.title().to_owned(),
        source: ItemSource::Dot { mod_id: id.to_owned(), license: m.license.clone() },
        placements: list,
        notes: Vec::new(),
        private: false,
        based_on: None,
    };
    match before {
        Some(at) => project.items[at] = fresh,
        None => project.items.push(fresh),
    }
    Ok(needs)
}

/// Dot mods with a newer version: item, target, the version there, the new version
pub fn updates<'a>(project: &'a Project, index: &'a Index) -> Vec<(&'a Item, &'a Placement, &'a str, &'a DotVersion)> {
    let mut out = Vec::new();
    for item in &project.items {
        let ItemSource::Dot { mod_id, .. } = &item.source else { continue };
        let Some(v) = index.mods.iter().find(|m| m.id == *mod_id).and_then(|m| m.newest(&project.minecraft)) else { continue };
        for p in &item.placements {
            if let Some(f) = &p.file
                && order(&v.version, &f.version_number) == Ordering::Greater
            {
                out.push((item, p, f.version_number.as_str(), v));
            }
        }
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::project::CLIENT;
    use serde_json::json;

    pub fn index(versions: &[&str]) -> Index {
        let file = |kind: &str, v: &str| {
            json!({ "kind": kind, "side": if kind == "fabric" || kind == "neoforge" { "both" } else { "server" },
                "name": format!("dot-chat-{kind}-{v}+26.3.jar"), "url": format!("{FILES}dot-chat-v{v}/dot-chat-{kind}-{v}+26.3.jar"),
                "size": 10, "sha256": "0".repeat(64), "sha512": "a".repeat(128), "requires": if kind == "fabric" { vec!["P7dR8mSH"] } else { vec![] } })
        };
        let files = |v: &str| ["fabric", "neoforge", "paper", "velocity", "later"].map(|k| file(k, v));
        let list: Vec<_> = versions.iter().map(|v| json!({ "version": v, "gameVersions": ["26.3"], "files": files(v) })).collect();
        parse(json!({ "schemaVersion": 1, "mods": [{ "id": "dot-chat", "name": "Dot Chat", "nameKo": "도트 챗", "license": "LGPL-3.0-only", "versions": list }] }).to_string().as_bytes()).unwrap()
    }

    #[test]
    fn every_file_goes_where_it_runs_and_updates_keep_choices() {
        let mut p = crate::classify::tests::network();
        let one = index(&["0.9.0"]);
        assert_eq!(put(&mut p, &one, "dot-chat").unwrap(), ["P7dR8mSH"]);
        let at = |p: &Project, t: &str| item(p, "dot-chat").unwrap().placements.iter().find(|x| x.target == t).map(|x| x.path.clone());
        assert_eq!(at(&p, CLIENT).as_deref(), Some("mods/dot-chat-fabric-0.9.0+26.3.jar"));
        assert_eq!(at(&p, "lobby").as_deref(), Some("plugins/dot-chat-paper-0.9.0+26.3.jar"));
        let proxy = p.proxy().unwrap().id.clone();
        assert_eq!(at(&p, &proxy).as_deref(), Some("plugins/dot-chat-velocity-0.9.0+26.3.jar"));
        p.validate().unwrap();
        assert!(updates(&p, &one).is_empty());

        // taken out of one server: an update does not bring it back
        p.items[0].placements.retain(|x| x.target != "lobby");
        let newer = index(&["0.9.0", "0.10.0", "0.10.0-beta"]);
        assert_eq!(updates(&p, &newer).iter().map(|u| u.3.version.as_str()).collect::<std::collections::HashSet<_>>(), ["0.10.0"].into());
        put(&mut p, &newer, "dot-chat").unwrap();
        assert_eq!(p.items.len(), 1);
        assert!(at(&p, "lobby").is_none() && at(&p, CLIENT).unwrap().contains("0.10.0+"));

        // no version for this game
        p.minecraft = "1.20".into();
        assert!(put(&mut p, &newer, "dot-chat").is_err());
    }

    #[test]
    fn only_release_files_of_the_repository_are_taken() {
        let mut p = crate::classify::tests::network();
        for url in [
            "https://example.com/x.jar".to_owned(),
            format!("{FILES}../../../other/x.jar"),
            "http://github.com/Doteuu-Graphics/Dot_Plugins/releases/download/a/x.jar".to_owned(),
        ] {
            let mut bad = index(&["1.0.0"]);
            bad.mods[0].versions[0].files[0].url = url;
            assert!(put(&mut p, &bad, "dot-chat").is_err());
        }
        assert!(p.items.is_empty());
        assert!(parse(br#"{"schemaVersion":2,"mods":[]}"#).is_err());
    }
}
