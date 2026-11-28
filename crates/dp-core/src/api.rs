//! One entry point for the UI: `call(method, params) -> result`.
//!
//! The desktop app forwards Tauri `invoke("rpc", …)` here; `dp-dev` forwards `POST /rpc` here so
//! the same web UI runs in a normal browser while developing. Calls block (network, disk):
//! callers run them off the UI thread.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::classify::{self, loaders_for};
use crate::error::{Error, Result, invalid};
use crate::export::{self, PublishError};
use crate::modrinth::{self, Kind};
use crate::project::{CLIENT, Item, ItemSource, NewProject, Placement, Project, SyncPolicy};
use crate::store::Store;

pub struct Ctx {
    pub store: Store,
    pub modrinth: modrinth::Client,
}

impl Ctx {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            modrinth: modrinth::Client::default(),
        }
    }
}

/// Error as the UI sees it
pub fn error_json(e: &Error) -> Value {
    let kind = match e {
        Error::Invalid(_) => "invalid",
        Error::NotFound(_) => "notFound",
        Error::Network(_) => "network",
        Error::Io { .. } => "io",
    };
    json!({ "kind": kind, "message": e.to_string() })
}

fn params<T: DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| invalid(format!("bad request: {e}")))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ById {
    project_id: String,
}

pub fn call(ctx: &Ctx, method: &str, p: Value) -> std::result::Result<Value, Value> {
    match method {
        // publish returns its problems as data, not as an error
        "publish.run" => {
            let q: ById = params(p).map_err(|e| error_json(&e))?;
            let project = ctx.store.load(&q.project_id).map_err(|e| error_json(&e))?;
            let dir = ctx.store.project_dir(&project.id).map_err(|e| error_json(&e))?;
            match export::publish(&project, &dir) {
                Ok(r) => Ok(json!({ "ok": true, "published": r })),
                Err(PublishError::Problems(list)) => Ok(json!({ "ok": false, "problems": list })),
                Err(PublishError::Failed(e)) => Err(error_json(&e)),
            }
        }
        _ => dispatch(ctx, method, p).map_err(|e| error_json(&e)),
    }
}

