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
use crate::github::{Endpoints, GitHub};
use crate::modrinth::{self, Kind};
use crate::project::{CLIENT, Item, ItemSource, NewProject, Placement, Project, SyncPolicy};
use crate::secrets::{OsSecrets, SecretStore};
use crate::store::Store;

/// GitHub App client id built in from `.env` (`DP_GITHUB_CLIENT_ID`); without it only a pasted
/// token works. It is not a secret but an official-build identifier, so it is not committed.
pub const GITHUB_CLIENT_ID: Option<&str> = option_env!("DP_GITHUB_CLIENT_ID");
const GITHUB_TOKEN_KEY: &str = "github-token";

pub struct Ctx {
    pub store: Store,
    pub modrinth: modrinth::Client,
    pub secrets: Box<dyn SecretStore>,
    pub github: Endpoints,
}

impl Ctx {
    pub fn new(store: Store) -> Self {
        let test = std::env::var_os("DP_DATA_DIR").map(|_| store.root().to_path_buf());
        Self {
            modrinth: modrinth::Client::default(),
            secrets: Box::new(OsSecrets::new(test.as_deref())),
            github: Endpoints::default(),
            store,
        }
    }

    fn github_client(&self) -> Result<GitHub> {
        let token = self
            .secrets
            .get(GITHUB_TOKEN_KEY)?
            .ok_or_else(|| invalid("GitHub 계정이 연결돼 있지 않아요. 계정에서 연결하세요."))?;
        Ok(GitHub::new(self.github.clone(), Some(token)))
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
            let gh = match &project.storage {
                Some(_) => Some(ctx.github_client().map_err(|e| error_json(&e))?),
                None => None,
            };
            // keep servers other PCs published: start from the hosted distribution.json
            if let (Some(gh), Some(storage)) = (&gh, &project.storage) {
                crate::hosting::pull(gh, storage, &export::publish_dir(&project, &dir)).map_err(|e| error_json(&e))?;
            }
            match export::publish(&project, &dir) {
                Ok(r) => {
                    let uploaded = match (&gh, &project.storage) {
                        (Some(gh), Some(storage)) => Some(
                            crate::hosting::upload(
                                gh,
                                storage,
                                &export::publish_dir(&project, &dir),
                                &r,
                                &crate::hosting::backup_files(&project, &dir),
                                &|_| {},
                            )
                            .map_err(|e| error_json(&e))?,
                        ),
                        _ => None,
                    };
                    Ok(json!({ "ok": true, "published": r, "uploaded": uploaded }))
                }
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
        "github.status" => {
            let connected = ctx.secrets.get(GITHUB_TOKEN_KEY)?.is_some();
            let login = if connected {
                ctx.github_client()?.user().ok()
            } else {
                None
            };
            Ok(json!({ "connected": connected, "login": login, "deviceFlow": GITHUB_CLIENT_ID.is_some() }))
        }
        "github.setToken" => {
            #[derive(Deserialize)]
            struct Q {
                token: String,
            }
            let q: Q = params(p)?;
            let token = q.token.trim().to_owned();
            if token.is_empty() || token.len() > 400 || token.chars().any(char::is_whitespace) {
                return Err(invalid("토큰 형식이 아니에요."));
            }
            let login = GitHub::new(ctx.github.clone(), Some(token.clone())).user()?;
            ctx.secrets.set(GITHUB_TOKEN_KEY, &token)?;
            Ok(json!({ "login": login }))
        }
        "github.disconnect" => {
            ctx.secrets.delete(GITHUB_TOKEN_KEY)?;
            Ok(json!(true))
        }
        "github.deviceStart" => {
            let id = GITHUB_CLIENT_ID
                .ok_or_else(|| invalid("이 빌드에는 GitHub 앱이 없어요. 토큰을 붙여 넣어 연결하세요."))?;
            let code = GitHub::new(ctx.github.clone(), None).device_start(id)?;
            Ok(to(&code))
        }
        "github.devicePoll" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                device_code: String,
            }
            let q: Q = params(p)?;
            let id = GITHUB_CLIENT_ID.ok_or_else(|| invalid("no GitHub app in this build"))?;
            match GitHub::new(ctx.github.clone(), None).device_poll(id, &q.device_code)? {
                crate::github::DevicePoll::Token { token } => {
                    let login = GitHub::new(ctx.github.clone(), Some(token.clone())).user()?;
                    ctx.secrets.set(GITHUB_TOKEN_KEY, &token)?;
                    Ok(json!({ "state": "done", "login": login }))
                }
                other => Ok(to(&other)),
            }
        }
        "github.repos" => Ok(to(&ctx.github_client()?.repos()?)),
        "github.createRepo" => {
            #[derive(Deserialize)]
            struct Q {
                name: String,
            }
            let q: Q = params(p)?;
            let gh = ctx.github_client()?;
            let info = gh.create_repo(q.name.trim())?;
            let (owner, name) = info
                .full_name
                .split_once('/')
                .map(|(o, n)| (o.to_owned(), n.to_owned()))
                .unwrap_or_default();
            // Pages from the root of the default branch (the first commit already exists)
            let pages = gh.enable_pages(&owner, &name, &info.default_branch).ok().flatten();
            Ok(json!({ "repo": info, "owner": owner, "name": name, "pages": pages }))
        }
        "github.remoteProjects" => {
            #[derive(Deserialize)]
            struct Q {
                owner: String,
                repo: String,
                #[serde(default)]
                branch: Option<String>,
            }
            let q: Q = params(p)?;
            let gh = ctx.github_client()?;
            let branch = match q.branch {
                Some(b) => b,
                None => gh.repo(&q.owner, &q.repo)?.default_branch,
            };
            let list = crate::hosting::remote_projects(&gh, &q.owner, &q.repo, &branch)?;
            let local: Vec<String> = store.list().into_iter().map(|s| s.id).collect();
            let list: Vec<Value> = list
                .into_iter()
                .map(|r| json!({ "id": r.id, "name": r.name, "minecraft": r.minecraft, "here": local.contains(&r.id) }))
                .collect();
            Ok(json!({ "branch": branch, "projects": list }))
        }
        "github.importProject" => {
            #[derive(Deserialize)]
            struct Q {
                owner: String,
                repo: String,
                branch: String,
                id: String,
            }
            let q: Q = params(p)?;
            let gh = ctx.github_client()?;
            Ok(to(&crate::hosting::import(
                &gh, store, &q.owner, &q.repo, &q.branch, &q.id,
            )?))
        }
        "github.checkRepo" => {
            #[derive(Deserialize)]
            struct Q {
                owner: String,
                repo: String,
            }
            let q: Q = params(p)?;
            let gh = ctx.github_client()?;
            let info = gh.repo(&q.owner, &q.repo)?;
            let pages = gh.pages(&q.owner, &q.repo).ok().flatten();
            Ok(json!({ "repo": info, "pages": pages }))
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

    #[test]
    fn publishes_to_github_releases_and_pages() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake::default()));
        let base = crate::hosting::tests::serve(fake.clone(), "test-token-123");
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        ctx.secrets = Box::new(crate::secrets::MemorySecrets::default());
        ctx.github = Endpoints {
            api: base.clone(),
            uploads: base.clone(),
            web: base.clone(),
        };

        // not connected yet: publishing with storage asks to connect
        let new = json!({
            "id": "dot", "name": "Dot", "minecraft": "26.3", "address": { "host": "play.example.com" },
            "layout": { "kind": "single", "software": { "name": "paper", "version": "26.3" } }
        });
        call(&ctx, "projects.create", new).unwrap();
        assert!(call(&ctx, "github.setToken", json!({ "token": "wrong" })).is_err());
        let r = call(&ctx, "github.setToken", json!({ "token": "test-token-123" })).unwrap();
        assert_eq!(r["login"], "example-admin");
        let status = call(&ctx, "github.status", json!({})).unwrap();
        assert_eq!(status["connected"], true);
        assert!(status.get("token").is_none());

        // a local file so there is something for the release
        let dir = ctx.store.project_dir("dot").unwrap();
        std::fs::write(dir.join("files/options.txt"), "lang:ko_kr\n").unwrap();
        call(
            &ctx,
            "items.addLocal",
            json!({ "projectId": "dot", "path": "options.txt", "sync": "initial" }),
        )
        .unwrap();
        let mut project = call(&ctx, "projects.get", json!({ "projectId": "dot" })).unwrap();
        project["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&ctx, "projects.save", json!({ "project": project })).unwrap();

        let r = call(&ctx, "publish.run", json!({ "projectId": "dot" })).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        let up = &r["uploaded"];
        assert_eq!(up["filesUploaded"], 1);
        assert_eq!(up["distributionUrls"][0], "https://o.github.io/r/distribution.json");
        {
            let f = fake.lock().unwrap();
            assert_eq!(f.assets.len(), 1);
            assert!(
                f.files.contains_key("distribution.json")
                    && f.files.contains_key(".nojekyll")
                    && f.files.contains_key("README.md")
            );
            assert!(f.pages);
            let client_name = r["published"]["clientManifest"].as_str().unwrap();
            let client: Value = serde_json::from_slice(&f.files[client_name]).unwrap();
            let url = client["files"][0]["sources"][0]["url"].as_str().unwrap();
            assert!(
                url.starts_with("https://github.com/o/r/releases/download/dot-files/"),
                "{url}"
            );
            assert!(f.assets.contains_key(url.rsplit('/').next().unwrap()));
        }

        // a server published from another PC stays in the hosted distribution.json
        {
            let mut f = fake.lock().unwrap();
            let mut dist: Value = serde_json::from_slice(&f.files["distribution.json"]).unwrap();
            let mut other = dist["servers"][0].clone();
            other["id"] = json!("other");
            dist["servers"].as_array_mut().unwrap().push(other);
            f.files
                .insert("distribution.json".into(), serde_json::to_vec(&dist).unwrap());
        }
        let r = call(&ctx, "publish.run", json!({ "projectId": "dot" })).unwrap();
        assert_eq!(r["uploaded"]["filesUploaded"], 0);
        assert_eq!(r["uploaded"]["filesKept"], 1);
        let f = fake.lock().unwrap();
        let dist: Value = serde_json::from_slice(&f.files["distribution.json"]).unwrap();
        assert_eq!(dist["servers"].as_array().unwrap().len(), 2);
        drop(f);
        call(&ctx, "github.disconnect", json!({})).unwrap();
        assert!(call(&ctx, "publish.run", json!({ "projectId": "dot" })).is_err());
    }

    #[test]
    fn creates_a_repository_and_restores_projects_after_a_reinstall() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake::default()));
        let base = crate::hosting::tests::serve(fake.clone(), "tok-1");
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::new(Store::at(tmp.path().join("pc1")));
        ctx.secrets = Box::new(crate::secrets::MemorySecrets::default());
        ctx.github = Endpoints {
            api: base.clone(),
            uploads: base.clone(),
            web: base.clone(),
        };
        call(&ctx, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        // only writable repositories; none of ours yet
        let repos = call(&ctx, "github.repos", json!({})).unwrap();
        assert_eq!(repos.as_array().unwrap().len(), 1);
        assert_eq!(repos[0]["dot"], false);
        let made = call(&ctx, "github.createRepo", json!({ "name": "r" })).unwrap();
        assert_eq!(made["owner"], "o");
        assert_eq!(made["pages"], "https://o.github.io/r/");
        assert!(call(&ctx, "github.createRepo", json!({ "name": "r" })).is_err());
        let repos = call(&ctx, "github.repos", json!({})).unwrap();
        assert_eq!(repos[0]["fullName"], "o/r");
        assert_eq!(repos[0]["dot"], true);

        let new = json!({
            "id": "dot", "name": "Dot", "minecraft": "26.3", "address": { "host": "play.example.com" },
            "layout": { "kind": "single", "software": { "name": "paper", "version": "26.3" } }
        });
        call(&ctx, "projects.create", new).unwrap();
        let mut project = call(&ctx, "projects.get", json!({ "projectId": "dot" })).unwrap();
        project["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&ctx, "projects.save", json!({ "project": project })).unwrap();
        let dir = ctx.store.project_dir("dot").unwrap();
        std::fs::create_dir_all(dir.join("translations/modrinth_x")).unwrap();
        std::fs::write(dir.join("translations/modrinth_x/client.json"), "{\"units\":[]}").unwrap();
        assert_eq!(
            call(&ctx, "publish.run", json!({ "projectId": "dot" })).unwrap()["ok"],
            true
        );
        assert!(
            fake.lock()
                .unwrap()
                .files
                .contains_key(".publisher/projects/dot/dot-project.json")
        );

        // another install: nothing local, the repository still has the project
        let mut ctx2 = Ctx::new(Store::at(tmp.path().join("pc2")));
        ctx2.secrets = Box::new(crate::secrets::MemorySecrets::default());
        ctx2.github = ctx.github.clone();
        call(&ctx2, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        let found = call(&ctx2, "github.remoteProjects", json!({ "owner": "o", "repo": "r" })).unwrap();
        assert_eq!(found["projects"][0]["id"], "dot");
        assert_eq!(found["projects"][0]["here"], false);
        let back = call(
            &ctx2,
            "github.importProject",
            json!({ "owner": "o", "repo": "r", "branch": "main", "id": "dot" }),
        )
        .unwrap();
        assert_eq!(back["storage"]["repo"], "r");
        assert!(
            ctx2.store
                .project_dir("dot")
                .unwrap()
                .join("translations/modrinth_x/client.json")
                .is_file()
        );
        assert!(
            call(
                &ctx2,
                "github.importProject",
                json!({ "owner": "o", "repo": "r", "branch": "main", "id": "dot" })
            )
            .is_err()
        );
        assert_eq!(
            call(&ctx2, "publish.run", json!({ "projectId": "dot" })).unwrap()["ok"],
            true
        );
    }
}
