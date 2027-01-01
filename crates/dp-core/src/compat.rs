//! Whole-project check: does every file fit the game version and the destination's loader, are
//! required dependencies there, do two items refuse to run together, do two files collide?
//!
//! Works offline from what each placement recorded when it was chosen ([`RemoteFile`]
//! `game_versions`, `loaders`, `dependencies`). Projects saved before these fields existed get
//! them filled once from Modrinth (`compat.check` in the API).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::classify::loaders_for;
use crate::project::{CLIENT, ItemSource, Project, RemoteFile};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Likely to stop the game or the server
    Error,
    /// Worth a look
    Warn,
}

/// One problem, with a one-click fix when there is an obvious one
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub level: Level,
    pub item_id: String,
    pub item_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub message: String,
    /// The other Modrinth project involved (a missing dependency, a conflicting mod)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Fix {
    /// Add a missing dependency (its own best version, or the pinned one)
    #[serde(rename_all = "camelCase")]
    AddDependency {
        project_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version_id: Option<String>,
    },
    /// Switch this placement to the newest version that fits
    #[serde(rename_all = "camelCase")]
    Compatible { item_id: String, target: String },
    /// Put a mod the modpack brings on the players' side and the server
    #[serde(rename_all = "camelCase")]
    PackBoth { project_id: String },
    /// Take the item out of the project
    #[serde(rename_all = "camelCase")]
    Remove { item_id: String },
}