fn dispatch(ctx: &Ctx, method: &str, p: Value) -> Result<Value> {
    let store = &ctx.store;
    match method {
        "app.info" => {
            Ok(json!({ "version": env!("CARGO_PKG_VERSION"), "dataDir": store.root().display().to_string() }))
        }
        "loader.latest" => {
            #[derive(Deserialize)]
            struct Q {
                #[serde(rename = "type")]
                kind: String,
                minecraft: String,
            }
            let q: Q = params(p)?;
            match q.kind.as_str() {
                "fabric" => Ok(json!(crate::loader::fabric_latest(&q.minecraft)?)),
                other => Err(invalid(format!("{other}: enter the loader version yourself"))),
            }
        }
        "projects.list" => Ok(to(&store.list())),
        "projects.create" => {
            let new: NewProject = params(p)?;
            let project = Project::create(new)?;
            store.create(&project)?;
            Ok(to(&project))
        }
        "projects.get" => {
            let q: ById = params(p)?;
            Ok(to(&store.load(&q.project_id)?))
        }
        "projects.save" => {
            #[derive(Deserialize)]
            struct Q {
                project: Project,
            }
            let q: Q = params(p)?;
            store.load(&q.project.id)?; // must exist: ids are not renamed by saving
            store.save(&q.project)?;
            Ok(to(&q.project))
        }
        "modrinth.search" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                query: String,
                kind: Kind,
                #[serde(default)]
                offset: u32,
            }
            let q: Q = params(p)?;
            let project = store.load(&q.project_id)?;
            let loader = project.loader.as_ref().map(|l| l.kind.as_str());
            Ok(to(&ctx.modrinth.search(
                &q.query,
                q.kind,
                &project.minecraft,
                loader,
                q.offset,
            )?))
        }
        "modrinth.versions" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                modrinth_id: String,
                target: String,
            }
            let q: Q = params(p)?;
            let project = store.load(&q.project_id)?;
            let versions = ctx.modrinth.versions(&q.modrinth_id, &project.minecraft)?;
            let item = project
                .items
                .iter()
                .find(|i| matches!(&i.source, ItemSource::Modrinth { project_id, .. } if *project_id == q.modrinth_id));
            let is_pack = item.is_some_and(|i| matches!(&i.source, ItemSource::Modrinth { project_type, .. } if project_type == "resourcepack" || project_type == "shader"));
            let loaders = if is_pack {
                Some(Vec::new())
            } else {
                loaders_for(&project, &q.target)
            };
            let Some(loaders) = loaders else {
                return Ok(json!([]));
            };
            let list: Vec<Value> = versions
                .iter()
                .filter(|v| loaders.is_empty() || v.loaders.iter().any(|l| loaders.contains(&l.as_str())))
                .filter_map(|v| {
                    let file = classify::remote_file(v)?;
                    Some(json!({
                        "id": v.id, "versionNumber": v.version_number, "versionType": v.version_type,
                        "loaders": v.loaders, "environment": v.environment, "datePublished": v.date_published, "file": file,
                    }))
                })
                .collect();
            Ok(json!(list))
        }
        "items.addModrinth" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                modrinth_id: String,
                #[serde(default = "yes")]
                with_dependencies: bool,
            }
            fn yes() -> bool {
                true
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            let mut added = Vec::new();
            let mut skipped = Vec::new();
            let mut queue = vec![(q.modrinth_id.clone(), true)];
            let mut seen = std::collections::HashSet::new();
            while let Some((id, first)) = queue.pop() {
                if !seen.insert(id.clone()) || seen.len() > 30 {
                    continue;
                }
                let mp = match ctx.modrinth.project(&id) {
                    Ok(mp) => mp,
                    Err(e) if first => return Err(e),
                    Err(e) => {
                        skipped.push(json!({ "name": id, "reason": e.to_string() }));
                        continue;
                    }
                };
                let item_id = format!("modrinth:{}", mp.id);
                if project.items.iter().any(|i| i.id == item_id) {
                    if first {
                        return Err(invalid(format!("{}은(는) 이미 들어 있어요.", mp.title)));
                    }
                    continue;
                }
                let versions = ctx.modrinth.versions(&mp.id, &project.minecraft)?;
                let plan = match classify::plan(&project, &mp, &versions) {
                    Ok(plan) => plan,
                    Err(e) if first => return Err(e),
                    Err(e) => {
                        skipped.push(json!({ "name": mp.title, "reason": e.to_string() }));
                        continue;
                    }
                };
                if let Some(g) = plan.new_group.clone() {
                    project.groups.push(g);
                }
                if q.with_dependencies {
                    queue.extend(plan.required.iter().map(|d| (d.clone(), false)));
                }
                added.push(json!({ "name": mp.title, "notes": plan.notes, "dependency": !first }));
                project.items.push(Item {
                    id: item_id,
                    name: mp.title.clone(),
                    source: ItemSource::Modrinth {
                        project_id: mp.id.clone(),
                        slug: mp.slug.clone(),
                        project_type: mp.project_type.clone(),
                        license: mp.license.as_ref().map(|l| l.id.clone()),
                    },
                    placements: plan.placements,
                    notes: plan.notes,
                });
            }
            store.save(&project)?;
            Ok(json!({ "project": project, "added": added, "skipped": skipped }))
        }
        "items.setVersion" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
                target: String,
                version_id: String,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            let v = ctx.modrinth.version(&q.version_id)?;
            let snapshot = project.clone();
            let item = project
                .items
                .iter_mut()
                .find(|i| i.id == q.item_id)
                .ok_or_else(|| Error::NotFound(q.item_id.clone()))?;
            let ItemSource::Modrinth {
                project_id,
                project_type,
                ..
            } = &item.source
            else {
                return Err(invalid("not a Modrinth item"));
            };
            if v.project_id != *project_id {
                return Err(invalid("that version belongs to another project"));
            }
            let fresh = classify::placement_for(&snapshot, project_type, &q.target, &v)
                .ok_or_else(|| invalid("that version has no file"))?;
            match item.placements.iter_mut().find(|pl| pl.target == q.target) {
                Some(pl) => {
                    // keep the admin's folder, sync and group; replace the file name
                    let folder = pl.path.rsplit_once('/').map(|(d, _)| d.to_owned());
                    pl.path = match (folder, &fresh.file) {
                        (Some(d), Some(f)) => format!("{d}/{}", f.filename),
                        _ => fresh.path.clone(),
                    };
                    pl.file = fresh.file;
                }
                None => item.placements.push(fresh),
            }
            store.save(&project)?;
            Ok(to(&project))
        }
        "items.addLocal" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                path: String,
                #[serde(default)]
                dest: Option<String>,
                #[serde(default)]
                target: Option<String>,
                #[serde(default)]
                sync: Option<SyncPolicy>,
            }
            let q: Q = params(p)?;
            crate::check::check_path(&q.path).map_err(invalid)?;
            let mut project = store.load(&q.project_id)?;
            let id = format!("local:{}", q.path);
            if project.items.iter().any(|i| i.id == id) {
                return Err(invalid(format!("files/{} is already in the project", q.path)));
            }
            let src = store
                .project_dir(&project.id)?
                .join(crate::store::FILES_DIR)
                .join(&q.path);
            if !src.exists() {
                return Err(Error::NotFound(format!("files/{}", q.path)));
            }
            let name = q.path.rsplit('/').next().unwrap_or(&q.path).to_owned();
            project.items.push(Item {
                id,
                name,
                source: ItemSource::Local { path: q.path.clone() },
                placements: vec![Placement {
                    target: q.target.unwrap_or_else(|| CLIENT.into()),
                    path: q.dest.unwrap_or(q.path),
                    sync: q.sync.unwrap_or_default(),
                    group: None,
                    file: None,
                }],
                notes: Vec::new(),
            });
            store.save(&project)?;
            Ok(to(&project))
        }
        "items.remove" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            let before = project.items.len();
            project.items.retain(|i| i.id != q.item_id);
            if project.items.len() == before {
                return Err(Error::NotFound(q.item_id));
            }
            store.save(&project)?;
            Ok(to(&project))
        }
        "files.list" => {
            let q: ById = params(p)?;
            let dir = store.project_dir(&q.project_id)?.join(crate::store::FILES_DIR);
            Ok(json!({ "dir": dir.display().to_string(), "entries": store.local_entries(&q.project_id)? }))
        }
        "l10n.overview" => {
            let q: ById = params(p)?;
            let project = store.load(&q.project_id)?;
            let dir = store.project_dir(&project.id)?;
            let mut list = Vec::new();
            for item in &project.items {
                let ItemSource::Modrinth { license, .. } = &item.source else {
                    continue;
                };
                for pl in &item.placements {
                    let Some(file) = &pl.file else { continue };
                    if !file.filename.to_ascii_lowercase().ends_with(".jar") {
                        continue;
                    }
                    let units: Vec<Value> = crate::l10n::units(&dir, &item.id, &pl.target)?
                        .iter()
                        .map(|u| json!({ "entry": u.entry, "mode": u.mode, "out": u.out, "translated": u.strings.len() }))
                        .collect();
                    list.push(json!({
                        "itemId": item.id, "name": item.name, "target": pl.target, "version": file.version_number,
                        "license": license, "patchAllowed": crate::l10n::license_allows_patch(license.as_deref()), "units": units,
                    }));
                }
            }
            Ok(json!(list))
        }
        "l10n.scan" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
                target: String,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            let dir = store.project_dir(&project.id)?;
            // the license decides whether a patched copy may be published
            let missing = project
                .items
                .iter_mut()
                .find(|i| i.id == q.item_id)
                .and_then(|i| match &mut i.source {
                    ItemSource::Modrinth {
                        project_id, license, ..
                    } if license.is_none() => Some((project_id.clone(), license)),
                    _ => None,
                });
            if let Some((id, slot)) = missing
                && let Ok(mp) = ctx.modrinth.project(&id)
            {
                *slot = Some(mp.license.map_or_else(|| "unknown".to_owned(), |l| l.id));
                store.save(&project)?;
            }
            let (item, placement) = crate::l10n::find(&project, &q.item_id, &q.target)?;
            let file = placement.file.as_ref().ok_or_else(|| invalid("no file chosen"))?;
            let jar = crate::l10n::original(&dir, file)?;
            let info = crate::l10n::scan(&jar)?;
            let license = match &item.source {
                ItemSource::Modrinth { license, .. } => license.clone(),
                ItemSource::Local { .. } => None,
            };
            Ok(json!({
                "info": info, "license": license,
                "patchAllowed": crate::l10n::license_allows_patch(license.as_deref()),
                "units": crate::l10n::units(&dir, &q.item_id, &q.target)?,
            }))
        }
        "l10n.open" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
                target: String,
                entry: String,
            }
            let q: Q = params(p)?;
            let project = store.load(&q.project_id)?;
            let dir = store.project_dir(&project.id)?;
            let (rows, unit) = crate::l10n::editor(&project, &dir, &q.item_id, &q.target, &q.entry)?;
            Ok(json!({ "rows": rows, "unit": unit }))
        }
        "l10n.save" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
                target: String,
                unit: crate::l10n::Unit,
            }
            let q: Q = params(p)?;
            let project = store.load(&q.project_id)?;
            let dir = store.project_dir(&project.id)?;
            Ok(to(&crate::l10n::save(&project, &dir, &q.item_id, &q.target, q.unit)?))
        }
        "l10n.remove" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
                target: String,
                entry: String,
            }
            let q: Q = params(p)?;
            let dir = store.project_dir(&q.project_id)?;
            crate::l10n::remove(&dir, &q.item_id, &q.target, &q.entry)?;
            Ok(json!(true))
        }
        "publish.check" => {
            let q: ById = params(p)?;
            let project = store.load(&q.project_id)?;
            let dir = store.project_dir(&project.id)?;
            Ok(
                json!({ "problems": export::check(&project, &dir), "publishDir": export::publish_dir(&project, &dir).display().to_string() }),
            )
        }
        other => Err(invalid(format!("unknown method {other}"))),
    }
}

