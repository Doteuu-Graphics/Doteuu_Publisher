//! Where does a Modrinth project go? (PUBLISHER_PLAN §4)
//!
//! Order: loader family of each version → the version's `environment` → rules → ask the admin
//! (a note on the item). One item may use a different version per destination: Simple Voice
//! Chat ships `fabric` for the client, `bukkit/paper` for Paper servers, `velocity` for the proxy.

use serde::Serialize;

use crate::error::{Result, invalid};
use crate::modrinth::{ModProject, Version};
use crate::project::{CLIENT, FileDependency, Group, Placement, Project, RemoteFile, SoftwareName, SyncPolicy};

/// Loaders whose files run on Paper-family servers
pub const PAPER_LOADERS: &[&str] = &["paper", "purpur", "bukkit", "spigot"];
pub const PROXY_LOADERS: &[&str] = &["velocity"];
pub const SHADER_GROUP: &str = "shaders";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub placements: Vec<Placement>,
    pub notes: Vec<String>,
    /// Required dependencies of the chosen versions: (project id, pinned version id)
    pub required: Vec<(String, Option<String>)>,
    /// Optional dependencies (project ids): offered, not added
    pub optional: Vec<String>,
    /// Projects the chosen versions cannot run with
    pub incompatible: Vec<String>,
    /// A group the placements use that the project does not have yet
    pub new_group: Option<Group>,
}

/// What the `environment` says about one side
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Yes,
    No,
    /// Not clear: put it there and tell the admin to check
    Ask,
}

fn client_side(env: Option<&str>) -> Side {
    match env.unwrap_or("unknown") {
        "client_and_server"
        | "client_or_server_prefers_both"
        | "client_only"
        | "client_only_server_optional"
        | "server_only_client_optional" => Side::Yes,
        "server_only" | "dedicated_server_only" | "singleplayer_only" => Side::No,
        _ => Side::Ask,
    }
}

fn server_side(env: Option<&str>) -> Side {
    match env.unwrap_or("unknown") {
        "client_and_server"
        | "client_or_server_prefers_both"
        | "server_only"
        | "dedicated_server_only"
        | "server_only_client_optional" => Side::Yes,
        "client_only" | "client_only_server_optional" | "singleplayer_only" => Side::No,
        _ => Side::Ask,
    }
}

/// Newest release among `versions` that one of `loaders` can run; a beta/alpha only when no release
pub fn best<'a>(versions: &'a [Version], loaders: &[&str]) -> Option<&'a Version> {
    let mut fit: Vec<&Version> = versions
        .iter()
        .filter(|v| {
            v.main_file().is_some() && (loaders.is_empty() || v.loaders.iter().any(|l| loaders.contains(&l.as_str())))
        })
        .collect();
    fit.sort_by(|a, b| b.date_published.cmp(&a.date_published));
    fit.iter()
        .find(|v| v.version_type == "release")
        .or_else(|| fit.first())
        .copied()
}

/// Where an admin wants a mod, whatever Modrinth says about its sides
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// Players and every server that can run it
    Both,
    /// Servers only
    Server,
}

/// `planned` changed to go where `place` says. A mod is never left without a place.
pub fn placed(project: &Project, project_type: &str, versions: &[Version], planned: &[Placement], place: Place) -> Vec<Placement> {
    let mut out = planned.to_vec();
    for target in project.targets.iter().map(|t| t.id.as_str()).chain((place == Place::Both).then_some(CLIENT)) {
        if out.iter().any(|p| p.target == target) {
            continue;
        }
        if let Some(loaders) = loaders_for(project, target)
            && let Some(v) = best(versions, &loaders)
        {
            out.extend(placement_for(project, project_type, target, v));
        }
    }
    if place == Place::Server && out.iter().any(|p| p.target != CLIENT) {
        out.retain(|p| p.target != CLIENT);
    }
    out
}

pub fn remote_file(v: &Version) -> Option<RemoteFile> {
    let f = v.main_file()?;
    Some(RemoteFile {
        version_id: v.id.clone(),
        version_number: v.version_number.clone(),
        loaders: v.loaders.clone(),
        url: f.url.clone(),
        filename: f.filename.clone(),
        size: f.size,
        sha512: f.hashes.sha512.clone(),
        sha1: f.hashes.sha1.clone(),
        game_versions: v.game_versions.clone(),
        version_type: v.version_type.clone(),
        dependencies: v
            .dependencies
            .iter()
            .map(|d| FileDependency {
                project_id: d.project_id.clone(),
                version_id: d.version_id.clone(),
                kind: d.dependency_type.clone(),
            })
            .collect(),
    })
}