/// Placements whose file has no recorded game versions (saved before the check existed)
pub fn needs_metadata(project: &Project) -> Vec<String> {
    let mut ids: Vec<String> = project
        .items
        .iter()
        .filter(|i| matches!(i.source, ItemSource::Modrinth { .. }))
        .flat_map(|i| &i.placements)
        .filter_map(|p| p.file.as_ref())
        .filter(|f| f.game_versions.is_empty())
        .map(|f| f.version_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Fills the recorded game versions, type and dependencies of files from fetched versions
pub fn fill_metadata(project: &mut Project, versions: &[crate::modrinth::Version]) -> bool {
    let mut changed = false;
    for item in &mut project.items {
        for pl in &mut item.placements {
            let Some(file) = pl.file.as_mut() else { continue };
            if !file.game_versions.is_empty() {
                continue;
            }
            if let Some(v) = versions.iter().find(|v| v.id == file.version_id)
                && let Some(fresh) = crate::classify::remote_file(v)
            {
                file.game_versions = fresh.game_versions;
                file.version_type = fresh.version_type;
                file.dependencies = fresh.dependencies;
                changed = true;
            }
        }
    }
    changed
}

fn loaders_fit(file: &RemoteFile, wanted: &[&str]) -> bool {
    wanted.is_empty() || file.loaders.is_empty() || file.loaders.iter().any(|l| wanted.contains(&l.as_str()))
}

pub fn check(project: &Project) -> Vec<Issue> {
    let mut out = Vec::new();
    // Modrinth project id → (item id, name, targets it is on)
    let mut present: HashMap<&str, (&str, &str, HashSet<&str>)> = HashMap::new();
    for item in &project.items {
        if let ItemSource::Modrinth { project_id, .. } = &item.source {
            present.insert(
                project_id.as_str(),
                (item.id.as_str(), item.name.as_str(), item.placements.iter().map(|p| p.target.as_str()).collect()),
            );
        }
    }
    // what the modpack brings counts as there too (the admin's own item of the same mod wins)
    let pack_servers = crate::modpack::server_targets(project);
    for p in project.modpack.iter().flat_map(|m| &m.provides) {
        let mut targets: HashSet<&str> = HashSet::new();
        if p.side.client() {
            targets.insert(CLIENT);
        }
        if p.side.server() {
            targets.extend(pack_servers.iter().map(String::as_str));
        }
        present.entry(p.project_id.as_str()).or_insert(("", p.name.as_str(), targets));
    }
    let target_name = |t: &str| {
        if t == CLIENT {
            "클라이언트".to_owned()
        } else {
            project.target(t).map(|x| x.name.clone()).unwrap_or_else(|| t.to_owned())
        }
    };
    // Mods of the pack against each other. A pack leaves a mod off the server when its page says
    // "client only"; one the server's mods still require stops the server from starting.
    if let Some(pack) = &project.modpack {
        for p in &pack.provides {
            let Some(needs) = pack.needs.as_ref().and_then(|n| n.get(&p.project_id)) else { continue };
            // replaced by the admin's own item, which is checked below
            if present.get(p.project_id.as_str()).is_some_and(|(item, ..)| !item.is_empty()) {
                continue;
            }
            let on = p.side.client().then_some(CLIENT).into_iter().chain(pack_servers.iter().map(String::as_str).filter(|_| p.side.server()));
            for target in on {
                for need in needs {
                    let issue = |level, message: String, fix: Option<Fix>| Issue {
                        level,
                        item_id: format!("pack:{}", p.project_id),
                        item_name: p.name.clone(),
                        target: Some(target.to_owned()),
                        message,
                        other: Some(need.clone()),
                        fix,
                    };
                    match present.get(need.as_str()) {
                        Some((_, _, targets)) if targets.contains(target) => {}
                        Some((item, name, _)) => out.push(issue(
                            if target == CLIENT { Level::Warn } else { Level::Error },
                            format!("필요한 {name}이(가) {}에는 없어요", target_name(target)),
                            item.is_empty().then(|| Fix::PackBoth { project_id: need.clone() }),
                        )),
                        // the pack may carry it under another name
                        None => out.push(issue(Level::Warn, "필요한 모드·플러그인이 빠졌어요".to_owned(), None)),
                    }
                }
            }
        }
    }
    let mut seen_paths: HashMap<(String, String), &str> = HashMap::new();
    for item in &project.items {
        let pack = matches!(&item.source, ItemSource::Modrinth { project_type, .. } if project_type == "resourcepack" || project_type == "shader");
        let own_id = match &item.source {
            ItemSource::Modrinth { project_id, .. } => Some(project_id.as_str()),
            ItemSource::Local { .. } | ItemSource::Dot { .. } => None,
        };
        for pl in &item.placements {
            let issue = |level, message: String, other: Option<String>, fix: Option<Fix>| Issue {
                level,
                item_id: item.id.clone(),
                item_name: item.name.clone(),
                target: Some(pl.target.clone()),
                message,
                other,
                fix,
            };
            // two files at one path on one destination
            let key = (pl.target.clone(), pl.path.to_lowercase());
            match seen_paths.get(&key) {
                Some(first) if *first != item.name => out.push(issue(
                    Level::Error,
                    format!("{}의 {}와(과) 같은 자리({})를 써요", target_name(&pl.target), first, pl.path),
                    None,
                    None,
                )),
                Some(_) => {}
                None => {
                    seen_paths.insert(key, &item.name);
                }
            }
            let Some(file) = &pl.file else { continue };
            let fix_version = Some(Fix::Compatible { item_id: item.id.clone(), target: pl.target.clone() });
            if !file.game_versions.is_empty() && !file.game_versions.contains(&project.minecraft) {
                out.push(issue(
                    Level::Error,
                    format!("{}은(는) 게임 {}을(를) 지원하지 않아요 ({}용)", file.version_number, project.minecraft, file.game_versions.join(", ")),
                    None,
                    fix_version.clone(),
                ));
            }
            if !pack
                && let Some(wanted) = loaders_for(project, &pl.target)
                && !loaders_fit(file, &wanted)
            {
                out.push(issue(
                    Level::Error,
                    format!("{}에서 돌지 않는 판이에요 ({})", target_name(&pl.target), file.loaders.join(", ")),
                    None,
                    fix_version.clone(),
                ));
            }
            if !file.version_type.is_empty() && file.version_type != "release" {
                out.push(issue(Level::Warn, format!("정식이 아닌 {} 판이에요", file.version_type), None, None));
            }
            for dep in &file.dependencies {
                let Some(dep_id) = dep.project_id.as_deref() else { continue };
                if Some(dep_id) == own_id {
                    continue;
                }
                match dep.kind.as_str() {
                    "required" => match present.get(dep_id) {
                        None => out.push(issue(
                            Level::Error,
                            "필요한 모드·플러그인이 빠졌어요".to_owned(),
                            Some(dep_id.to_owned()),
                            Some(Fix::AddDependency { project_id: dep_id.to_owned(), version_id: dep.version_id.clone() }),
                        )),
                        Some((item, name, targets)) if !targets.contains(pl.target.as_str()) => out.push(issue(
                            Level::Warn,
                            format!("필요한 {name}이(가) {}에는 없어요", target_name(&pl.target)),
                            Some(dep_id.to_owned()),
                            (item.is_empty() && (pl.target == CLIENT || pack_servers.contains(&pl.target)))
                                .then(|| Fix::PackBoth { project_id: dep_id.to_owned() }),
                        )),
                        Some(_) => {}
                    },
                    "incompatible" => {
                        if let Some((other_item, name, _)) = present.get(dep_id) {
                            out.push(issue(
                                Level::Error,
                                format!("{name}와(과) 함께 쓸 수 없어요"),
                                Some(dep_id.to_owned()),
                                // a file of the modpack is switched off in the pack's own list
                                (!other_item.is_empty()).then(|| Fix::Remove { item_id: (*other_item).to_owned() }),
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // one issue per item, message and other project (several targets often say the same)
    let mut seen = HashSet::new();
    out.retain(|i| seen.insert((i.item_id.clone(), i.message.clone(), i.other.clone(), i.fix.is_some())));
    out.sort_by(|a, b| a.level.cmp(&b.level).then(a.item_name.cmp(&b.item_name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::tests::network;
    use crate::project::{FileDependency, Item, Placement, SyncPolicy};

    fn item(project_id: &str, name: &str, target: &str, path: &str, file: RemoteFile) -> Item {
        Item {
            id: format!("modrinth:{project_id}"),
            name: name.into(),
            source: ItemSource::Modrinth { project_id: project_id.into(), slug: name.into(), project_type: "mod".into(), license: None },
            placements: vec![Placement { target: target.into(), path: path.into(), sync: SyncPolicy::Enforce, group: None, file: Some(file) }],
            notes: Vec::new(),
            private: false,
            based_on: None,
        }
    }

    fn file(game: &str, loaders: &[&str], deps: &[(&str, &str)]) -> RemoteFile {
        RemoteFile {
            version_id: "v".into(),
            version_number: "1.0".into(),
            loaders: loaders.iter().map(|s| (*s).into()).collect(),
            url: "https://cdn.modrinth.com/x.jar".into(),
            filename: "x.jar".into(),
            size: 1,
            sha512: "a".repeat(128),
            sha1: String::new(),
            game_versions: vec![game.into()],
            version_type: "release".into(),
            dependencies: deps
                .iter()
                .map(|(id, kind)| FileDependency { project_id: Some((*id).into()), version_id: None, kind: (*kind).into() })
                .collect(),
        }
    }

    #[test]
    fn finds_missing_dependencies_conflicts_and_wrong_versions() {
        let mut p = network();
        p.items.push(item("iris", "Iris", CLIENT, "mods/iris.jar", file("26.3", &["fabric"], &[("sodium", "required"), ("optifine", "incompatible")])));
        p.items.push(item("optifine", "OptiFine", CLIENT, "mods/optifine.jar", file("26.3", &["fabric"], &[])));
        p.items.push(item("old", "Old Mod", CLIENT, "mods/old.jar", file("1.21.4", &["fabric"], &[])));
        p.items.push(item("paperonly", "Paper Only", CLIENT, "mods/p.jar", file("26.3", &["paper"], &[])));
        let issues = check(&p);
        let has = |name: &str, fix: fn(&Fix) -> bool| issues.iter().any(|i| i.item_name == name && i.fix.as_ref().is_some_and(fix));
        assert!(has("Iris", |f| matches!(f, Fix::AddDependency { project_id, .. } if project_id == "sodium")));
        assert!(has("Iris", |f| matches!(f, Fix::Remove { item_id } if item_id == "modrinth:optifine")));
        assert!(has("Old Mod", |f| matches!(f, Fix::Compatible { .. })));
        assert!(has("Paper Only", |f| matches!(f, Fix::Compatible { .. })));
        // errors come first
        assert_eq!(issues[0].level, Level::Error);
    }

    #[test]
    fn dependency_present_elsewhere_is_only_a_warning() {
        let mut p = network();
        p.items.push(item("iris", "Iris", CLIENT, "mods/iris.jar", file("26.3", &["fabric"], &[("sodium", "required")])));
        p.items.push(item("sodium", "Sodium", "lobby", "plugins/sodium.jar", file("26.3", &["paper"], &[])));
        let issues = check(&p);
        let i = issues.iter().find(|i| i.item_name == "Iris").unwrap();
        assert_eq!(i.level, Level::Warn);
        assert!(i.message.contains("Sodium"));
    }

    #[test]
    fn a_pack_mod_the_server_needs_but_lacks_is_an_error() {
        use crate::modpack::{Provided, Side, tests::pack};
        let mut p = network();
        p.loader = Some(crate::project::Loader { kind: crate::project::LoaderKind::Fabric, version: "0.19.5".into() });
        let server = p.targets[1].id.clone();
        p.targets[1].software.name = crate::project::SoftwareName::Fabric;
        let mut pack = pack();
        let mod_ = |id: &str, name: &str, side| Provided { project_id: id.into(), name: name.into(), side };
        pack.provides = vec![mod_("furni", "Furniture", Side::Both), mod_("lib", "Library", Side::Client), mod_("hud", "HUD", Side::Client)];
        pack.needs = Some([("furni".to_owned(), vec!["lib".to_owned()]), ("hud".to_owned(), vec!["lib".to_owned()])].into());
        p.modpack = Some(pack);
        let issues = check(&p);
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!((issues[0].level, issues[0].target.as_deref()), (Level::Error, Some(server.as_str())));
        assert_eq!(issues[0].fix, Some(Fix::PackBoth { project_id: "lib".into() }));
        p.modpack.as_mut().unwrap().provides[1].side = Side::Both;
        assert!(check(&p).is_empty());
    }

    #[test]
    fn clean_project_has_no_issues() {
        let mut p = network();
        p.items.push(item("sodium", "Sodium", CLIENT, "mods/sodium.jar", file("26.3", &["fabric"], &[])));
        assert!(check(&p).is_empty());
    }
}