fn to<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_lists_and_saves_projects() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        let new = json!({
            "id": "dot-network", "name": "도트 네트워크", "minecraft": "26.3",
            "loader": { "type": "fabric", "version": "0.20.1" },
            "address": { "host": "play.example.com" },
            "layout": { "kind": "network", "proxyVersion": "3.4.0", "backends": [
                { "id": "lobby", "name": "로비", "software": { "name": "paper", "version": "26.3" } }
            ] }
        });
        let created = call(&ctx, "projects.create", new.clone()).unwrap();
        assert_eq!(created["targets"].as_array().unwrap().len(), 2);
        assert!(call(&ctx, "projects.create", new).is_err());
        let list = call(&ctx, "projects.list", json!({})).unwrap();
        assert_eq!(list[0]["servers"], 2);
        let mut project = created.clone();
        project["name"] = json!("새 이름");
        call(&ctx, "projects.save", json!({ "project": project })).unwrap();
        assert_eq!(
            call(&ctx, "projects.get", json!({ "projectId": "dot-network" })).unwrap()["name"],
            "새 이름"
        );
        let err = call(&ctx, "projects.get", json!({ "projectId": "../x" })).unwrap_err();
        assert_eq!(err["kind"], "invalid");
        // empty project publishes: client manifest with no files, network targets
        let r = call(&ctx, "publish.run", json!({ "projectId": "dot-network" })).unwrap();
        assert_eq!(r["ok"], true, "{r}");
    }
}