/// Loaders a destination can run, `None` when it takes nothing of this kind
pub fn loaders_for(project: &Project, target: &str) -> Option<Vec<&'static str>> {
    if target == CLIENT {
        return project.loader.as_ref().map(|l| vec![l.kind.as_str()]);
    }
    let t = project.target(target)?;
    match t.software.name {
        s if s.takes_paper_plugins() => Some(PAPER_LOADERS.to_vec()),
        SoftwareName::Velocity => Some(PROXY_LOADERS.to_vec()),
        s => s.mod_loader().map(|l| vec![l]),
    }
}

/// Folder a file of this project type goes to on a destination
fn folder(project_type: &str, project: &Project, target: &str) -> &'static str {
    match project_type {
        "resourcepack" => "resourcepacks",
        "shader" => "shaderpacks",
        _ if target == CLIENT => "mods",
        _ => match project.target(target).map(|t| t.software.name) {
            Some(s) if s.takes_mods() => "mods",
            _ => "plugins",
        },
    }
}

pub fn placement_for(project: &Project, project_type: &str, target: &str, v: &Version) -> Option<Placement> {
    let file = remote_file(v)?;
    Some(Placement {
        target: target.to_owned(),
        path: format!("{}/{}", folder(project_type, project, target), file.filename),
        sync: SyncPolicy::Enforce,
        group: None,
        file: Some(file),
    })
}

pub fn plan(project: &Project, modrinth: &ModProject, versions: &[Version]) -> Result<Plan> {
    let mut out = Plan {
        placements: Vec::new(),
        notes: Vec::new(),
        required: Vec::new(),
        optional: Vec::new(),
        incompatible: Vec::new(),
        new_group: None,
    };
    let mut chosen: Vec<&Version> = Vec::new();
    match modrinth.project_type.as_str() {
        "resourcepack" | "shader" => {
            let v = best(versions, &[])
                .ok_or_else(|| invalid(format!("{}: no version for {}", modrinth.title, project.minecraft)))?;
            let mut p = placement_for(project, &modrinth.project_type, CLIENT, v).expect("file checked in best");
            if modrinth.project_type == "shader" {
                p.group = Some(SHADER_GROUP.into());
                if !project.groups.iter().any(|g| g.id == SHADER_GROUP) {
                    out.new_group = Some(Group {
                        id: SHADER_GROUP.into(),
                        name: "쉐이더".into(),
                        description: "사양이 높은 PC에서만 켜세요.".into(),
                        default: false,
                    });
                }
                out.notes
                    .push("쉐이더는 Iris 같은 쉐이더 모드가 있어야 적용돼요.".into());
            }
            out.placements.push(p);
            chosen.push(v);
        }
        "modpack" => {
            return Err(invalid("모드팩은 아직 가져올 수 없어요. 모드를 하나씩 추가하세요."));
        }
        "mod" | "plugin" => {
            // client
            if let Some(loaders) = loaders_for(project, CLIENT)
                && let Some(v) = best(versions, &loaders)
            {
                match client_side(v.environment.as_deref()) {
                    Side::No => {}
                    side => {
                        out.placements
                            .push(placement_for(project, &modrinth.project_type, CLIENT, v).expect("file checked"));
                        chosen.push(v);
                        if side == Side::Ask {
                            out.notes.push(format!(
                                "클라이언트에 필요한지 Modrinth가 알려 주지 않아요({}). 확인하세요.",
                                env_name(v)
                            ));
                        } else if v.environment.as_deref() == Some("server_only_client_optional") {
                            out.notes
                                .push("클라이언트에는 선택 사항이에요. 선택 묶음으로 옮길 수 있어요.".into());
                        }
                    }
                }
            }
            // servers
            let mut server_wanted = false;
            for t in &project.targets {
                let Some(loaders) = loaders_for(project, &t.id) else {
                    continue;
                };
                let Some(v) = best(versions, &loaders) else {
                    continue;
                };
                // plugins say `unknown`: the loader already decided (PUBLISHER_PLAN §4.1)
                let is_plugin = v
                    .loaders
                    .iter()
                    .any(|l| PAPER_LOADERS.contains(&l.as_str()) || PROXY_LOADERS.contains(&l.as_str()));
                let side = if is_plugin {
                    Side::Yes
                } else {
                    server_side(v.environment.as_deref())
                };
                if side == Side::No {
                    continue;
                }
                if side == Side::Ask {
                    out.notes.push(format!(
                        "{}: 서버에 필요한지 Modrinth가 알려 주지 않아요({}). 확인하세요.",
                        t.name,
                        env_name(v)
                    ));
                }
                out.placements
                    .push(placement_for(project, &modrinth.project_type, &t.id, v).expect("file checked"));
                chosen.push(v);
                server_wanted = true;
            }
            let backends = project
                .targets
                .iter()
                .filter(|t| t.software.name.takes_paper_plugins())
                .count();
            if backends > 1
                && out
                    .placements
                    .iter()
                    .filter(|p| {
                        project
                            .target(&p.target)
                            .is_some_and(|t| t.software.name.takes_paper_plugins())
                    })
                    .count()
                    > 1
            {
                out.notes
                    .push("플러그인을 모든 백엔드 서버에 넣었어요. 필요 없는 서버에서는 빼세요.".into());
            }
            let needs_server = out
                .placements
                .iter()
                .filter(|p| p.target == CLIENT)
                .filter_map(|p| {
                    versions
                        .iter()
                        .find(|v| Some(&v.id) == p.file.as_ref().map(|f| &f.version_id))
                })
                .any(|v| v.environment.as_deref() == Some("client_and_server"));
            if needs_server && !server_wanted {
                out.notes.push("서버에도 있어야 하는 모드인데, 이 서버에 맞는 파일이 없어요. 서버용 짝 플러그인이 있는지 확인하세요.".into());
            }
            if out.placements.is_empty() {
                let loader = project.loader.as_ref().map(|l| l.kind.as_str()).unwrap_or("바닐라");
                return Err(invalid(format!(
                    "{}: 이 프로젝트에 맞는 버전이 없어요 (게임 {}, 클라이언트 {loader}, 서버 {}).",
                    modrinth.title,
                    project.minecraft,
                    project
                        .targets
                        .iter()
                        .map(|t| t.software.name.as_str())
                        .collect::<Vec<_>>()
                        .join("·")
                )));
            }
        }
        "datapack" => {
            return Err(invalid(
                "데이터팩은 아직 넣을 수 없어요. 월드 폴더는 서버 엔진이 관리해요 (MANIFEST_V1 §5.3).",
            ));
        }
        other => {
            return Err(invalid(format!("{}: unsupported project type {other}", modrinth.title)));
        }
    }
    for v in &chosen {
        if v.version_type != "release" {
            out.notes.push(format!(
                "{}: 정식(release) 버전이 없어 {} 버전을 골랐어요.",
                v.version_number, v.version_type
            ));
        }
        for d in &v.dependencies {
            let Some(id) = &d.project_id else { continue };
            if *id == modrinth.id {
                continue;
            }
            match d.dependency_type.as_str() {
                "required" if !out.required.iter().any(|(r, _)| r == id) => {
                    out.required.push((id.clone(), d.version_id.clone()));
                }
                "optional" if !out.optional.contains(id) => out.optional.push(id.clone()),
                "incompatible" if !out.incompatible.contains(id) => out.incompatible.push(id.clone()),
                _ => {}
            }
        }
    }
    out.notes.dedup();
    Ok(out)
}

