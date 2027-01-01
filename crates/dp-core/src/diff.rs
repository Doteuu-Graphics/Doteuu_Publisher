//! What a publish changes: for every server and every side (the client, each server program),
//! the files added, updated (`Sodium 0.6.0 → 0.6.1`) and removed, compared by path, hash and the
//! manifest's `meta` (Core MANIFEST_V1 §3.4, E-017). A mod whose file name carries its version
//! counts as an update when `origin.projectId` matches.
//!
//! The "before" side is the publish folder as it is: its `distribution.json` and the manifests it
//! points at (content-addressed, kept locally). A manifest that is not in the folder (published
//! from another PC) makes that side "unknown" rather than wrongly "all new".

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileInfo {
    pub hash: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub project: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Side {
    pub name: String,
    /// `None`: the manifest could not be read
    pub files: Option<BTreeMap<String, FileInfo>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServerSnap {
    pub name: String,
    pub sides: BTreeMap<String, Side>,
}

/// Server id → what it publishes
pub type Snapshot = BTreeMap<String, ServerSnap>;

/// The client side's id; a single server's own side is [`SERVER`], a network's are target ids
pub const CLIENT: &str = "client";
pub const SERVER: &str = "server";

pub fn files_of(manifest: &Value) -> BTreeMap<String, FileInfo> {
    let mut out = BTreeMap::new();
    for f in manifest["files"].as_array().into_iter().flatten() {
        let Some(path) = f["path"].as_str() else { continue };
        let hash = f["hashes"]["sha256"].as_str().or(f["hashes"]["sha512"].as_str()).unwrap_or_default();
        out.insert(
            path.to_owned(),
            FileInfo {
                hash: hash.to_owned(),
                name: f["meta"]["name"].as_str().map(str::to_owned),
                version: f["meta"]["version"].as_str().map(str::to_owned),
                project: f["origin"]["projectId"].as_str().map(str::to_owned),
            },
        );
    }
    out
}

/// The client's files, and its game memory as one more line: changing only that is a change too
pub fn client_of(manifest: &Value) -> BTreeMap<String, FileInfo> {
    let mut out = files_of(manifest);
    let gb = |key: &str, word: &str| {
        let mb = manifest["memory"][key].as_u64()?;
        Some(format!("{word} {}GB", (mb as f64 / 1024. * 10.).round() / 10.))
    };
    let parts: Vec<String> = [gb("minimumMb", "최소"), gb("recommendedMb", "권장")].into_iter().flatten().collect();
    if !parts.is_empty() {
        let text = parts.join("·");
        // `:` cannot be in a manifest path, so this never meets a file
        out.insert(":memory".into(), FileInfo { hash: text.clone(), name: Some("게임 메모리".into()), version: Some(text), project: None });
    }
    out
}

/// A manifest next to `distribution.json` (only plain names: `client-….json`)
fn read_local(out: &Path, reference: &Value) -> Option<Value> {
    let url = reference["url"].as_str()?;
    if url.contains('/') || url.contains('\\') || url.contains("..") || !url.ends_with(".json") {
        return None;
    }
    let bytes = std::fs::read(out.join(url)).ok()?;
    serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).ok()
}

fn default_channel(server: &Value) -> Option<&Value> {
    let channels = server["channels"].as_array()?;
    let want = server["defaultChannel"].as_str();
    channels.iter().find(|c| want.is_some_and(|w| c["id"] == w)).or_else(|| channels.first())
}

/// What the publish folder publishes now
pub fn snapshot(out: &Path) -> Snapshot {
    let mut snap = Snapshot::new();
    let Some(doc) = std::fs::read(out.join("distribution.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok())
    else {
        return snap;
    };
    for server in doc["servers"].as_array().into_iter().flatten() {
        let Some(id) = server["id"].as_str() else { continue };
        let mut s = ServerSnap { name: server["name"].as_str().unwrap_or(id).to_owned(), sides: BTreeMap::new() };
        if let Some(channel) = default_channel(server) {
            s.sides.insert(
                CLIENT.into(),
                Side { name: "클라이언트".into(), files: read_local(out, &channel["manifest"]).map(|m| client_of(&m)) },
            );
            if channel["serverManifest"].is_object() {
                s.sides.insert(
                    SERVER.into(),
                    Side { name: "서버".into(), files: read_local(out, &channel["serverManifest"]).map(|m| files_of(&m)) },
                );
            }
            for t in channel["targets"].as_array().into_iter().flatten() {
                let Some(tid) = t["id"].as_str() else { continue };
                s.sides.insert(
                    tid.to_owned(),
                    Side {
                        name: t["name"].as_str().unwrap_or(tid).to_owned(),
                        files: read_local(out, &t["serverManifest"]).map(|m| files_of(&m)),
                    },
                );
            }
        }
        snap.insert(id.to_owned(), s);
    }
    snap
}

/// Hashes of every stored file the published distribution uses, its manifests included
pub fn referenced_objects(out: &Path) -> BTreeSet<String> {
    referenced(out, "sha256")
}

/// Every address the published distribution names
pub fn referenced_urls(out: &Path) -> BTreeSet<String> {
    referenced(out, "url")
}

/// The manifests `distribution.json` names, as (name, sha256)
pub fn manifest_refs(doc: &Value) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for server in doc["servers"].as_array().into_iter().flatten() {
        for channel in server["channels"].as_array().into_iter().flatten() {
            let mut refs = vec![&channel["manifest"], &channel["serverManifest"]];
            refs.extend(channel["targets"].as_array().into_iter().flatten().map(|t| &t["serverManifest"]));
            found.extend(refs.into_iter().filter_map(|r| Some((r["url"].as_str()?.to_owned(), r["hashes"]["sha256"].as_str()?.to_owned()))));
        }
    }
    found
}

/// Manifests the published distribution names that are not in the folder: what is in use is then
/// not known, and nothing may be deleted
pub fn missing_manifests(out: &Path) -> usize {
    let doc = std::fs::read(out.join("distribution.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    manifest_refs(&doc.unwrap_or_default())
        .iter()
        .filter(|(url, _)| read_local(out, &serde_json::json!({ "url": url })).is_none())
        .count()
}

/// Values of `key` anywhere in `distribution.json` and the manifests it names
fn referenced(out: &Path, key: &str) -> BTreeSet<String> {
    fn walk(v: &Value, key: &str, found: &mut BTreeSet<String>) {
        match v {
            Value::Object(m) => {
                if let Some(Value::String(h)) = m.get(key) {
                    found.insert(h.clone());
                }
                m.values().for_each(|x| walk(x, key, found));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, key, found)),
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    let Some(doc) = std::fs::read(out.join("distribution.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return found;
    };
    walk(&doc, key, &mut found);
    for (url, _) in manifest_refs(&doc) {
        if let Some(m) = read_local(out, &serde_json::json!({ "url": url })) {
            walk(&m, key, &mut found);
        }
    }
    found
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// `added`, `updated` or `removed`
    pub kind: &'static str,
    pub side: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServerDiff {
    pub id: String,
    pub name: String,
    /// `new`, `changed`, `same`, `removed`, or `unknown` (nothing to compare with)
    pub status: &'static str,
    pub changes: Vec<Change>,
}

fn label(path: &str, f: &FileInfo) -> String {
    f.name.clone().unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_owned())
}

fn diff_side(side: &str, before: &BTreeMap<String, FileInfo>, after: &BTreeMap<String, FileInfo>) -> Vec<Change> {
    let mut out = Vec::new();
    let gone: Vec<&String> = before.keys().filter(|p| !after.contains_key(*p)).collect();
    let mut matched: HashSet<&String> = HashSet::new();
    for (path, f) in after {
        match before.get(path) {
            Some(old) if old.hash == f.hash => {}
            Some(old) => out.push(Change {
                kind: "updated",
                side: side.to_owned(),
                name: label(path, f),
                from: old.version.clone(),
                to: f.version.clone(),
            }),
            None => {
                let previous = f.project.as_ref().and_then(|id| {
                    gone.iter().find(|p| !matched.contains(*p) && before[**p].project.as_ref() == Some(id)).copied()
                });
                match previous {
                    Some(old_path) => {
                        matched.insert(old_path);
                        out.push(Change {
                            kind: "updated",
                            side: side.to_owned(),
                            name: label(path, f),
                            from: before[old_path].version.clone(),
                            to: f.version.clone(),
                        });
                    }
                    None => out.push(Change { kind: "added", side: side.to_owned(), name: label(path, f), from: None, to: f.version.clone() }),
                }
            }
        }
    }
    for path in gone {
        if !matched.contains(path) {
            let f = &before[path];
            out.push(Change { kind: "removed", side: side.to_owned(), name: label(path, f), from: f.version.clone(), to: None });
        }
    }
    out
}

pub fn diff(before: &Snapshot, after: &Snapshot) -> Vec<ServerDiff> {
    let mut out = Vec::new();
    for (id, s) in after {
        let Some(old) = before.get(id) else {
            out.push(ServerDiff { id: id.clone(), name: s.name.clone(), status: "new", changes: Vec::new() });
            continue;
        };
        let mut changes = Vec::new();
        let mut unknown = false;
        for (side_id, side) in &s.sides {
            match (old.sides.get(side_id).and_then(|x| x.files.as_ref()), side.files.as_ref()) {
                (Some(b), Some(a)) => changes.extend(diff_side(&side.name, b, a)),
                (None, Some(a)) if !old.sides.contains_key(side_id) => {
                    // a new side (a backend added to the network): everything on it is new
                    changes.extend(diff_side(&side.name, &BTreeMap::new(), a));
                }
                _ => unknown = true,
            }
        }
        let status = if unknown && changes.is_empty() {
            "unknown"
        } else if changes.is_empty() {
            "same"
        } else {
            "changed"
        };
        out.push(ServerDiff { id: id.clone(), name: s.name.clone(), status, changes });
    }
    for (id, s) in before {
        if !after.contains_key(id) {
            out.push(ServerDiff { id: id.clone(), name: s.name.clone(), status: "removed", changes: Vec::new() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(path: &str, hash: &str, name: &str, version: &str, project: &str) -> Value {
        json!({ "path": path, "hashes": { "sha256": hash }, "meta": { "name": name, "version": version }, "origin": { "provider": "modrinth", "projectId": project } })
    }

    fn snap(files: Vec<Value>) -> Snapshot {
        let side = Side { name: "클라이언트".into(), files: Some(files_of(&json!({ "files": files }))) };
        Snapshot::from([("lobby".to_owned(), ServerSnap { name: "로비".into(), sides: BTreeMap::from([(CLIENT.to_owned(), side)]) })])
    }

    #[test]
    fn tells_updates_additions_and_removals() {
        let before = snap(vec![
            file("mods/sodium-0.6.0.jar", "a", "Sodium", "0.6.0", "AANobbMI"),
            file("mods/old.jar", "b", "Old", "1", "old"),
            file("options.txt", "c", "options.txt", "1", ""),
        ]);
        let after = snap(vec![
            file("mods/sodium-0.6.1.jar", "d", "Sodium", "0.6.1", "AANobbMI"),
            file("mods/iris.jar", "e", "Iris", "1.8", "iris"),
            file("options.txt", "f", "options.txt", "2", ""),
        ]);
        let d = diff(&before, &after);
        assert_eq!(d[0].status, "changed");
        let has = |kind, name: &str, from: Option<&str>, to: Option<&str>| {
            d[0].changes.iter().any(|c| c.kind == kind && c.name == name && c.from.as_deref() == from && c.to.as_deref() == to)
        };
        assert!(has("updated", "Sodium", Some("0.6.0"), Some("0.6.1")));
        assert!(has("added", "Iris", None, Some("1.8")));
        assert!(has("removed", "Old", Some("1"), None));
        assert!(has("updated", "options.txt", Some("1"), Some("2")));
        assert_eq!(d[0].changes.len(), 4);
    }

    #[test]
    fn tells_a_change_of_the_game_memory() {
        let with = |memory: Value| {
            let side = Side { name: "클라이언트".into(), files: Some(client_of(&json!({ "files": [], "memory": memory }))) };
            Snapshot::from([("lobby".to_owned(), ServerSnap { name: "로비".into(), sides: BTreeMap::from([(CLIENT.to_owned(), side)]) })])
        };
        let (none, six, eight) = (with(Value::Null), with(json!({ "minimumMb": 6144 })), with(json!({ "minimumMb": 6144, "recommendedMb": 8192 })));
        assert_eq!(diff(&none, &none)[0].status, "same");
        let added = diff(&none, &six);
        assert_eq!((added[0].changes[0].kind, added[0].changes[0].name.as_str()), ("added", "게임 메모리"));
        let changed = diff(&six, &eight);
        assert_eq!(changed[0].changes[0].from.as_deref(), Some("최소 6GB"));
        assert_eq!(changed[0].changes[0].to.as_deref(), Some("최소 6GB·권장 8GB"));
    }

    #[test]
    fn same_new_removed_and_unknown_servers() {
        let a = snap(vec![file("mods/a.jar", "a", "A", "1", "a")]);
        assert_eq!(diff(&a, &a)[0].status, "same");
        assert_eq!(diff(&Snapshot::new(), &a)[0].status, "new");
        assert_eq!(diff(&a, &Snapshot::new())[0].status, "removed");
        // published from another PC: the old manifest is not here
        let mut unknown = a.clone();
        unknown.get_mut("lobby").unwrap().sides.get_mut(CLIENT).unwrap().files = None;
        assert_eq!(diff(&unknown, &a)[0].status, "unknown");
    }
}