fn env_name(v: &Version) -> &str {
    v.environment.as_deref().unwrap_or("unknown")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::modrinth::{Dependency, FileHashes, VersionFile};
    use crate::project::{Address, Layout, Loader, LoaderKind, NewBackend, NewProject, Software};

    pub fn network() -> Project {
        Project::create(NewProject {
            id: "dot-network".into(),
            name: "도트 네트워크".into(),
            minecraft: "26.3".into(),
            loader: Some(Loader {
                kind: LoaderKind::Fabric,
                version: "0.20.1".into(),
            }),
            address: Address {
                host: "play.example.com".into(),
                port: None,
            },
            bedrock: None,
            layout: Layout::Network {
                proxy_version: "3.4.0".into(),
                backends: ["lobby", "life"]
                    .iter()
                    .map(|id| NewBackend {
                        id: (*id).into(),
                        name: (*id).into(),
                        software: Software {
                            name: SoftwareName::Paper,
                            version: "26.3".into(),
                            build: None,
                        },
                    })
                    .collect(),
            },
        })
        .unwrap()
    }

    pub fn version(id: &str, loaders: &[&str], env: &str, kind: &str, date: &str) -> Version {
        Version {
            id: id.into(),
            project_id: "p".into(),
            name: id.into(),
            version_number: id.into(),
            version_type: kind.into(),
            loaders: loaders.iter().map(|s| (*s).into()).collect(),
            game_versions: vec!["26.3".into()],
            environment: Some(env.into()),
            date_published: date.into(),
            dependencies: Vec::new(),
            files: vec![VersionFile {
                url: format!("https://cdn.modrinth.com/data/p/versions/{id}/{id}.jar"),
                filename: format!("{id}.jar"),
                primary: true,
                size: 10,
                hashes: FileHashes {
                    sha512: "a".repeat(128),
                    sha1: "b".repeat(40),
                },
            }],
        }
    }

    fn modrinth(kind: &str) -> ModProject {
        ModProject {
            id: "p".into(),
            slug: "p".into(),
            title: "P".into(),
            description: String::new(),
            project_type: kind.into(),
            loaders: Vec::new(),
            icon_url: None,
            license: None,
        }
    }

    fn targets(plan: &Plan) -> Vec<(String, String)> {
        plan.placements
            .iter()
            .map(|p| (p.target.clone(), p.path.clone()))
            .collect()
    }

    #[test]
    fn an_admin_may_say_where_a_mod_goes() {
        let mut p = network();
        for t in &mut p.targets {
            if t.software.name == SoftwareName::Paper {
                t.software.name = SoftwareName::Fabric;
            }
        }
        let versions = [version("v", &["fabric"], "client_only_server_optional", "release", "2026-01-01")];
        let planned = vec![placement_for(&p, "mod", CLIENT, &versions[0]).unwrap()];
        let at = |place| {
            let mut t: Vec<_> = placed(&p, "mod", &versions, &planned, place).into_iter().map(|x| x.target).collect();
            t.sort();
            t
        };
        assert_eq!(at(Place::Both), ["client", "life", "lobby"]);
        assert_eq!(at(Place::Server), ["life", "lobby"]);
        // nothing a server could run: it stays with the players
        let paper = network();
        assert_eq!(placed(&paper, "mod", &versions, &planned, Place::Server).len(), 1);
    }

    #[test]
    fn voice_chat_gets_a_file_per_side() {
        let versions = vec![
            version(
                "fabric-2",
                &["fabric"],
                "client_or_server_prefers_both",
                "beta",
                "2026-10-28",
            ),
            version(
                "bukkit-2",
                &["bukkit", "paper", "purpur", "spigot", "folia"],
                "unknown",
                "beta",
                "2026-10-28",
            ),
            version("velocity-2", &["velocity"], "unknown", "beta", "2026-10-28"),
            version(
                "fabric-1",
                &["fabric"],
                "client_or_server_prefers_both",
                "beta",
                "2026-10-01",
            ),
        ];
        let plan = plan(&network(), &modrinth("mod"), &versions).unwrap();
        assert_eq!(
            targets(&plan),
            vec![
                ("client".into(), "mods/fabric-2.jar".into()),
                ("proxy".into(), "plugins/velocity-2.jar".into()),
                ("lobby".into(), "plugins/bukkit-2.jar".into()),
                ("life".into(), "plugins/bukkit-2.jar".into()),
            ]
        );
        assert!(plan.notes.iter().any(|n| n.contains("beta")));
    }

    #[test]
    fn client_only_mods_stay_on_the_client() {
        let plan = plan(
            &network(),
            &modrinth("mod"),
            &[version(
                "sodium",
                &["fabric", "quilt"],
                "client_only",
                "release",
                "2026-10-01",
            )],
        )
        .unwrap();
        assert_eq!(targets(&plan), vec![("client".into(), "mods/sodium.jar".into())]);
        assert!(plan.notes.is_empty());
    }

    #[test]
    fn server_only_fabric_mod_has_nowhere_to_go_on_a_paper_network() {
        let err = plan(
            &network(),
            &modrinth("mod"),
            &[version("lp", &["fabric"], "server_only", "release", "2026-10-01")],
        )
        .unwrap_err();
        assert!(err.to_string().contains("맞는 버전이 없어요"));
    }

    #[test]
    fn prefers_releases_and_collects_required_dependencies() {
        let mut old = version("r1", &["fabric"], "client_and_server", "release", "2026-09-01");
        old.dependencies.push(Dependency {
            project_id: Some("P7dR8mSH".into()),
            version_id: None,
            dependency_type: "required".into(),
        });
        old.dependencies.push(Dependency {
            project_id: Some("opt".into()),
            version_id: None,
            dependency_type: "optional".into(),
        });
        let new = version("b2", &["fabric"], "client_and_server", "beta", "2026-10-01");
        let plan = plan(&network(), &modrinth("mod"), &[new, old]).unwrap();
        assert_eq!(plan.placements[0].file.as_ref().unwrap().version_id, "r1");
        assert_eq!(plan.required, vec![("P7dR8mSH".to_string(), None)]);
        assert_eq!(plan.optional, vec!["opt".to_string()]);
        // client_and_server, but Paper servers cannot run it
        assert!(plan.notes.iter().any(|n| n.contains("짝 플러그인")));
    }

    #[test]
    fn shaders_go_to_an_optional_group() {
        let plan = plan(
            &network(),
            &modrinth("shader"),
            &[version(
                "bsl",
                &["iris", "optifine"],
                "client_only",
                "release",
                "2026-10-01",
            )],
        )
        .unwrap();
        assert_eq!(plan.placements[0].path, "shaderpacks/bsl.jar");
        assert_eq!(plan.placements[0].group.as_deref(), Some(SHADER_GROUP));
        assert!(plan.new_group.is_some());
    }
}
