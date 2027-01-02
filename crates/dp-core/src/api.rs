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
use crate::dist::Dist;
use crate::export::{self, DistPublishError};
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
    /// What the running publish is doing (shown while it runs; `publish.progress`)
    pub progress: std::sync::Mutex<Option<String>>,
    /// Publishing, saving and taking over work happen one at a time
    busy: std::sync::Mutex<()>,
    /// The publisher's own updates (`update.*`)
    pub updater: crate::app_update::Updater,
}

impl Ctx {
    pub fn new(store: Store) -> Self {
        let test = std::env::var_os("DP_DATA_DIR").map(|_| store.root().to_path_buf());
        Self {
            modrinth: modrinth::Client::default(),
            secrets: Box::new(OsSecrets::new(test.as_deref())),
            github: Endpoints::default(),
            progress: std::sync::Mutex::new(None),
            busy: std::sync::Mutex::new(()),
            updater: crate::app_update::Updater::new(false),
            store,
        }
    }

    /// The desktop app: it can quit itself and be replaced by a new version
    pub fn with_self_install(mut self) -> Self {
        self.updater = crate::app_update::Updater::new(true);
        self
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ByDist {
    dist_id: String,
}

/// Publishes a project (all its servers) and uploads it when it has a repository
///
/// Stops with `stale` when another PC saved or published something this PC has not seen: publishing
/// would bring back this PC's older servers. `force` is the admin saying so.
/// Servers of a project that lack one of the admin's required mods
fn missing_essentials(ctx: &Ctx, dist_id: &str) -> Result<Vec<Value>> {
    let list = crate::essentials::list(&ctx.store)?;
    let dist = ctx.store.load_dist(dist_id)?;
    Ok(dist
        .servers
        .iter()
        .filter_map(|id| ctx.store.load(id).ok())
        .filter_map(|p| {
            let missing = crate::essentials::missing(&p, &list);
            (!missing.is_empty()).then(|| json!({ "server": p.id, "serverName": p.name, "missing": missing }))
        })
        .collect())
}

/// A change that asks the network takes a while, and the admin goes on editing meanwhile: it is
/// then made again on what is saved by now, so that neither is lost. `f` says what came of it and
/// whether to save.
fn edit<T>(ctx: &Ctx, id: &str, mut f: impl FnMut(&mut Project) -> Result<(T, bool)>) -> Result<(Project, T)> {
    for _ in 0..5 {
        let before = ctx.store.load(id)?;
        let mut project = before.clone();
        let (out, save) = f(&mut project)?;
        if !save || ctx.store.replace(&before, &project)? {
            return Ok((project, out));
        }
    }
    Err(invalid("그사이 서버가 계속 바뀌어서 저장하지 못했어요. 잠시 뒤 다시 하세요."))
}

fn publish_run(ctx: &Ctx, dist_id: &str, force: bool) -> Result<Value> {
    let _busy = ctx.busy.lock().unwrap_or_else(|e| e.into_inner());
    struct Clear<'a>(&'a Ctx);
    impl Drop for Clear<'_> {
        fn drop(&mut self) {
            *self.0.progress.lock().expect("progress lock") = None;
        }
    }
    let _clear = Clear(ctx);
    let step = |text: &str| *ctx.progress.lock().expect("progress lock") = Some(text.to_owned());
    let mut dist = ctx.store.load_dist(dist_id)?;
    let out = ctx.store.dist_publish_dir(&dist)?;
    let gh = match (&dist.storage, &dist.work) {
        (None, None) => None,
        _ => Some(ctx.github_client()?),
    };
    if let Some(gh) = gh.as_ref().filter(|_| !force) {
        step("다른 PC의 작업 확인하는 중");
        if let Some(stale) = stale(ctx, gh, &dist)? {
            return Ok(json!({ "ok": false, "problems": [], "stale": stale }));
        }
    }
    // private files go up first: the manifests name them by their id there
    if let (Some(gh), Some(w)) = (&gh, &dist.work) {
        let problems = export::check_dist(&ctx.store, &dist)?;
        if !problems.is_empty() {
            return Ok(json!({ "ok": false, "problems": problems }));
        }
        let files = export::private_objects(&ctx.store, &dist)?;
        if !files.is_empty() {
            crate::work::check_repo(gh, w)?;
            let readers: Vec<_> = files.iter().map(|(n, b)| (n.clone(), move || Ok(b.clone()))).collect();
            let refs: Vec<(String, &dyn Fn() -> Result<Vec<u8>>)> =
                readers.iter().map(|(n, f)| (n.clone(), f as &dyn Fn() -> Result<Vec<u8>>)).collect();
            dist.private_ids = crate::work::put_assets(gh, w, &refs, &step)?;
        }
    }
    // keep what the repository has: start from the hosted distribution.json
    if let (Some(gh), Some(storage)) = (&gh, &dist.storage) {
        step("저장소의 지금 내용 받는 중");
        crate::hosting::pull(gh, storage, &out)?;
    }
    step("배포 폴더 만드는 중");
    let before = crate::diff::snapshot(&out);
    match export::publish_dist(&ctx.store, &dist) {
        Ok(r) => {
            let changes = crate::diff::diff(&before, &crate::diff::snapshot(&out));
            let mut private = match dist.work {
                Some(_) => crate::work::private_hashes(&ctx.store, &dist)?,
                None => Default::default(),
            };
            // another server may send the same file openly: its manifest needs the public copy
            let open = crate::diff::referenced_urls(&out);
            let public = |h: &String| {
                open.contains(&export::object_url(h))
                    || dist.storage.as_ref().is_some_and(|s| open.contains(&s.object_url(crate::github::WEB, h)))
            };
            private.retain(|h| !public(h));
            // left from a publish before they were marked private
            for sha in &private {
                let _ = std::fs::remove_file(out.join("objects").join(&sha[..2]).join(sha));
            }
            // with a work repository the project itself is not kept in the public one
            let (backup, old) = match (&dist.work, &gh, &dist.storage) {
                (None, _, _) => (crate::hosting::backup_files(&ctx.store, &dist)?, Vec::new()),
                (Some(_), Some(gh), Some(s)) => (Vec::new(), crate::hosting::old_backup(gh, s, &dist.id)?),
                _ => Default::default(),
            };
            let uploaded = match (&gh, &dist.storage) {
                (Some(gh), Some(storage)) => Some(crate::hosting::upload(
                    gh,
                    storage,
                    &out,
                    &r.files(),
                    &r.updated_at,
                    &backup,
                    &old,
                    &step,
                )?),
                _ => None,
            };
            crate::work::note_published(&ctx.store, &dist.id, &r.updated_at)?;
            record_history(ctx, &dist.id, &r.updated_at, &changes, &out);
            let exposed = match (&gh, &dist.storage) {
                (Some(gh), Some(s)) if !private.is_empty() => exposed(gh, s, &private)?.len(),
                _ => 0,
            };
            // what was published is also what another PC should go on with
            let work = match (&gh, &dist.work) {
                (Some(gh), Some(_)) => Some(match crate::work::save(gh, &ctx.store, &dist, force, &step) {
                    Ok(s) => to(&s),
                    Err(e) => json!({ "error": e.to_string() }),
                }),
                _ => None,
            };
            Ok(json!({ "ok": true, "published": r, "uploaded": uploaded, "changes": changes, "exposed": exposed, "work": work }))
        }
        Err(DistPublishError::Problems(list)) => Ok(json!({ "ok": false, "problems": list })),
        Err(DistPublishError::Failed(e)) => Err(e),
    }
}

/// Something newer than what this PC has: `{ kind: "work" | "published", at }`
fn stale(ctx: &Ctx, gh: &GitHub, dist: &Dist) -> Result<Option<Value>> {
    use crate::work::Standing;
    if dist.work.is_some() {
        let s = crate::work::status(Some(gh), &ctx.store, dist)?;
        if matches!(s.standing, Standing::Behind | Standing::Diverged) {
            return Ok(Some(json!({ "kind": "work", "at": s.saved_at, "standing": s.standing })));
        }
    }
    if let Some(crate::hosting::Storage::GitHub { owner, repo, branch, .. }) = &dist.storage
        && let Some(bytes) = gh.file(owner, repo, branch, "distribution.json")?
        && let Ok(hosted) = serde_json::from_slice::<Value>(&bytes)
        && let Some(at) = crate::work::unseen_publish(&ctx.store, dist, &hosted)
    {
        return Ok(Some(json!({ "kind": "published", "at": at })));
    }
    Ok(None)
}

/// Release files of the public repository that are marked private now: (id, size)
fn exposed(gh: &GitHub, storage: &crate::hosting::Storage, private: &std::collections::BTreeSet<String>) -> Result<Vec<(u64, u64)>> {
    let crate::hosting::Storage::GitHub { owner, repo, branch, release } = storage;
    let rel = gh.release(owner, repo, release, branch)?;
    Ok(gh.asset_ids(owner, repo, rel.id)?.into_iter().filter(|(n, _)| private.contains(n)).map(|(_, v)| v).collect())
}

/// Deletes the public copies of files that are marked private. Only once nothing published names
/// them there any more.
fn purge_private(ctx: &Ctx, dist_id: &str) -> Result<Value> {
    let _busy = ctx.busy.lock().unwrap_or_else(|e| e.into_inner());
    let dist = ctx.store.load_dist(dist_id)?;
    let storage = dist.storage.as_ref().ok_or_else(|| invalid("이 프로젝트는 GitHub에 올리지 않아요"))?;
    let gh = ctx.github_client()?;
    let out = ctx.store.dist_publish_dir(&dist)?;
    crate::hosting::pull(&gh, storage, &out)?;
    let private = crate::work::private_hashes(&ctx.store, &dist)?;
    if crate::diff::missing_manifests(&out) > 0 {
        return Err(invalid("지금 게시된 명세를 다 읽지 못했어요. 잠시 뒤 다시 시도하세요."));
    }
    let urls = crate::diff::referenced_urls(&out);
    if private.iter().any(|h| urls.contains(&storage.object_url(crate::github::WEB, h))) {
        return Err(invalid("지금 게시된 배포가 아직 공개 저장소의 파일을 써요. 먼저 다시 게시하세요."));
    }
    let crate::hosting::Storage::GitHub { owner, repo, .. } = storage;
    let list = exposed(&gh, storage, &private)?;
    for (id, _) in &list {
        gh.delete_asset(owner, repo, *id)?;
    }
    Ok(json!({ "deleted": list.len() }))
}

/// The project's last publishes, newest first (`publish-history.json` in its folder)
const HISTORY_FILE: &str = "publish-history.json";
const HISTORY_KEEP: usize = 20;
/// Publishes whose files stay in the repository for going back (the current one included)
const KEEP_PUBLISHES: usize = 3;

fn read_history(ctx: &Ctx, dist_id: &str) -> Vec<Value> {
    ctx.store
        .dist_dir(dist_id)
        .ok()
        .and_then(|d| std::fs::read(d.join(HISTORY_FILE)).ok())
        .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
        .unwrap_or_default()
}

/// Notes a publish: when, what changed, and (for the last few) which stored files it uses
fn record_history(ctx: &Ctx, dist_id: &str, at: &str, changes: &[crate::diff::ServerDiff], out: &std::path::Path) {
    let Ok(dir) = ctx.store.dist_dir(dist_id) else { return };
    let mut list = read_history(ctx, dist_id);
    let count = |kind: &str| changes.iter().flat_map(|s| &s.changes).filter(|c| c.kind == kind).count();
    list.insert(
        0,
        json!({
            "at": at,
            "summary": { "added": count("added"), "updated": count("updated"), "removed": count("removed") },
            "servers": changes,
            "objects": crate::diff::referenced_objects(out),
        }),
    );
    list.truncate(HISTORY_KEEP);
    for old in list.iter_mut().skip(KEEP_PUBLISHES) {
        if let Some(o) = old.as_object_mut() {
            o.remove("objects");
        }
    }
    let _ = std::fs::write(dir.join(HISTORY_FILE), serde_json::to_vec_pretty(&list).expect("history serializes"));
}

/// Stored files (local `objects/` and release assets) that neither the current publish nor the
/// previous two use. `apply` deletes them; otherwise only counts.
fn cleanup(ctx: &Ctx, dist_id: &str, apply: bool) -> Result<Value> {
    let _busy = ctx.busy.lock().unwrap_or_else(|e| e.into_inner());
    let dist = ctx.store.load_dist(dist_id)?;
    let out = ctx.store.dist_publish_dir(&dist)?;
    if let Some(storage) = &dist.storage {
        // what is in use is what the repository serves, not what this PC published last
        crate::hosting::pull(&ctx.github_client()?, storage, &out)?;
    }
    if apply && crate::diff::missing_manifests(&out) > 0 {
        return Err(invalid("지금 게시된 명세를 다 읽지 못해서 쓰는 파일을 알 수 없어요. 잠시 뒤 다시 시도하세요."));
    }
    let mut keep = crate::diff::referenced_objects(&out);
    for h in read_history(ctx, dist_id).iter().take(KEEP_PUBLISHES) {
        keep.extend(h["objects"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)));
    }
    let is_object = |n: &str| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit());
    let mut local = Vec::new();
    for shard in std::fs::read_dir(out.join("objects")).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(shard.path()).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if is_object(&name) && !keep.contains(&name) {
                local.push((name, f.path(), f.metadata().map(|m| m.len()).unwrap_or(0)));
            }
        }
    }
    let mut remote = Vec::new();
    let gh_storage = match &dist.storage {
        Some(storage @ crate::hosting::Storage::GitHub { owner, repo, branch, release }) => {
            let gh = ctx.github_client()?;
            let rel = gh.release(owner, repo, release, branch)?;
            for (name, (id, size)) in gh.asset_ids(owner, repo, rel.id)? {
                if is_object(&name) && !keep.contains(&name) {
                    remote.push((name, id, size));
                }
            }
            Some((gh, storage.clone()))
        }
        _ => None,
    };
    let mut names: std::collections::BTreeSet<&str> = local.iter().map(|(n, _, _)| n.as_str()).collect();
    names.extend(remote.iter().map(|(n, _, _)| n.as_str()));
    let bytes: u64 = local.iter().map(|x| x.2).sum::<u64>().max(remote.iter().map(|x| x.2).sum());
    let count = names.len();
    if apply {
        if let Some((gh, crate::hosting::Storage::GitHub { owner, repo, .. })) = &gh_storage {
            for (_, id, _) in &remote {
                gh.delete_asset(owner, repo, *id)?;
            }
        }
        for (_, path, _) in &local {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(json!({ "count": count, "bytes": bytes, "deleted": apply, "keptPublishes": KEEP_PUBLISHES }))
}

/// After a notice changed: write the project's notices and commit them to its repository right
/// away. A failure here does not undo the saved notice; it is reported next to it.
fn sync_notices(ctx: &Ctx, server_id: &str) -> Value {
    let Some(dist) = ctx.store.dist_of(server_id) else {
        return json!({ "published": "none" });
    };
    let run = || -> Result<Value> {
        // after a publish that is running: both write the folder
        let _busy = ctx.busy.lock().unwrap_or_else(|e| e.into_inner());
        let out = ctx.store.dist_publish_dir(&dist)?;
        let gh = match &dist.storage {
            Some(storage) => {
                let gh = ctx.github_client()?;
                if stale(ctx, &gh, &dist)?.is_some() {
                    return Err(invalid("다른 PC에서 저장하거나 게시한 더 새 내용이 있어요. 먼저 받은 뒤 공지를 다시 저장하세요."));
                }
                crate::hosting::pull(&gh, storage, &out)?;
                Some((gh, storage))
            }
            None => None,
        };
        let (mut names, changed) = export::publish_notices(&ctx.store, &dist)?;
        if changed {
            names.push("distribution.json".into());
        }
        match gh {
            None => Ok(json!({ "published": "local", "dir": out.display().to_string() })),
            Some((gh, storage)) => {
                let backup = match dist.work {
                    Some(_) => Vec::new(),
                    None => crate::hosting::notices_backup(&ctx.store, &dist)?,
                };
                let commit = crate::hosting::upload_notices(
                    &gh,
                    storage,
                    &out,
                    &names,
                    &backup,
                )?;
                if changed
                    && let Some(at) = std::fs::read(out.join("distribution.json"))
                        .ok()
                        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                        .and_then(|v| v["updatedAt"].as_str().map(str::to_owned))
                {
                    crate::work::note_published(&ctx.store, &dist.id, &at)?;
                }
                Ok(json!({ "published": "github", "commit": commit }))
            }
        }
    };
    run().unwrap_or_else(|e| json!({ "published": "failed", "error": e.to_string() }))
}

/// Settings files of a server program (crate::configs)
fn configs_call(ctx: &Ctx, method: &str, p: Value) -> Result<Value> {
    use crate::configs::{Place, Text, Who, check_syntax};
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Q {
        project_id: String,
        target: String,
        #[serde(default)]
        path: String,
        /// Commit to read from
        #[serde(default)]
        at: String,
        /// Hash of the server's copy shown on the screen
        #[serde(default)]
        server: Option<String>,
        #[serde(default)]
        who: Option<Who>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        crlf: bool,
        /// Save although the syntax looks wrong
        #[serde(default)]
        force: bool,
    }
    let store = &ctx.store;
    let q: Q = params(p)?;
    let project = store.load(&q.project_id)?;
    let target = project.target(&q.target).ok_or_else(|| Error::NotFound(q.target.clone()))?;
    let dist = store.dist_of(&project.id).ok_or_else(|| invalid("프로젝트에 들어 있지 않은 서버예요"))?;
    let w = dist.work.as_ref().ok_or_else(|| invalid("서버 설정을 불러오려면 프로젝트 설정에서 작업 저장소를 먼저 정하세요."))?;
    let place = Place { project: &project, target, dist: &dist.id };
    Ok(match method {
        "configs.list" => to(&place.list(&ctx.github_client()?, w, store)?),
        // the edited copy, or with `at` the server's
        "configs.read" => match &q.server {
            Some(sha) => to(&place.server_text(&ctx.github_client()?, w, &q.at, &q.path, sha)?),
            None => to(&place.own_text(store, &q.path)?),
        },
        "configs.history" => to(&place.history(&ctx.github_client()?, w, &q.path)?),
        "configs.version" => to(&place.version(&ctx.github_client()?, w, &q.at, &q.path, q.who.unwrap_or(Who::Server))?),
        "configs.save" => {
            if !q.force
                && let Some(problem) = check_syntax(&q.path, &q.text)
            {
                return Ok(json!({ "problem": problem }));
            }
            let saved = place.save(store, &q.path, &Text { text: q.text, crlf: q.crlf }, q.server)?;
            store.save(&saved)?;
            json!({ "project": saved })
        }
        _ => return Err(Error::NotFound(method.into())),
    })
}

/// Folder under `files/` where "내 파일 넣기" keeps the jars it copied in
const JARS_DIR: &str = "jars";

/// Deletes a jar the publisher copied into `files/jars/`, or an edited settings file, once no item uses it
fn remove_own_copy(store: &Store, project: &Project, path: &str) -> Result<()> {
    let in_use = project.items.iter().any(|i| matches!(&i.source, ItemSource::Local { path: p, .. } if p == path));
    let jar = path.strip_prefix(&format!("{JARS_DIR}/")).is_some_and(|rest| !rest.contains('/'));
    if in_use || !(jar || path.starts_with(&format!("{}/", crate::configs::DIR))) {
        return Ok(());
    }
    let file = store.project_dir(&project.id)?.join(crate::store::FILES_DIR).join(path);
    match std::fs::remove_file(&file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::Io { what: "remove", path: file.display().to_string(), source: e }),
    }
}

/// "내 파일 넣기": a downloaded mod or plugin jar. Reads what it is, copies it to `files/jars/`,
/// places it like a Modrinth item would be. The same mod again (by its id) replaces the old file.
fn add_jar(store: &Store, project_id: &str, file_name: &str, base64: &str) -> Result<Value> {
    crate::jar::check_file_name(file_name)?;
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64.as_bytes())
        .map_err(|_| invalid("파일을 읽지 못했어요"))?;
    if bytes.len() > 200 * 1024 * 1024 {
        return Err(invalid("200MB보다 작은 파일만 넣을 수 있어요"));
    }
    let info = crate::jar::read(&bytes, file_name)?;
    let mut project = store.load(project_id)?;
    let (mut placements, notes) = crate::jar::placements(&project, &info, file_name)?;
    let path = format!("{JARS_DIR}/{file_name}");
    let id = format!("local:{path}");
    // the same mod already in (by its id): this is its new version
    let old = info.id.as_ref().and_then(|mid| {
        project
            .items
            .iter()
            .position(|i| matches!(&i.source, ItemSource::Local { mod_id: Some(m), .. } if m == mid))
    });
    if old.is_none() && project.items.iter().any(|i| i.id == id) {
        return Err(invalid(format!("{file_name}은(는) 이미 들어 있어요.")));
    }
    let was_private = old.is_some_and(|at| project.items[at].private);
    let mut note_list = vec![own_file_note(was_private).to_owned()];
    note_list.extend(notes);
    let file = store.project_dir(&project.id)?.join(crate::store::FILES_DIR).join(&path);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(crate::error::io("create folder", parent))?;
    }
    std::fs::write(&file, &bytes).map_err(crate::error::io("write", &file))?;
    let mut old_version = None;
    let mut old_path = None;
    let mut old_id = None;
    if let Some(at) = old {
        // keep how it was: optional group on the client, sync policy
        let before = project.items.remove(at);
        // a place it was taken out of stays empty: only a mod that fits nowhere it was goes by its file
        let was = |t: &str| before.placements.iter().any(|o| o.target == t);
        if placements.iter().any(|pl| was(&pl.target)) {
            placements.retain(|pl| was(&pl.target));
        }
        for pl in &mut placements {
            if let Some(o) = before.placements.iter().find(|o| o.target == pl.target) {
                pl.group = o.group.clone();
                pl.sync = o.sync;
            }
        }
        if let ItemSource::Local { version, path, .. } = &before.source {
            old_version = Some(version.clone());
            old_path = Some(path.clone());
        }
        old_id = Some(before.id);
    }
    project.items.push(Item {
        id: id.clone(),
        name: info.name.clone(),
        source: ItemSource::Local { path: path.clone(), version: info.version.clone(), mod_id: info.id.clone() },
        placements,
        notes: note_list,
        private: was_private,
        based_on: None,
            });
    store.save(&project)?;
    // a new file name is a new id: its translations follow
    if let Some(old_id) = old_id.filter(|o| *o != id) {
        crate::l10n::move_item(store, &project.id, &old_id, &id)?;
    }
    if let Some(old_path) = old_path.filter(|o| *o != path) {
        remove_own_copy(store, &project, &old_path)?;
    }
    let added = project.items.last().expect("just pushed");
    Ok(json!({
        "project": to(&project),
        "name": added.name,
        "version": info.version,
        "targets": added.placements.iter().map(|p| p.target.clone()).collect::<Vec<_>>(),
        "replaced": old_version.map(|v| json!({ "from": v })),
    }))
}

/// The note every own jar carries
fn own_file_note(private: bool) -> &'static str {
    if private {
        "직접 넣은 비공개 파일이에요. 의존성 검사·업데이트 확인에서 빠지고, 비공개 작업 저장소에만 올려요. 서버 엔진에 그 저장소의 읽기 전용 토큰을 넣어야 받을 수 있어요."
    } else {
        "직접 넣은 파일이에요. 의존성 검사·업데이트 확인에서 빠지고, 게시하면 이 파일을 저장소에 올려요(재배포가 허락된 파일인지 확인하세요)."
    }
}

/// The private work repository (crate::work)
fn work_call(ctx: &Ctx, method: &str, p: Value) -> Result<Value> {
    use crate::dist::WorkRepo;
    use crate::work;
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Q {
        #[serde(default)]
        dist_id: String,
        #[serde(default)]
        owner: String,
        #[serde(default)]
        repo: String,
        #[serde(default)]
        force: bool,
        /// Ask GitHub too, not only this PC
        #[serde(default)]
        ask: bool,
    }
    struct Clear<'a>(&'a Ctx);
    impl Drop for Clear<'_> {
        fn drop(&mut self) {
            *self.0.progress.lock().expect("progress lock") = None;
        }
    }
    let store = &ctx.store;
    let q: Q = params(p)?;
    if method == "work.status" {
        let dist = store.load_dist(&q.dist_id)?;
        if dist.work.is_none() {
            return Ok(Value::Null);
        }
        let gh = if q.ask { Some(ctx.github_client()?) } else { None };
        return Ok(to(&work::status(gh.as_ref(), store, &dist)?));
    }
    let _busy = ctx.busy.lock().unwrap_or_else(|e| e.into_inner());
    let _clear = Clear(ctx);
    let step = |text: &str| *ctx.progress.lock().expect("progress lock") = Some(text.to_owned());
    let gh = ctx.github_client()?;
    let named = || -> Result<WorkRepo> {
        let info = gh.repo(&q.owner, &q.repo)?;
        let w = WorkRepo { owner: q.owner.clone(), repo: q.repo.clone(), branch: info.default_branch };
        work::check_repo(&gh, &w)?;
        Ok(w)
    };
    match method {
        "work.create" => {
            let info = gh.create_repo(q.repo.trim(), true)?;
            let (owner, name) = info.full_name.split_once('/').unwrap_or_default();
            Ok(json!({ "owner": owner, "name": name }))
        }
        "work.set" => {
            let mut dist = store.load_dist(&q.dist_id)?;
            dist.work = Some(named()?);
            dist.schema_version = dist.schema_version.max(2);
            store.save_dist(&dist)?;
            Ok(to(&dist))
        }
        "work.unset" => {
            let mut dist = store.load_dist(&q.dist_id)?;
            for id in &dist.servers {
                let server = store.load(id)?;
                if work::has_private(&server) {
                    return Err(invalid(format!("{}에 비공개 파일이 있어요. 비공개를 끄거나 뺀 뒤에 연결을 끊으세요.", server.name)));
                }
            }
            dist.work = None;
            dist.schema_version = 1;
            store.save_dist(&dist)?;
            Ok(to(&dist))
        }
        "work.save" => Ok(to(&work::save(&gh, store, &store.load_dist(&q.dist_id)?, q.force, &step)?)),
        "work.load" => {
            let dist = store.load_dist(&q.dist_id)?;
            let w = dist.work.ok_or_else(|| invalid("이 프로젝트에는 작업 저장소가 없어요."))?;
            Ok(to(&work::load(&gh, store, &w, &q.dist_id, q.force, &step)?))
        }
        "work.list" => {
            let w = named()?;
            let here: Vec<String> = store.dists().into_iter().map(|d| d.id).collect();
            let list: Vec<Value> = work::list(&gh, &w)?
                .into_iter()
                .map(|k| json!({ "id": k.id, "name": k.name, "servers": k.servers, "savedAt": k.saved_at, "here": here.contains(&k.id) }))
                .collect();
            Ok(json!(list))
        }
        "work.bring" => Ok(to(&work::load(&gh, store, &named()?, &q.dist_id, q.force, &step)?)),
        _ => Err(invalid(format!("unknown method {method}"))),
    }
}

/// "모드팩 넣기": a Modrinth modpack for a new server or an existing one (crate::modpack)
fn modpack_call(ctx: &Ctx, method: &str, p: Value) -> Result<Value> {
    use crate::modpack::{self, Side};
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Pack {
        modrinth_id: String,
        version_id: String,
    }
    struct Clear<'a>(&'a Ctx);
    impl Drop for Clear<'_> {
        fn drop(&mut self) {
            *self.0.progress.lock().expect("progress lock") = None;
        }
    }
    let _clear = Clear(ctx);
    let step = |text: &str| *ctx.progress.lock().expect("progress lock") = Some(text.to_owned());
    let store = &ctx.store;
    let fetch = |q: &Pack| modpack::fetch(&ctx.modrinth, store.root(), &q.modrinth_id, &q.version_id, &step);
    let with_summary = |project: &Project, listing: &modpack::Listing| {
        json!({ "project": project, "summary": project.modpack.as_ref().map(|m| modpack::summary(m, listing)) })
    };
    let missing = || invalid("모드팩의 파일 목록이 없어요. \"다시 읽기\"를 눌러 주세요.");
    match method {
        "modpack.inspect" => {
            let (pack, listing) = fetch(&params(p)?)?;
            Ok(modpack::summary(&pack, &listing))
        }
        "modpack.create" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                dist_id: String,
                id: String,
                name: String,
                address: crate::project::Address,
                #[serde(flatten)]
                pack: Pack,
            }
            let q: Q = params(p)?;
            let mut dist = store.load_dist(&q.dist_id)?;
            crate::project::check_id(&q.id, "project id")?;
            let (pack, listing) = fetch(&q.pack)?;
            let name = match listing.loader.kind {
                crate::project::LoaderKind::Neoforge => crate::project::SoftwareName::NeoForge,
                crate::project::LoaderKind::Forge => crate::project::SoftwareName::Forge,
                _ => crate::project::SoftwareName::Fabric,
            };
            let mut project = Project::create(NewProject {
                id: q.id,
                name: q.name,
                minecraft: listing.minecraft.clone(),
                loader: Some(listing.loader.clone()),
                address: q.address,
                bedrock: None,
                layout: crate::project::Layout::Single {
                    software: crate::project::Software { name, version: listing.minecraft.clone(), build: None },
                },
            })?;
            modpack::put(&mut project, pack, &listing)?;
            store.create(&project)?;
            modpack::save_listing(&store.project_dir(&project.id)?, Some(&listing))?;
            dist.servers.push(project.id.clone());
            store.save_dist(&dist)?;
            Ok(with_summary(&project, &listing))
        }
        "modpack.put" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                #[serde(flatten)]
                pack: Pack,
            }
            let q: Q = params(p)?;
            store.load(&q.project_id)?;
            let (pack, listing) = fetch(&q.pack)?;
            // read again: fetching a pack takes a while
            let mut project = store.load(&q.project_id)?;
            modpack::put(&mut project, pack, &listing)?;
            modpack::save_listing(&store.project_dir(&project.id)?, Some(&listing))?;
            store.save(&project)?;
            Ok(with_summary(&project, &listing))
        }
        "modpack.remove" => {
            let q: ById = params(p)?;
            let mut project = store.load(&q.project_id)?;
            project.modpack = None;
            store.save(&project)?;
            modpack::save_listing(&store.project_dir(&project.id)?, None)?;
            Ok(json!({ "project": project }))
        }
        "modpack.files" => {
            let q: ById = params(p)?;
            let project = store.load(&q.project_id)?;
            let Some(pack) = &project.modpack else { return Ok(json!({ "files": [], "summary": null })) };
            let Some(listing) = modpack::listing(&project, &store.project_dir(&project.id)?) else {
                return Ok(json!({ "files": null, "summary": null }));
            };
            let own: Vec<String> = modpack::own_projects(&project, CLIENT);
            let files: Vec<Value> = listing
                .files
                .iter()
                .map(|f| {
                    json!({
                        "key": f.key(), "path": f.path, "size": f.size, "name": f.name, "version": f.version,
                        "projectId": f.project_id, "side": pack.side(f), "packSide": f.side,
                        "replaced": f.project_id.as_ref().is_some_and(|id| own.contains(id)),
                    })
                })
                .collect();
            Ok(json!({ "files": files, "summary": modpack::summary(pack, &listing) }))
        }
        _ => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                key: String,
                /// `null`: as the pack says
                side: Option<Side>,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            let listing = modpack::listing(&project, &store.project_dir(&project.id)?).ok_or_else(missing)?;
            project.modpack.as_mut().ok_or_else(missing)?.choose(&listing, &q.key, q.side)?;
            store.save(&project)?;
            Ok(with_summary(&project, &listing))
        }
    }
}

/// "프리로드" (crate::preload)
fn preload_call(ctx: &Ctx, method: &str, p: Value) -> Result<Value> {
    use crate::preload;
    use std::collections::BTreeMap;
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Q {
        #[serde(default)]
        project_id: String,
        #[serde(default)]
        download: bool,
        #[serde(default)]
        jar: String,
        #[serde(default)]
        jars: Vec<String>,
        #[serde(default)]
        entry: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        strings: BTreeMap<String, String>,
        #[serde(default)]
        values: BTreeMap<String, Option<String>>,
        #[serde(default)]
        aliases: Vec<crate::project::CommandAlias>,
    }
    let q: Q = params(p)?;
    let store = &ctx.store;
    if q.text.len() > 8 * 1024 * 1024 {
        return Err(invalid("8MB보다 작은 파일만 올릴 수 있어요"));
    }
    if method == "preload.readOptions" {
        let keys = preload::read_options(&q.text);
        if keys.is_empty() {
            return Err(invalid("조작키가 있는 options.txt가 아니에요. 게임 폴더의 options.txt를 골라 주세요."));
        }
        return Ok(json!(keys.into_iter().map(|(name, key)| json!({ "name": name, "key": key })).collect::<Vec<_>>()));
    }
    let mut project = store.load(&q.project_id)?;
    let dir = store.project_dir(&project.id)?;
    let scan = |project: &Project, download: bool| {
        struct Clear<'a>(&'a std::sync::Mutex<Option<String>>);
        impl Drop for Clear<'_> {
            fn drop(&mut self) {
                *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }
        let progress = &ctx.progress;
        let _clear = download.then(|| Clear(progress));
        preload::scan(store.root(), project, &dir, download, &|t| *progress.lock().unwrap_or_else(|e| e.into_inner()) = Some(t.to_owned()))
    };
    match method {
        "preload.scan" => {
            let s = scan(&project, q.download);
            let saved = preload::texts_of(&dir)?;
            let lines = preload::Lines::new(&project, &dir, &s, &saved)?;
            let jars: Vec<Value> = s
                .jars
                .iter()
                .map(|(j, f)| {
                    let client = j.targets.iter().any(|t| t == CLIENT);
                    let all = if client { f.en.values().flat_map(|m| m.values()).filter(|v| preload::translatable(v)).count() } else { 0 };
                    json!({
                        "id": j.id, "name": j.name, "targets": j.targets, "item": j.item, "texts": all,
                        "missing": if client { lines.missing(f).len() } else { 0 },
                        "keys": f.keys.len(), "commands": f.commands, "configs": f.configs, "messages": f.messages,
                    })
                })
                .collect();
            Ok(json!({
                "jars": jars, "waiting": s.waiting, "aliases": project.command_aliases, "packConfigs": preload::pack_configs(&project, &dir), "packTargets": crate::modpack::server_targets(&project), "aliasesWithoutMod": preload::aliases_without_mod(&project),
                "failed": s.failed.iter().map(|(n, w)| json!({ "name": n, "reason": w })).collect::<Vec<_>>(),
            }))
        }
        "preload.batch" => {
            let s = scan(&project, false);
            let saved = preload::texts_of(&dir)?;
            let lines = preload::Lines::new(&project, &dir, &s, &saved)?;
            // about 700 lines: what chat AIs hand back whole
            let parts = preload::batch(&s, &lines, &q.jars, 48 * 1024);
            let n = parts.len();
            let files: Vec<Value> = parts
                .into_iter()
                .enumerate()
                .map(|(i, m)| {
                    let count = m.len();
                    json!({ "name": format!("ko_kr-{:02}of{n:02}.json", i + 1), "count": count, "text": serde_json::to_string_pretty(&m).expect("json") })
                })
                .collect();
            Ok(json!(files))
        }
        "preload.rows" => {
            let s = scan(&project, false);
            let saved = preload::texts_of(&dir)?;
            let lines = preload::Lines::new(&project, &dir, &s, &saved)?;
            let (_, f) = s.jars.iter().find(|(j, _)| j.id == q.jar).ok_or_else(|| Error::NotFound(q.jar.clone()))?;
            let rows: Vec<Value> = f
                .en
                .iter()
                .flat_map(|(ns, m)| m.iter().map(move |(k, v)| (ns, k, v)))
                .filter(|(_, _, v)| preload::translatable(v))
                .map(|(ns, k, v)| json!({ "key": k, "source": v, "existing": lines.existing(k), "value": lines.saved(ns, k) }))
                .collect();
            Ok(json!(rows))
        }
        "preload.saveTexts" => Ok(to(&preload::save_texts(&dir, &scan(&project, false), &q.strings)?)),
        "preload.importTexts" => {
            let rows = crate::l10n::parse(crate::l10n::Format::Json, crate::l10n::strip_fence(q.text.strip_prefix('\u{feff}').unwrap_or(&q.text)))
                .map_err(|e| invalid(format!("올린 파일을 JSON으로 읽지 못했어요: {e}")))?;
            // an empty text in a file is a line left out, not a wish to remove it
            let strings = rows.into_iter().filter(|r| !r.source.trim().is_empty()).map(|r| (r.key, r.source)).collect();
            Ok(to(&preload::save_texts(&dir, &scan(&project, false), &strings)?))
        }
        "preload.keys" => {
            let s = scan(&project, false);
            let list = preload::bindings(&project, &s, &preload::texts_of(&dir)?);
            Ok(json!({ "keys": list, "clashes": preload::clashes(&list), "moves": preload::arrange(&list) }))
        }
        "preload.setOptions" => {
            preload::set_options(&mut project, &q.values)?;
            store.save(&project)?;
            Ok(to(&project))
        }
        "preload.setAliases" => {
            project.command_aliases = q.aliases;
            store.save(&project)?;
            Ok(json!({ "project": project, "withoutMod": preload::aliases_without_mod(&project) }))
        }
        "preload.config" if q.jar.is_empty() => Ok(json!({ "text": preload::pack_config(&project, &dir, &q.entry)? })),
        "preload.config" => Ok(json!({ "text": preload::config_text(&project, &dir, &q.jar, &q.entry)? })),
        _ => Err(Error::NotFound(method.to_owned())),
    }
}

pub fn call(ctx: &Ctx, method: &str, p: Value) -> std::result::Result<Value, Value> {
    match method {
        // publish returns its problems as data, not as an error
        "publish.run" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                dist_id: String,
                #[serde(default)]
                force: bool,
                /// The admin saw which of their required mods are missing and publishes anyway
                #[serde(default)]
                without_essentials: bool,
            }
            let q: Q = params(p).map_err(|e| error_json(&e))?;
            if !q.without_essentials {
                let missing = missing_essentials(ctx, &q.dist_id).map_err(|e| error_json(&e))?;
                if !missing.is_empty() {
                    return Ok(json!({ "ok": false, "problems": [], "essentials": missing }));
                }
            }
            publish_run(ctx, &q.dist_id, q.force).map_err(|e| error_json(&e))
        }
        _ => dispatch(ctx, method, p).map_err(|e| error_json(&e)),
    }
}

fn dispatch(ctx: &Ctx, method: &str, p: Value) -> Result<Value> {
    let store = &ctx.store;
    match method {
        "update.status" => Ok(ctx.updater.view(store, ctx.secrets.as_ref())),
        "update.check" => Ok(ctx.updater.check(store, ctx.secrets.as_ref())),
        "update.settings" => ctx.updater.set(store, ctx.secrets.as_ref(), p),
        "update.install" => ctx.updater.install(ctx.secrets.as_ref()),
        "app.info" => {
            let migrated = store.migrate()?;
            Ok(json!({ "version": env!("CARGO_PKG_VERSION"), "dataDir": store.root().display().to_string(), "migrated": migrated }))
        }
        "dists.list" => {
            store.migrate()?;
            Ok(to(&store.list_dists()))
        }
        "dists.get" => {
            let q: ByDist = params(p)?;
            Ok(to(&store.load_dist(&q.dist_id)?))
        }
        "dists.create" => {
            #[derive(Deserialize)]
            struct Q {
                id: String,
                name: String,
            }
            let q: Q = params(p)?;
            let dist = Dist::new(&q.id, &q.name)?;
            store.create_dist(&dist)?;
            Ok(to(&dist))
        }
        "dists.save" => {
            #[derive(Deserialize)]
            struct Q {
                dist: Dist,
            }
            let q: Q = params(p)?;
            let old = store.load_dist(&q.dist.id)?; // must exist: ids are not renamed by saving
            // servers move between projects with projects.move, not by saving
            if let Some(s) = q.dist.servers.iter().find(|s| !old.servers.contains(s)) {
                return Err(invalid(format!("server {s} is not in this project")));
            }
            store.save_dist(&q.dist)?;
            Ok(to(&q.dist))
        }
        "notices.list" => {
            let q: ById = params(p)?;
            Ok(to(&crate::notices::load(&store.project_dir(&q.project_id)?)?))
        }
        "notices.save" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                notice: crate::notices::Notice,
            }
            let q: Q = params(p)?;
            store.load(&q.project_id)?;
            let (list, saved) = crate::notices::upsert(&store.project_dir(&q.project_id)?, q.notice)?;
            Ok(json!({ "notices": list, "saved": saved, "sync": sync_notices(ctx, &q.project_id) }))
        }
        "notices.remove" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                id: String,
            }
            let q: Q = params(p)?;
            let list = crate::notices::remove(&store.project_dir(&q.project_id)?, &q.id)?;
            Ok(json!({ "notices": list, "sync": sync_notices(ctx, &q.project_id) }))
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
                "neoforge" => Ok(json!(crate::loader::neoforge_latest(&q.minecraft)?)),
                "forge" => Ok(json!(crate::loader::forge_latest(&q.minecraft)?)),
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
            let info = gh.create_repo(q.name.trim(), false)?;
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
            let local: Vec<String> = store.dists().into_iter().map(|d| d.id).collect();
            let list: Vec<Value> = list
                .into_iter()
                .map(|r| json!({ "id": r.id, "name": r.name, "servers": r.servers, "here": local.contains(&r.id) }))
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
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                dist_id: String,
                #[serde(flatten)]
                new: NewProject,
            }
            let q: Q = params(p)?;
            let mut dist = store.load_dist(&q.dist_id)?;
            let project = Project::create(q.new)?;
            store.create(&project)?;
            dist.servers.push(project.id.clone());
            store.save_dist(&dist)?;
            Ok(to(&project))
        }
        "projects.get" => {
            let q: ById = params(p)?;
            Ok(to(&store.load(&q.project_id)?))
        }
        "projects.delete" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                dist_id: String,
                project_id: String,
            }
            let q: Q = params(p)?;
            let mut dist = store.load_dist(&q.dist_id)?;
            if !dist.servers.contains(&q.project_id) {
                return Err(invalid(format!("server {} is not in this project", q.project_id)));
            }
            store.trash_project(&q.project_id)?;
            dist.servers.retain(|s| s != &q.project_id);
            store.save_dist(&dist)?;
            Ok(to(&dist))
        }
        "projects.duplicate" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                dist_id: String,
                project_id: String,
                new_id: String,
                new_name: String,
            }
            let q: Q = params(p)?;
            let mut dist = store.load_dist(&q.dist_id)?;
            if !dist.servers.contains(&q.project_id) {
                return Err(invalid(format!("server {} is not in this project", q.project_id)));
            }
            let copy = store.duplicate(&q.project_id, &q.new_id, q.new_name.trim())?;
            dist.servers.push(copy.id.clone());
            store.save_dist(&dist)?;
            Ok(to(&copy))
        }
        "projects.move" => {
            // a server changes project: the launcher list of both changes at their next publish
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                to_dist_id: String,
            }
            let q: Q = params(p)?;
            store.load(&q.project_id)?;
            let mut to_dist = store.load_dist(&q.to_dist_id)?;
            let mut from = store
                .dist_of(&q.project_id)
                .ok_or_else(|| invalid(format!("server {} is not in any project", q.project_id)))?;
            if from.id == to_dist.id {
                return Err(invalid(format!("server {} is already in {}", q.project_id, to_dist.id)));
            }
            from.servers.retain(|s| s != &q.project_id);
            to_dist.servers.push(q.project_id.clone());
            // the old one first: a server is in one project at most
            store.save_dist(&from)?;
            store.save_dist(&to_dist)?;
            Ok(json!({ "from": from, "to": to_dist }))
        }
        "targets.add" => {
            // one more Paper backend behind the network's proxy
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                id: String,
                name: String,
                software: crate::project::Software,
                /// Backend whose files, folder rules and translations the new one starts with
                #[serde(default)]
                copy_from: Option<String>,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            if project.proxy().is_none() {
                return Err(invalid("only a network project has backends"));
            }
            let id = q.id.trim().to_owned();
            let mut target = crate::project::Target {
                id: id.clone(),
                name: q.name.trim().to_owned(),
                role: crate::project::Role::Backend,
                software: q.software,
                managed: Vec::new(),
            };
            if target.name.is_empty() {
                target.name = id.clone();
            }
            if let Some(from) = &q.copy_from {
                let src = project
                    .target(from)
                    .filter(|t| t.role == crate::project::Role::Backend)
                    .ok_or_else(|| invalid(format!("no backend {from} to copy")))?;
                target.managed = src.managed.clone();
                for item in &mut project.items {
                    let copies: Vec<_> = item
                        .placements
                        .iter()
                        .filter(|pl| &pl.target == from)
                        .map(|pl| crate::project::Placement { target: id.clone(), ..pl.clone() })
                        .collect();
                    item.placements.extend(copies);
                }
            }
            project.targets.push(target);
            project.validate()?;
            if let Some(from) = &q.copy_from {
                crate::l10n::copy_target(&store.project_dir(&project.id)?, from, &id)?;
            }
            store.save(&project)?;
            Ok(to(&project))
        }
        "targets.remove" => {
            // a backend leaves the network with its files and translations; the proxy stays
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                target_id: String,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            match project.target(&q.target_id).map(|t| t.role) {
                Some(crate::project::Role::Backend) => {}
                Some(_) => return Err(invalid("only a backend can be taken out")),
                None => return Err(Error::NotFound(format!("server {}", q.target_id))),
            }
            if project.targets.iter().filter(|t| t.role == crate::project::Role::Backend).count() < 2 {
                return Err(invalid("a network keeps at least one backend"));
            }
            project.targets.retain(|t| t.id != q.target_id);
            for item in &mut project.items {
                item.placements.retain(|pl| pl.target != q.target_id);
            }
            // items that were only on that server go with it
            project.items.retain(|i| !i.placements.is_empty());
            project.validate()?;
            store.save(&project)?;
            crate::l10n::drop_target(&store.project_dir(&project.id)?, &q.target_id)?;
            Ok(to(&project))
        }
        "dists.delete" => {
            let q: ByDist = params(p)?;
            let dist = store.load_dist(&q.dist_id)?;
            // its servers go to the trash with it
            for s in &dist.servers {
                let _ = store.trash_project(s);
            }
            store.trash_dist(&dist.id)?;
            Ok(json!({ "ok": true }))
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
        "publish.progress" => Ok(json!({ "text": *ctx.progress.lock().expect("progress lock") })),
        "publish.preview" => {
            let q: ByDist = params(p)?;
            let dist = store.load_dist(&q.dist_id)?;
            // compare with what the repository serves now (no network: with the local folder)
            // while a publish runs the folder is its own
            if let Some(storage) = &dist.storage
                && let Ok(gh) = ctx.github_client()
                && let Ok(_busy) = ctx.busy.try_lock()
            {
                let _ = crate::hosting::pull(&gh, storage, &store.dist_publish_dir(&dist)?);
            }
            let changes = export::preview_dist(store, &dist)?;
            let mut compat = Vec::new();
            for id in &dist.servers {
                if store.load(id).is_err() {
                    continue;
                }
                let (project, _) = ask_for_check(ctx, id)?;
                let issues = crate::compat::check(&project);
                let errors = issues.iter().filter(|i| i.level == crate::compat::Level::Error).count();
                if errors > 0 {
                    compat.push(json!({ "server": id, "serverName": project.name, "errors": errors }));
                }
            }
            Ok(json!({ "changes": changes, "compat": compat, "essentials": missing_essentials(ctx, &q.dist_id)? }))
        }
        "publish.history" => {
            let q: ByDist = params(p)?;
            let list: Vec<Value> = read_history(ctx, &q.dist_id)
                .into_iter()
                .map(|mut h| {
                    if let Some(o) = h.as_object_mut() {
                        o.remove("objects");
                    }
                    h
                })
                .collect();
            Ok(json!(list))
        }
        "publish.cleanup" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                dist_id: String,
                #[serde(default)]
                apply: bool,
            }
            let q: Q = params(p)?;
            cleanup(ctx, &q.dist_id, q.apply)
        }
        "publish.purgePrivate" => {
            let q: ByDist = params(p)?;
            purge_private(ctx, &q.dist_id)
        }
        m if m.starts_with("configs.") => configs_call(ctx, m, p),
        m if m.starts_with("work.") => work_call(ctx, m, p),
        "items.setPrivate" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
                private: bool,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            if q.private && store.dist_of(&project.id).is_none_or(|d| d.work.is_none()) {
                return Err(invalid("비공개 파일을 두려면 프로젝트 설정에서 작업 저장소를 먼저 정하세요."));
            }
            let item = project.items.iter_mut().find(|i| i.id == q.item_id).ok_or_else(|| Error::NotFound(q.item_id.clone()))?;
            if q.private && !matches!(item.source, ItemSource::Local { .. }) {
                return Err(invalid("직접 넣은 파일만 비공개로 둘 수 있어요."));
            }
            if q.private && item.placements.iter().any(|p| p.target == CLIENT) {
                return Err(invalid("플레이어에게 가는 파일은 비공개로 둘 수 없어요. 런처는 로그인 없이 받아야 해요."));
            }
            for n in item.notes.iter_mut().filter(|n| *n == own_file_note(item.private)) {
                *n = own_file_note(q.private).into();
            }
            item.private = q.private;
            store.save(&project)?;
            Ok(to(&project))
        }
        "modrinth.browse" => {
            let q: modrinth::Browse = params(p)?;
            Ok(ctx.modrinth.browse(&q)?)
        }
        "modrinth.tags" => {
            #[derive(Deserialize)]
            struct Q {
                kind: String,
            }
            let q: Q = params(p)?;
            Ok(ctx.modrinth.tags(&q.kind)?)
        }
        "modrinth.page" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                modrinth_id: String,
            }
            let q: Q = params(p)?;
            Ok(ctx.modrinth.project_page(&q.modrinth_id)?)
        }
        "modrinth.versionList" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                modrinth_id: String,
                #[serde(default)]
                loaders: Vec<String>,
                #[serde(default)]
                game_versions: Vec<String>,
            }
            let q: Q = params(p)?;
            Ok(ctx.modrinth.version_list(&q.modrinth_id, &q.loaders, &q.game_versions)?)
        }
        "modrinth.projects" => {
            #[derive(Deserialize)]
            struct Q {
                ids: Vec<String>,
            }
            let q: Q = params(p)?;
            let list = ctx.modrinth.projects(&q.ids)?;
            Ok(json!(list
                .iter()
                .map(|m| json!({ "id": m.id, "slug": m.slug, "title": m.title, "projectType": m.project_type, "iconUrl": m.icon_url }))
                .collect::<Vec<_>>()))
        }
        "modpack.inspect" | "modpack.create" | "modpack.put" | "modpack.remove" | "modpack.files" | "modpack.choose" => modpack_call(ctx, method, p),
        // the list, and how a server stands with each (with a `projectId`)
        "essentials.list" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: Option<String>,
            }
            let q: Q = params(p)?;
            let list = crate::essentials::list(store)?;
            let states = match q.project_id {
                Some(id) => crate::essentials::states(&store.load(&id)?, &list),
                None => Vec::new(),
            };
            let states: serde_json::Map<String, Value> = states.into_iter().map(|(e, s)| (e.id, json!(s))).collect();
            Ok(json!({ "list": list, "states": states }))
        }
        "essentials.save" => {
            #[derive(Deserialize)]
            struct Q {
                list: Vec<crate::essentials::Essential>,
            }
            let q: Q = params(p)?;
            Ok(to(&crate::essentials::save(store, q.list)?))
        }
        "essentials.without" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                ids: Vec<String>,
                without: bool,
            }
            let q: Q = params(p)?;
            let mut project = store.load(&q.project_id)?;
            project.without_essentials.retain(|id| !q.ids.contains(id));
            if q.without {
                project.without_essentials.extend(q.ids);
            }
            store.save(&project)?;
            Ok(to(&project))
        }
        m if m.starts_with("preload.") => preload_call(ctx, m, p),
        "items.addModrinth" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                modrinth_id: String,
                /// The version the admin picked on the project page (used where it fits)
                #[serde(default)]
                version_id: Option<String>,
                #[serde(default = "yes")]
                with_dependencies: bool,
                /// Add even though it conflicts with something already in the project
                #[serde(default)]
                confirm: bool,
                /// Where it goes when Modrinth's own word is not enough: a mod it calls optional on
                /// the server may do nothing for the others without it
                #[serde(default)]
                place: Option<classify::Place>,
            }
            fn yes() -> bool {
                true
            }
            let q: Q = params(p)?;
            let (project, out) = edit(ctx, &q.project_id, |project| {
                let had: std::collections::HashSet<String> = project.items.iter().map(|i| i.id.clone()).collect();
                let out = add_modrinth(ctx, project, &q.modrinth_id, q.version_id.clone(), q.with_dependencies)?;
                if let Some(place) = q.place
                    && let Some(at) = project.items.iter().position(|i| !had.contains(&i.id))
                    && let ItemSource::Modrinth { project_id, project_type, .. } = project.items[at].source.clone()
                {
                    // the first new item is the one asked for; its dependencies follow
                    let versions = ctx.modrinth.versions(&project_id, &project.minecraft)?;
                    let placements = classify::placed(project, &project_type, &versions, &project.items[at].placements, place);
                    project.items[at].placements = placements;
                }
                let save = out.conflicts.is_empty() || q.confirm;
                Ok((out, save))
            })?;
            if !out.conflicts.is_empty() && !q.confirm {
                // nothing saved: the screen asks first
                return Ok(json!({ "needsConfirm": true, "conflicts": out.conflicts }));
            }
            Ok(json!({
                "project": project, "added": out.added, "skipped": out.skipped,
                "optional": out.optional, "conflicts": out.conflicts,
            }))
        }
        "dotmods.list" => {
            let q: ById = params(p)?;
            let project = store.load(&q.project_id)?;
            let index = crate::dotmods::fetch()?;
            let list: Vec<Value> = index
                .mods
                .iter()
                .map(|m| {
                    let fits = m.newest(&project.minecraft);
                    let targets: Vec<String> = match fits {
                        Some(v) => crate::dotmods::placements(&project, m, v)?.into_iter().map(|p| p.target).collect(),
                        None => Vec::new(),
                    };
                    let games: std::collections::BTreeSet<&String> = m.versions.iter().flat_map(|v| &v.game_versions).collect();
                    Ok(json!({
                        "id": m.id, "title": m.title(), "name": m.name, "summary": m.summary, "license": m.license,
                        "version": fits.map(|v| v.version.clone()), "targets": targets, "gameVersions": games,
                        "here": crate::dotmods::item(&project, &m.id).is_some(),
                    }))
                })
                .collect::<Result<_>>()?;
            Ok(json!({ "mods": list, "page": crate::dotmods::PAGE }))
        }
        "items.addDot" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                id: String,
            }
            let q: Q = params(p)?;
            let index = crate::dotmods::fetch()?;
            let (project, out) = edit(ctx, &q.project_id, |project| {
                if crate::dotmods::item(project, &q.id).is_some() {
                    return Err(invalid("이미 들어 있어요."));
                }
                Ok((put_dot(ctx, project, &index, &q.id)?, true))
            })?;
            Ok(json!({ "project": project, "added": out.added, "skipped": out.skipped }))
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
            let v = ctx.modrinth.version(&q.version_id)?;
            let (project, out) =
                edit(ctx, &q.project_id, |project| Ok((set_version(ctx, project, &q.item_id, &q.target, &v)?, true)))?;
            Ok(json!({ "project": project, "added": out.added, "skipped": out.skipped, "conflicts": out.conflicts }))
        }
        "compat.check" => {
            let q: ById = params(p)?;
            let (project, online) = ask_for_check(ctx, &q.project_id)?;
            let issues = crate::compat::check(&project);
            Ok(json!({ "project": project, "issues": issues, "offline": !online }))
        }
        "compat.fix" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                fixes: Vec<crate::compat::Fix>,
            }
            let q: Q = params(p)?;
            let (project, (added, problems)) = edit(ctx, &q.project_id, |project| {
                let mut added = Vec::new();
                let mut problems = Vec::new();
                for fix in q.fixes.clone() {
                    match fix {
                        crate::compat::Fix::AddDependency { project_id, version_id } => {
                            if project.items.iter().any(|i| i.id == format!("modrinth:{project_id}")) {
                                continue;
                            }
                            match add_modrinth(ctx, project, &project_id, version_id, true) {
                                Ok(out) => {
                                    added.extend(out.added);
                                    problems.extend(out.skipped);
                                }
                                Err(e) => problems.push(json!({ "name": project_id, "reason": e.to_string() })),
                            }
                        }
                        crate::compat::Fix::Compatible { item_id, target } => {
                            match compatible_version(ctx, project, &item_id, &target) {
                                Ok(v) => {
                                    let out = set_version(ctx, project, &item_id, &target, &v)?;
                                    added.extend(out.added);
                                }
                                Err(e) => problems.push(json!({ "name": item_id, "reason": e.to_string() })),
                            }
                        }
                        crate::compat::Fix::PackBoth { project_id } => {
                            let listing = crate::modpack::listing(project, &store.project_dir(&project.id)?);
                            match (&mut project.modpack, listing) {
                                (Some(pack), Some(listing)) => pack.choose(&listing, &project_id, Some(crate::modpack::Side::Both))?,
                                _ => problems.push(json!({ "name": project_id, "reason": "모드팩 목록이 이 PC에 없어요. 같은 버전을 다시 넣어 주세요." })),
                            }
                        }
                        crate::compat::Fix::Remove { item_id } => project.items.retain(|i| i.id != item_id),
                    }
                }
                Ok(((added, problems), true))
            })?;
            let issues = crate::compat::check(&project);
            Ok(json!({ "project": project, "added": added, "problems": problems, "issues": issues }))
        }
        "items.checkUpdates" => {
            let q: ById = params(p)?;
            let project = store.load(&q.project_id)?;
            Ok(json!(check_updates(ctx, &project)?))
        }
        "items.applyUpdates" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct One {
                item_id: String,
                target: String,
                version_id: String,
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                updates: Vec<One>,
            }
            let q: Q = params(p)?;
            let ids: Vec<String> = q.updates.iter().filter(|u| !u.item_id.starts_with("dot:")).map(|u| u.version_id.clone()).collect();
            let versions = if ids.is_empty() { Vec::new() } else { ctx.modrinth.versions_by_id(&ids)? };
            let index = if ids.len() < q.updates.len() { Some(crate::dotmods::fetch()?) } else { None };
            let (project, (added, conflicts)) = edit(ctx, &q.project_id, |project| {
                // a Dot mod changes everywhere at once: its parts on both sides belong together
                let dot: std::collections::BTreeSet<String> = (project.items.iter())
                    .filter(|i| q.updates.iter().any(|u| u.item_id == i.id))
                    .filter_map(|i| match &i.source {
                        ItemSource::Dot { mod_id, .. } => Some(mod_id.clone()),
                        _ => None,
                    })
                    .collect();
                let mut added = Vec::new();
                let mut conflicts = Vec::new();
                for (id, index) in dot.iter().zip(index.iter().cycle()) {
                    added.extend(put_dot(ctx, project, index, id)?.added.into_iter().filter(|a| a["dependency"] == true));
                }
                for u in &q.updates {
                    let Some(v) = versions.iter().find(|v| v.id == u.version_id) else { continue };
                    let out = set_version(ctx, project, &u.item_id, &u.target, v)?;
                    added.extend(out.added);
                    conflicts.extend(out.conflicts);
                }
                Ok(((added, conflicts), true))
            })?;
            Ok(json!({ "project": project, "added": added, "conflicts": conflicts }))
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
                source: ItemSource::Local { path: q.path.clone(), version: None, mod_id: None },
                placements: vec![Placement {
                    target: q.target.unwrap_or_else(|| CLIENT.into()),
                    path: q.dest.unwrap_or(q.path),
                    sync: q.sync.unwrap_or_default(),
                    group: None,
                    file: None,
                }],
                notes: Vec::new(),
                private: false,
                based_on: None,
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
            let removed = project.items.iter().find(|i| i.id == q.item_id).map(|i| i.source.clone());
            let before = project.items.len();
            project.items.retain(|i| i.id != q.item_id);
            if project.items.len() == before {
                return Err(Error::NotFound(q.item_id));
            }
            store.save(&project)?;
            // jars and settings files were put there by the publisher: their copy goes too
            if let Some(ItemSource::Local { path, .. }) = removed {
                remove_own_copy(store, &project, &path)?;
            }
            Ok(to(&project))
        }
        "items.addJar" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                file_name: String,
                base64: String,
            }
            let q: Q = params(p)?;
            add_jar(store, &q.project_id, &q.file_name, &q.base64)
        }
        "files.put" => {
            // a file the admin picked on the screen, into the server's files/ folder
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                path: String,
                base64: String,
                /// Another file already has this name: store this one beside it, not over it
                #[serde(default)]
                keep_both: bool,
            }
            let q: Q = params(p)?;
            crate::check::check_path(&q.path).map_err(invalid)?;
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(q.base64.as_bytes())
                .map_err(|_| invalid("파일을 읽지 못했어요"))?;
            if bytes.len() > 200 * 1024 * 1024 {
                return Err(invalid("200MB보다 작은 파일만 넣을 수 있어요"));
            }
            let files = store.project_dir(&q.project_id)?.join(crate::store::FILES_DIR);
            let path = if q.keep_both { free_path(&files, &q.path, &bytes) } else { q.path };
            let target = files.join(&path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(crate::error::io("create folder", parent))?;
            }
            std::fs::write(&target, &bytes).map_err(crate::error::io("write", &target))?;
            Ok(json!({ "path": path, "size": bytes.len() }))
        }
        "media.status" => Ok(json!({
            "ffmpeg": crate::media::find_ffmpeg(store.root()).map(|p| p.display().to_string()),
            "canInstall": cfg!(windows),
            "source": crate::media::FFMPEG_ZIP,
        })),
        "media.installFfmpeg" => {
            let path = crate::media::install_ffmpeg(store.root())?;
            Ok(json!({ "ffmpeg": path.display().to_string() }))
        }
        "media.convert" => {
            // a video or GIF in files/ → an animated WebP next to it (files/launcher/…)
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                path: String,
                #[serde(rename = "use")]
                usage: crate::media::Use,
            }
            let q: Q = params(p)?;
            crate::check::check_path(&q.path).map_err(invalid)?;
            let ffmpeg = crate::media::find_ffmpeg(store.root()).ok_or_else(|| invalid("FFmpeg가 없어요"))?;
            let files = store.project_dir(&q.project_id)?.join(crate::store::FILES_DIR);
            let stem = q.path.rsplit('/').next().unwrap_or(&q.path);
            let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
            let suffix = match q.usage {
                crate::media::Use::Icon => "icon",
                crate::media::Use::Banner => "banner",
            };
            let out_path = format!("launcher/{stem}-{suffix}.webp");
            crate::check::check_path(&out_path).map_err(invalid)?;
            let size = crate::media::to_animated_webp(&ffmpeg, &files.join(&q.path), &files.join(&out_path), q.usage)?;
            Ok(json!({ "path": out_path, "size": size }))
        }
        "files.image" => {
            // a picture in files/, to show on the screen
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                path: String,
            }
            let q: Q = params(p)?;
            crate::check::check_path(&q.path).map_err(invalid)?;
            let file = store.project_dir(&q.project_id)?.join(crate::store::FILES_DIR).join(&q.path);
            let bytes = std::fs::read(&file).map_err(crate::error::io("read", &file))?;
            let mime = match crate::media::image_kind(&bytes) {
                _ if bytes.len() > 16 * 1024 * 1024 => return Err(invalid("이미지가 너무 커요")),
                Some(crate::media::ImageKind::Png) => "image/png",
                Some(crate::media::ImageKind::Jpeg) => "image/jpeg",
                Some(crate::media::ImageKind::Webp) => "image/webp",
                Some(crate::media::ImageKind::Gif) => "image/gif",
                None => return Err(invalid("이미지 파일이 아니에요")),
            };
            use base64::Engine as _;
            let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Ok(json!(format!("data:{mime};base64,{data}")))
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
                // Modrinth jars, and jars the admin put in themselves (files/jars/, no known license)
                let (license, own_version) = match &item.source {
                    ItemSource::Modrinth { license, .. } | ItemSource::Dot { license, .. } => (license.clone(), None),
                    ItemSource::Local { path, version, .. } if path.starts_with("jars/") && path.to_ascii_lowercase().ends_with(".jar") => {
                        (None, Some(version.clone().unwrap_or_default()))
                    }
                    ItemSource::Local { .. } => continue,
                };
                for pl in &item.placements {
                    let version = match (&pl.file, &own_version) {
                        (Some(file), _) if file.filename.to_ascii_lowercase().ends_with(".jar") => file.version_number.clone(),
                        (None, Some(v)) => v.clone(),
                        _ => continue,
                    };
                    let units: Vec<Value> = crate::l10n::units(&dir, &item.id, &pl.target)?
                        .iter()
                        .map(|u| json!({ "entry": u.entry, "mode": u.mode, "out": u.out, "translated": u.strings.len() }))
                        .collect();
                    list.push(json!({
                        "itemId": item.id, "name": item.name, "target": pl.target, "version": version,
                        "license": license, "patchAllowed": crate::l10n::license_allows_patch(license.as_deref()), "units": units,
                        "own": own_version.is_some(),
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
            let dir = store.project_dir(&q.project_id)?;
            // the license decides whether a patched copy may be published
            let (project, ()) = edit(ctx, &q.project_id, |project| {
                let missing = project.items.iter_mut().find(|i| i.id == q.item_id).and_then(|i| match &mut i.source {
                    ItemSource::Modrinth { project_id, license, .. } if license.is_none() => Some((project_id.clone(), license)),
                    _ => None,
                });
                let Some((id, slot)) = missing else { return Ok(((), false)) };
                let Ok(mp) = ctx.modrinth.project(&id) else { return Ok(((), false)) };
                *slot = Some(mp.license.map_or_else(|| "unknown".to_owned(), |l| l.id));
                Ok(((), true))
            })?;
            let (item, placement) = crate::l10n::find(&project, &q.item_id, &q.target)?;
            let jar = crate::l10n::item_jar(&dir, item, placement)?;
            let info = crate::l10n::scan(&jar)?;
            let license = match &item.source {
                ItemSource::Modrinth { license, .. } | ItemSource::Dot { license, .. } => license.clone(),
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
        "l10n.source" => {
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
            let (name, text) = crate::l10n::source_file(&project, &dir, &q.item_id, &q.target, &q.entry)?;
            Ok(json!({ "fileName": name, "text": text, "aiFile": crate::l10n::korean_file_name(&q.entry) }))
        }
        "l10n.import" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Q {
                project_id: String,
                item_id: String,
                target: String,
                entry: String,
                text: String,
            }
            let q: Q = params(p)?;
            if q.text.len() > 8 * 1024 * 1024 {
                return Err(invalid("8MB보다 작은 파일만 올릴 수 있어요"));
            }
            let project = store.load(&q.project_id)?;
            let dir = store.project_dir(&project.id)?;
            Ok(to(&crate::l10n::import(&project, &dir, &q.item_id, &q.target, &q.entry, &q.text)?))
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
            let q: ByDist = params(p)?;
            let dist = store.load_dist(&q.dist_id)?;
            Ok(json!({
                "problems": export::check_dist(store, &dist)?,
                "publishDir": store.dist_publish_dir(&dist)?.display().to_string(),
            }))
        }
        other => Err(invalid(format!("unknown method {other}"))),
    }
}

/// What adding a Modrinth project did
#[derive(Default)]
struct Added {
    added: Vec<Value>,
    skipped: Vec<Value>,
    /// Optional dependencies not in the project yet: { id, title }
    optional: Vec<Value>,
    /// { name, with }: pairs that refuse to run together
    conflicts: Vec<Value>,
}

/// Uses `pinned` on every destination its loaders fit (the admin's pick, or a dependency's
/// pinned version), when it supports the project's game version
fn pin_where_fits(project: &Project, project_type: &str, plan: &mut classify::Plan, pinned: &modrinth::Version) {
    if !pinned.game_versions.contains(&project.minecraft) {
        return;
    }
    let pack = project_type == "resourcepack" || project_type == "shader";
    for pl in &mut plan.placements {
        let fits = pack
            || loaders_for(project, &pl.target)
                .is_some_and(|l| pinned.loaders.iter().any(|x| l.contains(&x.as_str())));
        if fits && let Some(fresh) = classify::placement_for(project, project_type, &pl.target, pinned) {
            pl.path = fresh.path;
            pl.file = fresh.file;
        }
    }
}

/// Adds a Modrinth project and (when asked) its required dependencies, with the versions they
/// pin where those fit. Conflicts with items already in the project are reported, not refused.
fn add_modrinth(ctx: &Ctx, project: &mut Project, root: &str, root_version: Option<String>, with_deps: bool) -> Result<Added> {
    let mut out = Added::default();
    let mut queue = vec![(root.to_owned(), root_version, true)];
    let mut seen = std::collections::HashSet::new();
    let mut optional = Vec::new();
    while let Some((id, pinned, first)) = queue.pop() {
        if !seen.insert(id.clone()) || seen.len() > 30 {
            continue;
        }
        let mp = match ctx.modrinth.project(&id) {
            Ok(mp) => mp,
            Err(e) if first => return Err(e),
            Err(e) => {
                out.skipped.push(json!({ "name": id, "reason": e.to_string() }));
                continue;
            }
        };
        let item_id = format!("modrinth:{}", mp.id);
        // a dependency the modpack already brings
        if !first && project.modpack.as_ref().is_some_and(|m| m.has(&mp.id)) {
            continue;
        }
        if project.items.iter().any(|i| i.id == item_id) {
            if first {
                return Err(invalid(format!("{}은(는) 이미 들어 있어요.", mp.title)));
            }
            continue;
        }
        // a dependency whose versions cannot be read is skipped, not the whole add
        let versions = match ctx.modrinth.versions(&mp.id, &project.minecraft) {
            Ok(v) => v,
            Err(e) if first => return Err(e),
            Err(e) => {
                out.skipped.push(json!({ "name": mp.title, "reason": e.to_string() }));
                continue;
            }
        };
        let mut plan = match classify::plan(project, &mp, &versions) {
            Ok(plan) => plan,
            Err(e) if first => return Err(e),
            Err(e) => {
                out.skipped.push(json!({ "name": mp.title, "reason": e.to_string() }));
                continue;
            }
        };
        if let Some(vid) = &pinned {
            let pinned_version = versions.iter().find(|v| v.id == *vid).cloned().or_else(|| ctx.modrinth.version(vid).ok());
            if let Some(v) = pinned_version {
                pin_where_fits(project, &mp.project_type, &mut plan, &v);
            }
        }
        // what refuses to run with what is already there (both directions)
        for other in &project.items {
            let ItemSource::Modrinth { project_id: other_id, .. } = &other.source else { continue };
            let they_refuse = other.placements.iter().filter_map(|p| p.file.as_ref()).any(|f| {
                f.dependencies.iter().any(|d| d.kind == "incompatible" && d.project_id.as_deref() == Some(mp.id.as_str()))
            });
            if plan.incompatible.contains(other_id) || they_refuse {
                out.conflicts.push(json!({ "name": mp.title, "with": other.name }));
            }
        }
        if let Some(g) = plan.new_group.clone() {
            project.groups.push(g);
        }
        if with_deps {
            queue.extend(plan.required.iter().map(|(d, v)| (d.clone(), v.clone(), false)));
        }
        optional.extend(plan.optional.iter().cloned());
        out.added.push(json!({ "name": mp.title, "notes": plan.notes, "dependency": !first }));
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
            private: false,
            based_on: None,
        });
    }
    // optional dependencies worth offering: not in the project yet
    optional.sort();
    optional.dedup();
    optional.retain(|id| !project.items.iter().any(|i| i.id == format!("modrinth:{id}")));
    if !optional.is_empty()
        && let Ok(list) = ctx.modrinth.projects(&optional)
    {
        out.optional = list.iter().map(|m| json!({ "id": m.id, "title": m.title, "iconUrl": m.icon_url })).collect();
    }
    Ok(out)
}

/// Adds or updates a Dot mod, with the Modrinth mods it needs
fn put_dot(ctx: &Ctx, project: &mut Project, index: &crate::dotmods::Index, id: &str) -> Result<Added> {
    let mut out = Added::default();
    let needs = crate::dotmods::put(project, index, id)?;
    let name = crate::dotmods::item(project, id).map(|i| i.name.clone()).unwrap_or_default();
    out.added.push(json!({ "name": name, "notes": [], "dependency": false }));
    for dep in needs {
        if project.items.iter().any(|i| i.id == format!("modrinth:{dep}")) || project.modpack.as_ref().is_some_and(|m| m.has(&dep)) {
            continue;
        }
        match add_modrinth(ctx, project, &dep, None, true) {
            Ok(more) => {
                out.added.extend(more.added.into_iter().map(|mut a| {
                    a["dependency"] = json!(true);
                    a
                }));
                out.skipped.extend(more.skipped);
            }
            Err(e) => out.skipped.push(json!({ "name": dep, "reason": e.to_string() })),
        }
    }
    Ok(out)
}

/// Puts version `v` on one destination of an item, then adds the required dependencies the new
/// version brings and reports conflicts it has with the project
fn set_version(ctx: &Ctx, project: &mut Project, item_id: &str, target: &str, v: &modrinth::Version) -> Result<Added> {
    let snapshot = project.clone();
    let item = project
        .items
        .iter_mut()
        .find(|i| i.id == item_id)
        .ok_or_else(|| Error::NotFound(item_id.to_owned()))?;
    let ItemSource::Modrinth { project_id, project_type, .. } = &item.source else {
        return Err(invalid("not a Modrinth item"));
    };
    if v.project_id != *project_id {
        return Err(invalid("that version belongs to another project"));
    }
    let own_id = project_id.clone();
    let fresh = classify::placement_for(&snapshot, project_type, target, v).ok_or_else(|| invalid("that version has no file"))?;
    match item.placements.iter_mut().find(|pl| pl.target == target) {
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
    let mut out = Added::default();
    for d in &v.dependencies {
        let Some(dep) = d.project_id.as_deref() else { continue };
        if dep == own_id {
            continue;
        }
        let present = project.items.iter().find(|i| i.id == format!("modrinth:{dep}"));
        match (d.dependency_type.as_str(), present) {
            ("required", None) if project.modpack.as_ref().is_some_and(|m| m.has(dep)) => {}
            ("required", None) => match add_modrinth(ctx, project, dep, d.version_id.clone(), true) {
                Ok(more) => {
                    out.added.extend(more.added);
                    out.skipped.extend(more.skipped);
                }
                Err(e) => out.skipped.push(json!({ "name": dep, "reason": e.to_string() })),
            },
            ("incompatible", Some(other)) => {
                let name = project.items.iter().find(|i| i.id == item_id).map(|i| i.name.clone()).unwrap_or_default();
                out.conflicts.push(json!({ "name": name, "with": other.name }));
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The newest version of an item that fits a destination (game version and loader)
/// What the check needs to know from Modrinth, asked once and kept in the project: what files
/// support (projects saved before the check) and what the modpack's mods need. `false`: no
/// connection, the check works with what is there.
fn ask_for_check(ctx: &Ctx, id: &str) -> Result<(Project, bool)> {
    edit(ctx, id, |project| learn_for_check(ctx, project))
}

/// Whether there was a connection, and whether something was learned
fn learn_for_check(ctx: &Ctx, project: &mut Project) -> Result<(bool, bool)> {
    let versions = |ids: &[String]| -> Result<Vec<modrinth::Version>> {
        let lists = ids.chunks(100).map(|ids| ctx.modrinth.versions_by_id(ids)).collect::<Result<Vec<_>>>()?;
        Ok(lists.into_iter().flatten().collect())
    };
    let (mut changed, mut online) = (false, true);
    let missing = crate::compat::needs_metadata(project);
    if !missing.is_empty() {
        match versions(&missing) {
            Ok(all) => changed |= crate::compat::fill_metadata(project, &all),
            Err(_) => online = false,
        }
    }
    if project.modpack.as_ref().is_some_and(|m| m.needs.is_none())
        && let Some(listing) = crate::modpack::listing(project, &ctx.store.project_dir(&project.id)?)
    {
        let mut ids: Vec<String> = listing.files.iter().filter_map(|f| f.version_id.clone()).collect();
        ids.sort();
        ids.dedup();
        match versions(&ids) {
            Ok(all) => {
                project.modpack.as_mut().expect("checked above").learn_needs(&all);
                changed = true;
            }
            Err(_) => online = false,
        }
    }
    Ok((online, changed))
}

fn compatible_version(ctx: &Ctx, project: &Project, item_id: &str, target: &str) -> Result<modrinth::Version> {
    let item = project.items.iter().find(|i| i.id == item_id).ok_or_else(|| Error::NotFound(item_id.to_owned()))?;
    let ItemSource::Modrinth { project_id, project_type, .. } = &item.source else {
        return Err(invalid("not a Modrinth item"));
    };
    let versions = ctx.modrinth.versions(project_id, &project.minecraft)?;
    let pack = project_type == "resourcepack" || project_type == "shader";
    let loaders = if pack { Some(Vec::new()) } else { loaders_for(project, target) };
    let loaders = loaders.ok_or_else(|| invalid("이 서버에는 넣을 수 없어요"))?;
    classify::best(&versions, &loaders)
        .cloned()
        .ok_or_else(|| invalid(format!("{}: 게임 {}에 맞는 판이 없어요", item.name, project.minecraft)))
}

/// Newer versions of the Modrinth files in the project, one request per kind of destination
fn check_updates(ctx: &Ctx, project: &Project) -> Result<Vec<Value>> {
    // group the files by the loaders their destination runs
    let mut groups: std::collections::BTreeMap<Vec<String>, Vec<(&Item, &Placement)>> = Default::default();
    for item in &project.items {
        let ItemSource::Modrinth { project_type, .. } = &item.source else { continue };
        let pack = project_type == "resourcepack" || project_type == "shader";
        for pl in &item.placements {
            if pl.file.is_none() {
                continue;
            }
            let loaders: Vec<String> = if pack {
                Vec::new()
            } else {
                match loaders_for(project, &pl.target) {
                    Some(l) => l.iter().map(|s| (*s).to_owned()).collect(),
                    None => continue,
                }
            };
            groups.entry(loaders).or_default().push((item, pl));
        }
    }
    let mut out = Vec::new();
    for (loaders, list) in groups {
        let hashes: Vec<String> = list.iter().filter_map(|(_, pl)| pl.file.as_ref().map(|f| f.sha512.clone())).collect();
        let latest = ctx.modrinth.latest(&hashes, &loaders, std::slice::from_ref(&project.minecraft))?;
        for (item, pl) in list {
            let Some(file) = &pl.file else { continue };
            let Some(v) = latest.get(&file.sha512) else { continue };
            // only newer and only releases when the current one is a release
            if v.id == file.version_id || (file.version_type == "release" && v.version_type != "release") {
                continue;
            }
            out.push(json!({
                "itemId": item.id, "name": item.name, "target": pl.target,
                "from": file.version_number, "to": { "id": v.id, "versionNumber": v.version_number, "versionType": v.version_type, "datePublished": v.date_published },
            }));
        }
    }
    if project.items.iter().any(|i| matches!(i.source, ItemSource::Dot { .. })) {
        for (item, pl, from, v) in crate::dotmods::updates(project, &crate::dotmods::fetch()?) {
            out.push(json!({
                "itemId": item.id, "name": item.name, "target": pl.target, "from": from,
                "to": { "id": v.version, "versionNumber": v.version, "versionType": "release" },
            }));
        }
    }
    Ok(out)
}

fn to<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("serializes")
}

/// `path`, or `name-2.ext`, `name-3.ext`… when a file with other contents already has that name
fn free_path(files: &std::path::Path, path: &str, bytes: &[u8]) -> String {
    let (dir, name) = path.rsplit_once('/').map_or((String::new(), path), |(d, n)| (format!("{d}/"), n));
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let usable = |p: &str| match std::fs::read(files.join(p)) {
        Ok(there) => there == bytes,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    let mut candidate = path.to_owned();
    let mut n = 2;
    while !usable(&candidate) {
        candidate = format!("{dir}{stem}-{n}{ext}");
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two notices may use pictures that are both called `thumb.png`
    #[test]
    fn a_picture_with_a_taken_name_is_stored_beside_the_other() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&ctx, "projects.create", single("s")).unwrap();
        let put = |data: &str, keep: bool| {
            let q = json!({ "projectId": "s", "path": "launcher/thumb.png", "base64": data, "keepBoth": keep });
            call(&ctx, "files.put", q).unwrap()["path"].as_str().unwrap().to_owned()
        };
        assert_eq!(put("QUFB", true), "launcher/thumb.png");
        // the same picture again needs no second copy
        assert_eq!(put("QUFB", true), "launcher/thumb.png");
        assert_eq!(put("QkJC", true), "launcher/thumb-2.png");
        assert_eq!(put("Q0ND", true), "launcher/thumb-3.png");
        assert_eq!(put("QkJC", true), "launcher/thumb-2.png");
        // without it the file is replaced, as for the server icon
        assert_eq!(put("RERE", false), "launcher/thumb.png");
        let files = Store::at(tmp.path().to_path_buf()).project_dir("s").unwrap().join(crate::store::FILES_DIR);
        assert_eq!(std::fs::read(files.join("launcher/thumb.png")).unwrap(), b"DDD");
        assert_eq!(std::fs::read(files.join("launcher/thumb-2.png")).unwrap(), b"BBB");
    }

    fn single(id: &str) -> Value {
        json!({
            "distId": "dot", "id": id, "name": id, "minecraft": "26.3", "address": { "host": "play.example.com" },
            "layout": { "kind": "single", "software": { "name": "paper", "version": "26.3" } }
        })
    }

    fn github_ctx(dir: std::path::PathBuf, base: &str) -> Ctx {
        let mut ctx = Ctx::new(Store::at(dir));
        ctx.secrets = Box::new(crate::secrets::MemorySecrets::default());
        ctx.github = Endpoints {
            api: base.into(),
            uploads: base.into(),
            web: base.into(),
        };
        ctx
    }

    /// A required mod that is missing stops the publish once; "without it" is remembered per server
    #[test]
    fn publishing_asks_about_missing_required_mods() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        // no mod loader: nothing to ask
        call(&ctx, "projects.create", single("plain")).unwrap();
        assert_eq!(call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap()["ok"], true);
        let mut p = single("mod");
        p["loader"] = json!({ "type": "fabric", "version": "0.20.1" });
        call(&ctx, "projects.create", p).unwrap();
        let r = call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!(r["ok"], false);
        assert_eq!((r["essentials"][0]["server"].as_str(), r["essentials"][0]["missing"].as_array().unwrap().len()), (Some("mod"), 8));
        assert_eq!(call(&ctx, "publish.run", json!({ "distId": "dot", "withoutEssentials": true })).unwrap()["ok"], true);
        let ids: Vec<Value> = r["essentials"][0]["missing"].as_array().unwrap().iter().map(|e| e["id"].clone()).collect();
        call(&ctx, "essentials.without", json!({ "projectId": "mod", "ids": ids, "without": true })).unwrap();
        assert_eq!(call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap()["ok"], true);
        let l = call(&ctx, "essentials.list", json!({ "projectId": "mod" })).unwrap();
        assert_eq!(l["states"]["M4vJe1FJ"], "without");
    }

    /// Publishing a server with a modpack: every file by reference, nothing of the pack copied
    #[test]
    fn a_modpack_is_published_by_reference() {
        use crate::modpack::{self, tests as mp};
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        let mut p = single("cob");
        p["layout"]["software"]["name"] = json!("fabric");
        p["loader"] = json!({ "type": "fabric", "version": "0.16.0" });
        call(&ctx, "projects.create", p).unwrap();
        let mut project = ctx.store.load("cob").unwrap();
        let listing = modpack::read(std::io::Cursor::new(mp::mrpack("1.21.1", &[])), "v1").unwrap();
        modpack::put(&mut project, mp::pack(), &listing).unwrap();
        assert_eq!((project.minecraft.as_str(), project.loader.as_ref().unwrap().version.as_str()), ("1.21.1", "0.17.2"));
        ctx.store.save(&project).unwrap();
        // without the list on this PC publishing says what to do
        let r = call(&ctx, "publish.run", json!({ "distId": "dot", "withoutEssentials": true })).unwrap();
        assert_eq!(r["ok"], false);
        modpack::save_listing(&ctx.store.project_dir("cob").unwrap(), Some(&listing)).unwrap();
        let r = call(&ctx, "modpack.choose", json!({ "projectId": "cob", "key": "AANobbMI", "side": "none" })).unwrap();
        assert_eq!(r["project"]["modpack"]["choices"]["AANobbMI"], "none");
        let r = call(&ctx, "publish.run", json!({ "distId": "dot", "withoutEssentials": true })).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["published"]["servers"][0]["objectsWritten"], 0);
        let dir = std::path::PathBuf::from(r["published"]["dir"].as_str().unwrap());
        let read = |name: &Value| -> Value { serde_json::from_slice(&std::fs::read(dir.join(name.as_str().unwrap())).unwrap()).unwrap() };
        let client = read(&r["published"]["servers"][0]["clientManifest"]);
        let server = read(&r["published"]["servers"][0]["serverManifests"][0][1]);
        assert_eq!(client["archives"][0]["id"], "modpack");
        let find = |m: &Value, path: &str| m["files"].as_array().unwrap().iter().find(|f| f["path"] == path).cloned();
        assert_eq!(find(&server, "config/a.toml").unwrap()["sources"][0]["entry"], "overrides/config/a.toml");
        assert_eq!(find(&server, "config/a.toml").unwrap()["sync"], "update");
        assert!(find(&server, "resourcepacks/rp.zip").is_none() && find(&client, "resourcepacks/rp.zip").is_some());
        assert!(find(&client, "mods/sodium.jar").is_none());
        assert_eq!(server["loader"], json!({ "type": "fabric", "version": "0.17.2" }));
        // taken out again
        let r = call(&ctx, "modpack.remove", json!({ "projectId": "cob" })).unwrap();
        assert!(r["project"]["modpack"].is_null());
    }

    #[test]
    fn own_jars_can_be_translated_too() {
        use base64::Engine as _;
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "도트" })).unwrap();
        let mut p = single("solo");
        p["loader"] = json!({ "type": "fabric", "version": "0.20.1" });
        call(&ctx, "projects.create", p).unwrap();
        let bytes = crate::jar::tests::jar(&[
            ("fabric.mod.json", r#"{"id":"hud","name":"Mini HUD","version":"2.0","environment":"client"}"#),
            ("assets/hud/lang/en_us.json", r#"{"hud.fps":"FPS: %s","hud.title":"Mini HUD"}"#),
        ]);
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        call(&ctx, "items.addJar", json!({ "projectId": "solo", "fileName": "hud-2.0.jar", "base64": b64 })).unwrap();
        let item = "local:jars/hud-2.0.jar";

        let overview = call(&ctx, "l10n.overview", json!({ "projectId": "solo" })).unwrap();
        let own = overview.as_array().unwrap().iter().find(|o| o["itemId"] == item).unwrap();
        assert_eq!((own["version"].as_str(), own["own"].as_bool()), (Some("2.0"), Some(true)));
        let scan = call(&ctx, "l10n.scan", json!({ "projectId": "solo", "itemId": item, "target": "client" })).unwrap();
        let entry = scan["info"]["candidates"][0]["entry"].as_str().unwrap().to_owned();
        assert_eq!(entry, "assets/hud/lang/en_us.json");
        let at = json!({ "projectId": "solo", "itemId": item, "target": "client", "entry": entry });
        let src = call(&ctx, "l10n.source", at.clone()).unwrap();
        assert!(src["text"].as_str().unwrap().contains("FPS: %s"));
        assert_eq!(src["aiFile"], "ko_kr.json");
        let mut q = at.clone();
        q["text"] = json!(r#"{"hud.fps":"초당 프레임: %s","hud.title":"Mini HUD"}"#);
        let imported = call(&ctx, "l10n.import", q).unwrap();
        assert_eq!(imported["strings"], json!({ "hud.fps": "초당 프레임: %s" }));
        // no known license: writing into a copy needs the admin's word
        let mut unit = json!({ "entry": entry, "format": "json", "mode": "patch", "out": "assets/hud/lang/ko_kr.json", "permission": false, "strings": imported["strings"] });
        assert!(call(&ctx, "l10n.save", json!({ "projectId": "solo", "itemId": item, "target": "client", "unit": unit.clone() })).is_err());
        unit["permission"] = json!(true);
        call(&ctx, "l10n.save", json!({ "projectId": "solo", "itemId": item, "target": "client", "unit": unit })).unwrap();
        // publishing writes the Korean into a copy of the own jar
        let project = ctx.store.load("solo").unwrap();
        let out = crate::l10n::output(&project, &ctx.store.project_dir("solo").unwrap()).unwrap_or_else(|p| panic!("{p:?}"));
        let patched = out.patched.get(&(item.to_owned(), "client".to_owned())).expect("patched jar");
        assert!(crate::l10n::read_entry(patched, "assets/hud/lang/ko_kr.json").unwrap().contains("초당 프레임"));
        assert!(crate::l10n::read_entry(patched, "fabric.mod.json").is_ok());
    }

    #[test]
    fn servers_move_between_projects_and_backends_come_and_go() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "도트" })).unwrap();
        call(&ctx, "dists.create", json!({ "id": "other", "name": "다른 곳" })).unwrap();
        call(&ctx, "projects.create", single("solo")).unwrap();
        // moving
        assert!(call(&ctx, "projects.move", json!({ "projectId": "solo", "toDistId": "dot" })).is_err());
        let r = call(&ctx, "projects.move", json!({ "projectId": "solo", "toDistId": "other" })).unwrap();
        assert_eq!((r["from"]["servers"].clone(), r["to"]["servers"].clone()), (json!([]), json!(["solo"])));
        assert_eq!(ctx.store.dist_of("solo").unwrap().id, "other");
        assert!(call(&ctx, "projects.move", json!({ "projectId": "nope", "toDistId": "dot" })).is_err());
        // a single server has no backends
        let paper = json!({ "name": "paper", "version": "26.3" });
        assert!(call(&ctx, "targets.add", json!({ "projectId": "solo", "id": "b", "name": "B", "software": paper })).is_err());

        let net = json!({
            "distId": "dot", "id": "net", "name": "네트워크", "minecraft": "26.3", "address": { "host": "play.example.com" },
            "layout": { "kind": "network", "proxyVersion": "3.4.0", "backends": [
                { "id": "lobby", "name": "로비", "software": paper }
            ] }
        });
        call(&ctx, "projects.create", net).unwrap();
        let mut project = ctx.store.load("net").unwrap();
        project.targets.iter_mut().find(|t| t.id == "lobby").unwrap().managed = vec!["plugins".into()];
        let place = |target: &str| crate::project::Placement {
            target: target.into(),
            path: "plugins/x.jar".into(),
            sync: Default::default(),
            group: None,
            file: None,
        };
        let local = |id: &str, places: Vec<crate::project::Placement>| crate::project::Item {
            id: id.into(),
            name: id.into(),
            source: ItemSource::Local { path: "jars/x.jar".into(), version: None, mod_id: None },
            placements: places,
            notes: Vec::new(),
            private: false,
            based_on: None,
        };
        project.items = vec![local("local:jars/x.jar", vec![place("lobby")]), local("local:jars/p.jar", vec![place("proxy")])];
        ctx.store.save(&project).unwrap();
        let dir = ctx.store.project_dir("net").unwrap();
        let unit_dir = dir.join(crate::l10n::TRANSLATIONS_DIR).join("local_jars_x.jar");
        std::fs::create_dir_all(&unit_dir).unwrap();
        std::fs::write(unit_dir.join("lobby.json"), r#"{"units":[]}"#).unwrap();

        // adding, copying the lobby
        let bad = json!({ "projectId": "net", "id": "proxy", "name": "x", "software": paper });
        assert!(call(&ctx, "targets.add", bad).is_err());
        let velocity = json!({ "projectId": "net", "id": "v2", "name": "x", "software": { "name": "velocity", "version": "3.4.0" } });
        assert!(call(&ctx, "targets.add", velocity).is_err());
        let p = call(&ctx, "targets.add", json!({ "projectId": "net", "id": "survival", "name": "야생", "software": paper, "copyFrom": "lobby" })).unwrap();
        let survival = p["targets"].as_array().unwrap().iter().find(|t| t["id"] == "survival").unwrap().clone();
        assert_eq!((survival["role"].as_str(), survival["managed"].clone()), (Some("backend"), json!(["plugins"])));
        let x = p["items"].as_array().unwrap().iter().find(|i| i["id"] == "local:jars/x.jar").unwrap().clone();
        assert_eq!(x["placements"].as_array().unwrap().len(), 2);
        assert!(unit_dir.join("survival.json").is_file());
        call(&ctx, "targets.add", json!({ "projectId": "net", "id": "empty", "name": "", "software": paper })).unwrap();

        // removing
        assert!(call(&ctx, "targets.remove", json!({ "projectId": "net", "targetId": "proxy" })).is_err());
        call(&ctx, "targets.remove", json!({ "projectId": "net", "targetId": "lobby" })).unwrap();
        let p = call(&ctx, "targets.remove", json!({ "projectId": "net", "targetId": "survival" })).unwrap();
        // the item only those two had is gone, the proxy's stays
        let ids: Vec<_> = p["items"].as_array().unwrap().iter().map(|i| i["id"].clone()).collect();
        assert_eq!(ids, [json!("local:jars/p.jar")]);
        assert!(!unit_dir.exists());
        // the last backend stays
        assert!(call(&ctx, "targets.remove", json!({ "projectId": "net", "targetId": "empty" })).is_err());
    }

    #[test]
    fn own_jars_go_where_they_belong() {
        use base64::Engine as _;
        let b64 = |bytes: Vec<u8>| base64::engine::general_purpose::STANDARD.encode(bytes);
        let jar = crate::jar::tests::jar;
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "도트" })).unwrap();
        let net = json!({
            "distId": "dot", "id": "net", "name": "네트워크", "minecraft": "26.3",
            "loader": { "type": "fabric", "version": "0.20.1" },
            "address": { "host": "play.example.com" },
            "layout": { "kind": "network", "proxyVersion": "3.4.0", "backends": [
                { "id": "lobby", "name": "로비", "software": { "name": "paper", "version": "26.3" } }
            ] }
        });
        let created = call(&ctx, "projects.create", net).unwrap();
        let proxy = created["targets"].as_array().unwrap().iter().find(|t| t["role"] == "proxy").unwrap()["id"].as_str().unwrap().to_owned();
        let add = |name: &str, bytes: Vec<u8>| call(&ctx, "items.addJar", json!({ "projectId": "net", "fileName": name, "base64": b64(bytes) }));

        let mod_v1 = jar(&[("fabric.mod.json", r#"{"id":"sodium","name":"Sodium","version":"0.6.1","environment":"client"}"#)]);
        let r = add("sodium-0.6.1.jar", mod_v1).unwrap();
        assert_eq!(r["targets"], json!(["client"]));
        assert_eq!(r["version"], "0.6.1");
        let r = add("LuckPerms.jar", jar(&[("plugin.yml", "name: LuckPerms\nversion: 5.5\n")])).unwrap();
        assert_eq!(r["targets"], json!(["lobby"]));
        let r = add("tab-velocity.jar", jar(&[("velocity-plugin.json", r#"{"id":"tab","name":"TAB","version":"5.0"}"#)])).unwrap();
        assert_eq!(r["targets"], json!([proxy]));
        // a forge mod has no place in a fabric project; nothing that is not a mod or plugin either
        assert!(add("jei.jar", jar(&[("META-INF/mods.toml", "[[mods]]\nmodId=\"jei\"\n")])).is_err());
        assert!(add("notes.jar", jar(&[("a.txt", "x")])).is_err());

        let files = ctx.store.project_dir("net").unwrap().join("files/jars");
        assert!(files.join("sodium-0.6.1.jar").is_file());
        // the same mod again: a new version of the same item, the old copy goes
        let mod_v2 = jar(&[("fabric.mod.json", r#"{"id":"sodium","name":"Sodium","version":"0.6.2","environment":"client"}"#)]);
        let r = add("sodium-0.6.2.jar", mod_v2).unwrap();
        assert_eq!(r["replaced"]["from"], "0.6.1");
        let items = r["project"]["items"].as_array().unwrap();
        assert_eq!(items.iter().filter(|i| i["name"] == "Sodium").count(), 1);
        let sodium = items.iter().find(|i| i["name"] == "Sodium").unwrap();
        assert_eq!(sodium["source"]["version"], "0.6.2");
        assert_eq!(sodium["source"]["modId"], "fabric:sodium");
        assert_eq!(sodium["placements"][0]["path"], "mods/sodium-0.6.2.jar");
        assert!(!files.join("sodium-0.6.1.jar").exists() && files.join("sodium-0.6.2.jar").is_file());
        // taken out of the client by hand: the next version stays on the server only
        let both = |v: &str| jar(&[("fabric.mod.json", &format!(r#"{{"id":"phone","name":"Phone","version":"{v}","environment":"*"}}"#))]);
        call(&ctx, "projects.create", json!({
            "distId": "dot", "id": "one", "name": "하나", "minecraft": "1.21.1",
            "loader": { "type": "fabric", "version": "0.19.5" }, "address": { "host": "play.example.com" },
            "layout": { "kind": "single", "software": { "name": "fabric", "version": "1.21.1" } }
        }))
        .unwrap();
        let put = |v: &str| call(&ctx, "items.addJar", json!({ "projectId": "one", "fileName": format!("phone-{v}.jar"), "base64": b64(both(v)) })).unwrap();
        let first = put("0.1.0");
        assert_eq!(first["targets"].as_array().unwrap().len(), 2);
        let mut p = ctx.store.load("one").unwrap();
        p.items[0].placements.retain(|pl| pl.target != CLIENT);
        ctx.store.save(&p).unwrap();
        let next = put("0.2.0");
        assert_eq!(next["targets"].as_array().unwrap().len(), 1);
        assert_ne!(next["targets"][0], CLIENT);
        // removing the item removes the copy
        let id = sodium["id"].as_str().unwrap().to_owned();
        call(&ctx, "items.remove", json!({ "projectId": "net", "itemId": id })).unwrap();
        assert!(!files.join("sodium-0.6.2.jar").exists());
        // the manifest tells players the name, version and id
        let p = ctx.store.load("net").unwrap();
        let lp = p.items.iter().find(|i| i.name == "LuckPerms").unwrap();
        assert!(matches!(&lp.source, ItemSource::Local { version: Some(v), mod_id: Some(m), .. } if v == "5.5" && m == "plugin:LuckPerms"));
    }

    #[test]
    fn a_project_holds_several_servers() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "도트" })).unwrap();
        assert!(call(&ctx, "dists.create", json!({ "id": "dot", "name": "again" })).is_err());
        let net = json!({
            "distId": "dot", "id": "dot-network", "name": "도트 네트워크", "minecraft": "26.3",
            "loader": { "type": "fabric", "version": "0.20.1" },
            "address": { "host": "play.example.com" },
            "layout": { "kind": "network", "proxyVersion": "3.4.0", "backends": [
                { "id": "lobby", "name": "로비", "software": { "name": "paper", "version": "26.3" } }
            ] }
        });
        let created = call(&ctx, "projects.create", net.clone()).unwrap();
        assert_eq!(created["targets"].as_array().unwrap().len(), 2);
        assert!(call(&ctx, "projects.create", net).is_err());
        call(&ctx, "projects.create", single("survival")).unwrap();
        let list = call(&ctx, "dists.list", json!({})).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(list[0]["servers"].as_array().unwrap().len(), 2);

        let mut project = created.clone();
        project["name"] = json!("새 이름");
        call(&ctx, "projects.save", json!({ "project": project })).unwrap();
        assert_eq!(
            call(&ctx, "projects.get", json!({ "projectId": "dot-network" })).unwrap()["name"],
            "새 이름"
        );
        assert_eq!(
            call(&ctx, "projects.get", json!({ "projectId": "../x" })).unwrap_err()["kind"],
            "invalid"
        );

        // one distribution.json with both servers, in project order
        let r = call(&ctx, "publish.run", json!({ "distId": "dot", "withoutEssentials": true })).unwrap();
        // the progress line is only there while a publish runs
        assert_eq!(call(&ctx, "publish.progress", json!({})).unwrap()["text"], Value::Null);
        assert_eq!(r["ok"], true, "{r}");
        let dist = ctx.store.load_dist("dot").unwrap();
        let out = ctx.store.dist_publish_dir(&dist).unwrap();
        let doc: Value = serde_json::from_slice(&std::fs::read(out.join("distribution.json")).unwrap()).unwrap();
        let ids: Vec<&str> = doc["servers"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["dot-network", "survival"]);
        assert_eq!(doc["id"], "dot");

        // reordering and leaving a server out of the project changes the launcher list
        let mut d = call(&ctx, "dists.get", json!({ "distId": "dot" })).unwrap();
        d["servers"] = json!(["survival"]);
        call(&ctx, "dists.save", json!({ "dist": d.clone() })).unwrap();
        d["servers"] = json!(["survival", "stranger"]);
        assert!(call(&ctx, "dists.save", json!({ "dist": d })).is_err());
        call(&ctx, "publish.run", json!({ "distId": "dot", "withoutEssentials": true })).unwrap();
        let doc: Value = serde_json::from_slice(&std::fs::read(out.join("distribution.json")).unwrap()).unwrap();
        assert_eq!(doc["servers"].as_array().unwrap().len(), 1);

        // duplicate a server, then move it and the whole project to the trash
        let copy = call(&ctx, "projects.duplicate", json!({ "distId": "dot", "projectId": "survival", "newId": "survival-2", "newName": "야생 2" })).unwrap();
        assert_eq!(copy["name"], "야생 2");
        assert!(call(&ctx, "projects.duplicate", json!({ "distId": "dot", "projectId": "survival", "newId": "survival-2", "newName": "x" })).is_err());
        let d = call(&ctx, "projects.delete", json!({ "distId": "dot", "projectId": "survival-2" })).unwrap();
        assert_eq!(d["servers"], json!(["survival"]));
        assert!(tmp.path().join("trash/servers").read_dir().unwrap().next().is_some());
        call(&ctx, "dists.delete", json!({ "distId": "dot" })).unwrap();
        // the project is gone; the server left out of it earlier stands on its own (migrate)
        let list = call(&ctx, "dists.list", json!({})).unwrap();
        assert!(list.as_array().unwrap().iter().all(|d| d["id"] != "dot"));
    }

    #[test]
    fn preview_and_history_show_what_a_publish_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "도트" })).unwrap();
        call(&ctx, "projects.create", single("lobby")).unwrap();
        let dir = ctx.store.project_dir("lobby").unwrap();
        std::fs::write(dir.join("files/options.txt"), "lang:ko_kr\n").unwrap();
        call(&ctx, "items.addLocal", json!({ "projectId": "lobby", "path": "options.txt" })).unwrap();
        // nothing published yet: the server is new
        let pre = call(&ctx, "publish.preview", json!({ "distId": "dot" })).unwrap();
        assert_eq!(pre["changes"][0]["status"], "new");
        assert_eq!(call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap()["ok"], true);
        // the file changes: the preview and the publish say so, by name
        std::fs::write(dir.join("files/options.txt"), "lang:en_us\n").unwrap();
        let pre = call(&ctx, "publish.preview", json!({ "distId": "dot" })).unwrap();
        assert_eq!(pre["changes"][0]["status"], "changed");
        assert_eq!(pre["changes"][0]["changes"][0]["kind"], "updated");
        assert_eq!(pre["changes"][0]["changes"][0]["name"], "options.txt");
        let run = call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!(run["changes"][0]["changes"][0]["kind"], "updated");
        let history = call(&ctx, "publish.history", json!({ "distId": "dot" })).unwrap();
        assert_eq!(history.as_array().unwrap().len(), 2);
        assert_eq!(history[0]["summary"]["updated"], 1);
        // the old options.txt is still kept: the previous publish may be needed again
        let c = call(&ctx, "publish.cleanup", json!({ "distId": "dot" })).unwrap();
        assert_eq!(c["count"], 0);
    }

    #[test]
    fn servers_from_before_projects_become_projects() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::at(tmp.path().to_path_buf());
        let ctx = Ctx::new(store.clone());
        call(&ctx, "dists.create", json!({ "id": "tmp", "name": "tmp" })).unwrap();
        call(&ctx, "projects.create", single("old").as_object().cloned().map(|mut m| {
            m.insert("distId".into(), json!("tmp"));
            Value::Object(m)
        }).unwrap()).unwrap();
        // as an older Publisher left it: no project, storage on the server
        std::fs::remove_dir_all(store.dist_dir("tmp").unwrap()).unwrap();
        let mut old = store.load("old").unwrap();
        old.storage = Some(crate::hosting::Storage::GitHub {
            owner: "o".into(),
            repo: "r".into(),
            branch: "main".into(),
            release: "dot-files".into(),
        });
        store.save(&old).unwrap();

        let info = call(&ctx, "app.info", json!({})).unwrap();
        assert_eq!(info["migrated"], json!(["old"]));
        let d = store.load_dist("old").unwrap();
        assert_eq!(d.servers, ["old"]);
        assert!(d.storage.is_some());
        assert!(store.dist_publish_dir(&d).unwrap().ends_with("projects/old/publish") || d.publish_dir.contains("publish"));
        assert!(store.load("old").unwrap().storage.is_none());
        assert_eq!(call(&ctx, "app.info", json!({})).unwrap()["migrated"], json!([]));
    }

    #[test]
    fn publishes_to_github_releases_and_pages() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake::default()));
        let base = crate::hosting::tests::serve(fake.clone(), "test-token-123");
        let tmp = tempfile::tempdir().unwrap();
        let ctx = github_ctx(tmp.path().to_path_buf(), &base);

        call(&ctx, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&ctx, "projects.create", single("dot")).unwrap();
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
        let mut d = call(&ctx, "dists.get", json!({ "distId": "dot" })).unwrap();
        d["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&ctx, "dists.save", json!({ "dist": d })).unwrap();

        let r = call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap();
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
            let client_name = r["published"]["servers"][0]["clientManifest"].as_str().unwrap();
            let client: Value = serde_json::from_slice(&f.files[client_name]).unwrap();
            let url = client["files"][0]["sources"][0]["url"].as_str().unwrap();
            assert!(
                url.starts_with("https://github.com/o/r/releases/download/dot-files/"),
                "{url}"
            );
            assert!(f.assets.contains_key(url.rsplit('/').next().unwrap()));
        }

        // a notice goes to the repository at once, and distribution.json learns its address
        let commits = fake.lock().unwrap().commits;
        let saved = call(
            &ctx,
            "notices.save",
            json!({ "projectId": "dot", "notice": { "title": "점검 안내", "body": "# 점검\n\n오늘 밤" } }),
        )
        .unwrap();
        assert_eq!(saved["sync"]["published"], "github", "{saved}");
        let id = saved["saved"]["id"].as_str().unwrap().to_owned();
        {
            let f = fake.lock().unwrap();
            assert_eq!(f.commits, commits + 1);
            let index: Value = serde_json::from_slice(&f.files["notices/dot/notices.json"]).unwrap();
            assert_eq!(index["items"][0]["title"], "점검 안내");
            assert!(f.files.contains_key(&format!("notices/dot/{id}.md")));
            let doc: Value = serde_json::from_slice(&f.files["distribution.json"]).unwrap();
            assert_eq!(doc["servers"][0]["notices"]["url"], "notices/dot/notices.json");
            assert!(f.files.contains_key(".publisher/projects/dot/servers/dot/notices.json"));
        }
        let removed = call(&ctx, "notices.remove", json!({ "projectId": "dot", "id": id })).unwrap();
        assert_eq!(removed["notices"]["items"].as_array().unwrap().len(), 0);
        {
            let f = fake.lock().unwrap();
            let doc: Value = serde_json::from_slice(&f.files["distribution.json"]).unwrap();
            assert!(doc["servers"][0].get("notices").is_none());
        }

        // a server that is not in the project leaves the hosted distribution.json
        {
            let mut f = fake.lock().unwrap();
            let mut dist: Value = serde_json::from_slice(&f.files["distribution.json"]).unwrap();
            let mut other = dist["servers"][0].clone();
            other["id"] = json!("other");
            dist["servers"].as_array_mut().unwrap().push(other);
            f.files
                .insert("distribution.json".into(), serde_json::to_vec(&dist).unwrap());
        }
        let r = call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!(r["uploaded"]["filesUploaded"], 0);
        assert_eq!(r["uploaded"]["filesKept"], 1);
        let f = fake.lock().unwrap();
        let dist: Value = serde_json::from_slice(&f.files["distribution.json"]).unwrap();
        assert_eq!(dist["servers"].as_array().unwrap().len(), 1);
        drop(f);
        call(&ctx, "github.disconnect", json!({})).unwrap();
        assert!(call(&ctx, "publish.run", json!({ "distId": "dot" })).is_err());
        // a saved notice stays saved even when the upload cannot run
        let saved = call(&ctx, "notices.save", json!({ "projectId": "dot", "notice": { "title": "x" } })).unwrap();
        assert_eq!(saved["sync"]["published"], "failed");
        assert_eq!(saved["notices"]["items"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn creates_a_repository_and_restores_projects_after_a_reinstall() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake::default()));
        let base = crate::hosting::tests::serve(fake.clone(), "tok-1");
        let tmp = tempfile::tempdir().unwrap();
        let ctx = github_ctx(tmp.path().join("pc1"), &base);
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

        call(&ctx, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&ctx, "projects.create", single("lobby")).unwrap();
        call(&ctx, "projects.create", single("wild")).unwrap();
        let mut d = call(&ctx, "dists.get", json!({ "distId": "dot" })).unwrap();
        d["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&ctx, "dists.save", json!({ "dist": d })).unwrap();
        let dir = ctx.store.project_dir("wild").unwrap();
        std::fs::create_dir_all(dir.join("translations/modrinth_x")).unwrap();
        std::fs::write(dir.join("translations/modrinth_x/client.json"), "{\"units\":[]}").unwrap();
        call(&ctx, "notices.save", json!({ "projectId": "wild", "notice": { "title": "야생 초기화" } })).unwrap();
        assert_eq!(call(&ctx, "publish.run", json!({ "distId": "dot" })).unwrap()["ok"], true);
        {
            let f = fake.lock().unwrap();
            assert!(f.files.contains_key(".publisher/projects/dot/dot-distribution.json"));
            assert!(f.files.contains_key(".publisher/projects/dot/servers/wild/dot-project.json"));
            let kept: Value =
                serde_json::from_slice(&f.files[".publisher/projects/dot/servers/wild/dot-project.json"]).unwrap();
            assert!(kept.get("storage").is_none());
        }

        // another install: nothing local, the repository still has the project
        let ctx2 = github_ctx(tmp.path().join("pc2"), &base);
        call(&ctx2, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        let found = call(&ctx2, "github.remoteProjects", json!({ "owner": "o", "repo": "r" })).unwrap();
        assert_eq!(found["projects"][0]["id"], "dot");
        assert_eq!(found["projects"][0]["servers"].as_array().unwrap().len(), 2);
        assert_eq!(found["projects"][0]["here"], false);
        let back = call(
            &ctx2,
            "github.importProject",
            json!({ "owner": "o", "repo": "r", "branch": "main", "id": "dot" }),
        )
        .unwrap();
        assert_eq!(back["storage"]["repo"], "r");
        assert_eq!(back["servers"], json!(["lobby", "wild"]));
        let wild = ctx2.store.project_dir("wild").unwrap();
        assert!(wild.join("translations/modrinth_x/client.json").is_file());
        assert_eq!(
            call(&ctx2, "notices.list", json!({ "projectId": "wild" })).unwrap()["items"][0]["title"],
            "야생 초기화"
        );
        assert!(
            call(
                &ctx2,
                "github.importProject",
                json!({ "owner": "o", "repo": "r", "branch": "main", "id": "dot" })
            )
            .is_err()
        );
        assert_eq!(call(&ctx2, "publish.run", json!({ "distId": "dot" })).unwrap()["ok"], true);
    }

    fn jar(name: &str, version: &str, padding: usize) -> String {
        use base64::Engine as _;
        use std::io::Write as _;
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        z.start_file("plugin.yml", stored).unwrap();
        z.write_all(format!("name: {name}\nversion: {version}\nmain: a.B\n").as_bytes()).unwrap();
        z.start_file("pad.bin", stored).unwrap();
        z.write_all(&vec![7u8; padding]).unwrap();
        base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap().into_inner())
    }

    /// Two PCs on one work repository: saving, going on elsewhere, and not losing either side
    #[test]
    fn work_goes_on_at_another_pc() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake { created: true, ..Default::default() }));
        let base = crate::hosting::tests::serve(fake.clone(), "tok-1");
        let tmp = tempfile::tempdir().unwrap();
        let a = github_ctx(tmp.path().join("a"), &base);
        let b = github_ctx(tmp.path().join("b"), &base);
        for c in [&a, &b] {
            call(c, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        }
        call(&a, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&a, "projects.create", single("lobby")).unwrap();
        // a jar larger than what goes into a commit, a small file with a Korean name, a large listing
        call(&a, "items.addJar", json!({ "projectId": "lobby", "fileName": "Paid-1.0.jar", "base64": jar("Paid", "1.0", 700_000) })).unwrap();
        let dir = a.store.project_dir("lobby").unwrap();
        std::fs::create_dir_all(dir.join("files/설정")).unwrap();
        std::fs::write(dir.join("files/설정/안내 말.txt"), "안녕").unwrap();
        std::fs::create_dir_all(dir.join("translations/x")).unwrap();
        std::fs::write(dir.join("translations/x/client.json"), vec![b' '; 1_200_000]).unwrap();

        assert_eq!(call(&a, "work.status", json!({ "distId": "dot" })).unwrap(), Value::Null);
        // the public repository is refused
        assert!(call(&a, "work.set", json!({ "distId": "dot", "owner": "o", "repo": "r" })).is_err());
        assert_eq!(call(&a, "work.create", json!({ "repo": "w" })).unwrap()["name"], "w");
        call(&a, "work.set", json!({ "distId": "dot", "owner": "o", "repo": "w" })).unwrap();
        let stand = |c: &Ctx| call(c, "work.status", json!({ "distId": "dot", "ask": true })).unwrap()["standing"].as_str().unwrap().to_owned();
        assert_eq!(stand(&a), "unsaved");
        assert_eq!(call(&a, "work.save", json!({ "distId": "dot" })).unwrap()["standing"], "same");
        assert_eq!(stand(&a), "same");
        {
            let f = fake.lock().unwrap();
            let w = f.work.as_ref().unwrap();
            assert_eq!(w.assets.len(), 1);
            assert!(w.files.contains_key("work/dot/project/servers/lobby/files/설정/안내 말.txt"));
            assert!(!w.files.keys().any(|k| k.ends_with(".jar")));
            assert!(f.files.is_empty() && f.assets.is_empty(), "nothing went to the public one");
        }
        // saving again changes nothing
        let commits = fake.lock().unwrap().work.as_ref().unwrap().commits;
        call(&a, "work.save", json!({ "distId": "dot" })).unwrap();
        assert_eq!(fake.lock().unwrap().work.as_ref().unwrap().commits, commits);

        // the other PC takes it over, own files included
        let found = call(&b, "work.list", json!({ "owner": "o", "repo": "w" })).unwrap();
        assert_eq!((&found[0]["id"], &found[0]["servers"], &found[0]["here"]), (&json!("dot"), &json!(["lobby"]), &json!(false)));
        call(&b, "work.bring", json!({ "owner": "o", "repo": "w", "distId": "dot" })).unwrap();
        let there = b.store.project_dir("lobby").unwrap();
        for f in ["files/jars/Paid-1.0.jar", "files/설정/안내 말.txt", "translations/x/client.json"] {
            assert_eq!(std::fs::read(dir.join(f)).unwrap(), std::fs::read(there.join(f)).unwrap(), "{f}");
        }
        assert_eq!(stand(&b), "same");

        // B goes on; A is behind, cannot save over it, and takes it
        std::fs::write(there.join("files/설정/안내 말.txt"), "B에서 고침").unwrap();
        std::fs::remove_dir_all(there.join("translations")).unwrap();
        assert_eq!(call(&b, "work.status", json!({ "distId": "dot" })).unwrap()["standing"], "ahead");
        call(&b, "work.save", json!({ "distId": "dot" })).unwrap();
        assert!(!fake.lock().unwrap().work.as_ref().unwrap().files.keys().any(|k| k.contains("translations")));
        assert_eq!(stand(&a), "behind");
        assert!(call(&a, "work.save", json!({ "distId": "dot" })).is_err());
        call(&a, "work.load", json!({ "distId": "dot" })).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("files/설정/안내 말.txt")).unwrap(), "B에서 고침");
        assert!(!dir.join("translations/x/client.json").exists());

        // both changed: neither is thrown away without asking, and what was here is kept in the trash
        std::fs::write(dir.join("files/a.txt"), "A").unwrap();
        std::fs::write(there.join("files/b.txt"), "B").unwrap();
        call(&b, "work.save", json!({ "distId": "dot" })).unwrap();
        assert_eq!(stand(&a), "diverged");
        assert!(call(&a, "work.load", json!({ "distId": "dot" })).is_err());
        assert!(dir.join("files/a.txt").exists());
        call(&a, "work.load", json!({ "distId": "dot", "force": true })).unwrap();
        assert!(dir.join("files/b.txt").exists() && !dir.join("files/a.txt").exists());
        let trash: Vec<_> = std::fs::read_dir(a.store.root().join("trash/servers")).unwrap().flatten().collect();
        assert!(trash.iter().any(|t| t.path().join("files/a.txt").is_file()));
        assert!(!a.store.root().join("incoming").exists());

        // a damaged save changes nothing here
        {
            let mut f = fake.lock().unwrap();
            let w = f.work.as_mut().unwrap();
            let at = "work/dot/project/servers/lobby/files/b.txt".to_owned();
            w.files.insert(at, b"X".to_vec());
        }
        let c = github_ctx(tmp.path().join("c"), &base);
        call(&c, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        assert!(call(&c, "work.bring", json!({ "owner": "o", "repo": "w", "distId": "dot" })).is_err());
        assert!(c.store.dists().is_empty());
    }

    /// A paid plugin never reaches the public repository, and a stale PC cannot publish by accident
    #[test]
    fn private_files_and_stale_pcs() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake { created: true, ..Default::default() }));
        let base = crate::hosting::tests::serve(fake.clone(), "tok-1");
        let tmp = tempfile::tempdir().unwrap();
        let a = github_ctx(tmp.path().join("a"), &base);
        call(&a, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        call(&a, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&a, "projects.create", single("lobby")).unwrap();
        call(&a, "items.addJar", json!({ "projectId": "lobby", "fileName": "Paid-1.0.jar", "base64": jar("Paid", "1.0", 10) })).unwrap();
        call(&a, "items.addJar", json!({ "projectId": "lobby", "fileName": "Free-1.0.jar", "base64": jar("Free", "1.0", 20) })).unwrap();
        let mut d = call(&a, "dists.get", json!({ "distId": "dot" })).unwrap();
        d["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&a, "dists.save", json!({ "dist": d })).unwrap();
        // published publicly once, as it was before
        assert_eq!(call(&a, "publish.run", json!({ "distId": "dot" })).unwrap()["ok"], true);
        assert_eq!(fake.lock().unwrap().assets.len(), 2);
        let paid = "local:jars/Paid-1.0.jar";
        let hide = json!({ "projectId": "lobby", "itemId": paid, "private": true });
        assert!(call(&a, "items.setPrivate", hide.clone()).is_err(), "needs a work repository");
        call(&a, "work.create", json!({ "repo": "w" })).unwrap();
        call(&a, "work.set", json!({ "distId": "dot", "owner": "o", "repo": "w" })).unwrap();
        call(&a, "items.setPrivate", hide).unwrap();
        // a new version of a private jar stays private
        let same = json!({ "projectId": "lobby", "fileName": "Paid-1.0.jar", "base64": jar("Paid", "1.0", 10) });
        call(&a, "items.addJar", same).unwrap();
        assert!(a.store.load("lobby").unwrap().items.iter().find(|i| i.id == paid).unwrap().private);
        assert!(call(&a, "work.unset", json!({ "distId": "dot" })).is_err());

        let r = call(&a, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["work"]["standing"], "same", "{r}");
        let sha = crate::work::sha(&std::fs::read(a.store.project_dir("lobby").unwrap().join("files/jars/Paid-1.0.jar")).unwrap());
        {
            let f = fake.lock().unwrap();
            let name = r["published"]["servers"][0]["serverManifests"][0][1].as_str().unwrap();
            let m: Value = serde_json::from_slice(&f.files[name]).unwrap();
            let of = |n: &str| m["files"].as_array().unwrap().iter().find(|x| x["meta"]["name"] == n).unwrap()["sources"][0]["url"].as_str().unwrap().to_owned();
            assert!(of("Paid").starts_with("https://api.github.com/repos/o/w/releases/assets/") && !of("Paid").ends_with("/0"), "{}", of("Paid"));
            assert!(of("Free").starts_with("https://github.com/o/r/releases/download/"));
            assert!(f.work.as_ref().unwrap().assets.contains_key(&sha));
            assert!(!f.files.keys().any(|k| k.starts_with(".publisher/projects/")), "the public copy of the project is gone");
        }

        // another PC goes on and publishes; the first one is stopped before it brings back old servers
        let b = github_ctx(tmp.path().join("b"), &base);
        call(&b, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        call(&b, "work.bring", json!({ "owner": "o", "repo": "w", "distId": "dot" })).unwrap();
        call(&b, "items.remove", json!({ "projectId": "lobby", "itemId": "local:jars/Free-1.0.jar" })).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert_eq!(call(&b, "publish.run", json!({ "distId": "dot" })).unwrap()["ok"], true);
        let commits = fake.lock().unwrap().commits;
        let r = call(&a, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!((&r["ok"], &r["stale"]["kind"]), (&json!(false), &json!("work")), "{r}");
        assert_eq!(fake.lock().unwrap().commits, commits);
        // the same without a work repository: the public one tells
        let mut d = a.store.load_dist("dot").unwrap();
        d.work = None;
        a.store.save_dist(&d).unwrap();
        let r = call(&a, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!((&r["ok"], &r["stale"]["kind"]), (&json!(false), &json!("published")), "{r}");
    }

    /// A mod that takes long to add and an edit made meanwhile: both stay
    #[test]
    fn slow_changes_keep_what_was_edited_meanwhile() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Ctx::new(Store::at(tmp.path().to_path_buf()));
        call(&ctx, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&ctx, "projects.create", single("lobby")).unwrap();
        let mut tries = 0;
        let (project, ()) = edit(&ctx, "lobby", |p| {
            tries += 1;
            if tries == 1 {
                let mut other = ctx.store.load("lobby").unwrap();
                other.description = "edited".into();
                ctx.store.save(&other).unwrap();
            }
            p.version = "2".into();
            Ok(((), true))
        })
        .unwrap();
        assert_eq!((tries, project.description.as_str(), project.version.as_str()), (2, "edited", "2"));
        assert_eq!(ctx.store.load("lobby").unwrap(), project);
        // somebody who never stops editing is told, and nothing is lost
        let mut n = 0;
        let r = edit(&ctx, "lobby", |p| {
            n += 1;
            let mut other = ctx.store.load("lobby").unwrap();
            other.description = format!("edit {n}");
            ctx.store.save(&other).unwrap();
            p.version = "3".into();
            Ok(((), true))
        });
        assert!(r.is_err());
        let now = ctx.store.load("lobby").unwrap();
        assert_eq!((now.description, now.version), (format!("edit {n}"), "2".to_owned()));
    }

    /// One server hides a file that another sends openly; the Korean settings of a private plugin
    /// are as private; a new file name keeps the translations; a look at the changes does not
    /// touch the folder while a publish uses it
    #[test]
    fn private_and_open_copies_side_by_side() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake { created: true, ..Default::default() }));
        let base = crate::hosting::tests::serve(fake.clone(), "tok-1");
        let tmp = tempfile::tempdir().unwrap();
        let a = github_ctx(tmp.path().join("a"), &base);
        call(&a, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        call(&a, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        for s in ["lobby", "wild"] {
            call(&a, "projects.create", single(s)).unwrap();
            call(&a, "items.addJar", json!({ "projectId": s, "fileName": "Paid-1.jar", "base64": jar("Paid", "1", 10) })).unwrap();
        }
        let mut d = call(&a, "dists.get", json!({ "distId": "dot" })).unwrap();
        d["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&a, "dists.save", json!({ "dist": d })).unwrap();
        call(&a, "work.create", json!({ "repo": "w" })).unwrap();
        call(&a, "work.set", json!({ "distId": "dot", "owner": "o", "repo": "w" })).unwrap();
        call(&a, "items.setPrivate", json!({ "projectId": "lobby", "itemId": "local:jars/Paid-1.jar", "private": true })).unwrap();
        // its text, translated
        let target = a.store.load("lobby").unwrap().targets[0].id.clone();
        let unit: crate::l10n::Unit = serde_json::from_value(json!({
            "entry": "plugin.yml", "format": "yaml", "mode": "data", "out": "plugins/Paid/ko.yml", "strings": { "name": "유료" }
        }))
        .unwrap();
        let dir = a.store.project_dir("lobby").unwrap();
        crate::l10n::save(&a.store.load("lobby").unwrap(), &dir, "local:jars/Paid-1.jar", &target, unit).unwrap();

        let r = call(&a, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        let sha = crate::work::sha(&std::fs::read(dir.join("files/jars/Paid-1.jar")).unwrap());
        {
            let f = fake.lock().unwrap();
            assert!(f.assets.contains_key(&sha), "the other server's manifest names the public copy");
            let (text, work) = ("유료".as_bytes(), f.work.as_ref().unwrap());
            let has = |m: &std::collections::HashMap<String, Vec<u8>>| m.values().any(|b| b.windows(text.len()).any(|w| w == text));
            assert!(has(&work.assets) && !has(&f.assets) && !has(&f.files), "the translation is private too");
        }

        // a new file name: the translations follow
        call(&a, "items.addJar", json!({ "projectId": "lobby", "fileName": "Paid-2.jar", "base64": jar("Paid", "2", 11) })).unwrap();
        assert_eq!(crate::l10n::units(&dir, "local:jars/Paid-2.jar", &target).unwrap().len(), 1);
        assert!(crate::l10n::units(&dir, "local:jars/Paid-1.jar", &target).unwrap().is_empty());

        // while a publish runs
        let local = a.store.dist_publish_dir(&a.store.load_dist("dot").unwrap()).unwrap().join("distribution.json");
        std::fs::write(&local, r#"{"servers":[],"note":"being written"}"#).unwrap();
        let busy = a.busy.lock().unwrap();
        call(&a, "publish.preview", json!({ "distId": "dot" })).unwrap();
        assert!(std::fs::read_to_string(&local).unwrap().contains("being written"));
        drop(busy);
        call(&a, "publish.preview", json!({ "distId": "dot" })).unwrap();
        assert!(!std::fs::read_to_string(&local).unwrap().contains("being written"));
    }

    /// Public copies of a file marked private: only deleted once nothing published uses them
    #[test]
    fn purges_public_copies_after_publishing() {
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(crate::hosting::tests::Fake { created: true, ..Default::default() }));
        let base = crate::hosting::tests::serve(fake.clone(), "tok-1");
        let tmp = tempfile::tempdir().unwrap();
        let a = github_ctx(tmp.path().join("a"), &base);
        call(&a, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        call(&a, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&a, "projects.create", single("lobby")).unwrap();
        for n in ["Paid", "Free"] {
            call(&a, "items.addJar", json!({ "projectId": "lobby", "fileName": format!("{n}.jar"), "base64": jar(n, "1", n.len()) })).unwrap();
        }
        let mut d = call(&a, "dists.get", json!({ "distId": "dot" })).unwrap();
        d["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&a, "dists.save", json!({ "dist": d })).unwrap();
        call(&a, "publish.run", json!({ "distId": "dot" })).unwrap();
        call(&a, "work.create", json!({ "repo": "w" })).unwrap();
        call(&a, "work.set", json!({ "distId": "dot", "owner": "o", "repo": "w" })).unwrap();
        call(&a, "items.setPrivate", json!({ "projectId": "lobby", "itemId": "local:jars/Paid.jar", "private": true })).unwrap();
        assert!(call(&a, "publish.purgePrivate", json!({ "distId": "dot" })).is_err(), "still in use");
        assert_eq!(fake.lock().unwrap().assets.len(), 2);
        let r = call(&a, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!(r["exposed"], 1, "{r}");
        assert_eq!(call(&a, "publish.purgePrivate", json!({ "distId": "dot" })).unwrap()["deleted"], 1);
        assert_eq!(fake.lock().unwrap().assets.len(), 1);
        assert_eq!(call(&a, "publish.run", json!({ "distId": "dot" })).unwrap()["exposed"], 0);
        assert_eq!(fake.lock().unwrap().assets.len(), 1, "the private one does not come back");
        // unused files are really deleted on GitHub
        fake.lock().unwrap().assets.insert("ab".repeat(32), b"old".to_vec());
        assert_eq!(call(&a, "publish.cleanup", json!({ "distId": "dot", "apply": true })).unwrap()["count"], 1);
        assert_eq!(fake.lock().unwrap().assets.len(), 1);
    }

    /// The engine sent settings → read, edit, publish → the server has the edit → it changes again
    #[test]
    fn edits_server_settings() {
        use crate::hosting::tests::{Fake, put_configs, serve};
        use std::sync::{Arc, Mutex};
        let fake = Arc::new(Mutex::new(Fake { created: true, ..Default::default() }));
        let base = serve(fake.clone(), "tok-1");
        let tmp = tempfile::tempdir().unwrap();
        let a = github_ctx(tmp.path().join("a"), &base);
        call(&a, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        call(&a, "dists.create", json!({ "id": "dot", "name": "Dot" })).unwrap();
        call(&a, "projects.create", single("lobby")).unwrap();
        let mut d = call(&a, "dists.get", json!({ "distId": "dot" })).unwrap();
        d["storage"] = json!({ "kind": "github", "owner": "o", "repo": "r" });
        call(&a, "dists.save", json!({ "dist": d })).unwrap();
        let target = a.store.load("lobby").unwrap().targets[0].id.clone();
        let ask = |m: &str, extra: Value| {
            let mut q = json!({ "projectId": "lobby", "target": target });
            q.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            call(&a, m, q)
        };
        assert!(ask("configs.list", json!({})).is_err(), "needs a work repository");
        call(&a, "work.create", json!({ "repo": "w" })).unwrap();
        call(&a, "work.set", json!({ "distId": "dot", "owner": "o", "repo": "w" })).unwrap();
        let empty = ask("configs.list", json!({})).unwrap();
        assert_eq!((&empty["sentAt"], empty["rows"].as_array().unwrap().len()), (&Value::Null, 0));

        let path = "plugins/Shop/가격 표.yml";
        let send = |text: &str| {
            let files = [(path.to_owned(), text.as_bytes().to_vec()), ("plugins/Shop/b.json".to_owned(), b"{}".to_vec())];
            put_configs(fake.lock().unwrap().work.as_mut().unwrap(), "lobby", "server", &files);
        };
        let row = |list: &Value| list["rows"].as_array().unwrap().iter().find(|r| r["path"] == path).unwrap().clone();
        send("price: 1\r\nname: a\r\n");
        let list = ask("configs.list", json!({})).unwrap();
        assert_eq!((&list["sentAt"], &list["left"][0]["reason"]), (&json!("2027-01-01T12:00:00Z"), &json!("secret")));
        let r = row(&list);
        assert_eq!(r["state"], "server");
        let text = ask("configs.read", json!({ "at": list["at"], "path": path, "server": r["server"] })).unwrap();
        assert_eq!(text, json!({ "text": "price: 1\nname: a\n", "crlf": true }));
        assert!(ask("configs.read", json!({ "at": list["at"], "path": path, "server": "00" })).is_err());

        // a syntax mistake is told first; a path the engine manages is refused
        let save = |text: &str, server: &Value, force: bool| {
            ask("configs.save", json!({ "path": path, "text": text, "crlf": true, "server": server, "force": force }))
        };
        assert!(save("price: [\n", &r["server"], false).unwrap()["problem"]["line"].is_number());
        assert!(a.store.load("lobby").unwrap().items.is_empty());
        assert!(ask("configs.save", json!({ "path": "server.properties", "text": "a=1" })).is_err());
        let p = save("price: 2\nname: a\n", &r["server"], false).unwrap();
        assert_eq!((&p["project"]["items"][0]["private"], &p["project"]["items"][0]["placements"][0]["sync"]), (&json!(true), &json!("update")));
        let item = p["project"]["items"][0]["id"].clone();
        assert_eq!(row(&ask("configs.list", json!({})).unwrap())["state"], "edited");
        call(&a, "work.save", json!({ "distId": "dot" })).unwrap();

        // published as a private file that is placed once
        let out = call(&a, "publish.run", json!({ "distId": "dot" })).unwrap();
        assert_eq!(out["ok"], true, "{out}");
        {
            let f = fake.lock().unwrap();
            let name = out["published"]["servers"][0]["serverManifests"][0][1].as_str().unwrap();
            let m: Value = serde_json::from_slice(&f.files[name]).unwrap();
            let e = m["files"].as_array().unwrap().iter().find(|e| e["path"] == path).unwrap();
            assert_eq!(e["sync"], "update");
            assert!(e["sources"][0]["url"].as_str().unwrap().starts_with("https://api.github.com/repos/o/w/releases/assets/"));
            let sha = e["hashes"]["sha256"].as_str().unwrap();
            assert_eq!(f.work.as_ref().unwrap().assets[sha], b"price: 2\r\nname: a\r\n");
            assert!(!f.assets.contains_key(sha) && !f.files.values().any(|b| b.starts_with(b"price:")), "nothing public");
        }

        // the server took it, then a mod rewrote it
        send("price: 2\r\nname: a\r\n");
        assert_eq!(row(&ask("configs.list", json!({})).unwrap())["state"], "applied");
        send("price: 2\r\nname: b\r\n");
        let list = ask("configs.list", json!({})).unwrap();
        assert_eq!(row(&list)["state"], "changed");
        // seen and kept as it is here
        save("price: 2\nname: a\n", &row(&list)["server"], false).unwrap();
        assert_eq!(row(&ask("configs.list", json!({})).unwrap())["state"], "edited");

        let history = ask("configs.history", json!({ "path": path })).unwrap();
        let of = |who: &str| history.as_array().unwrap().iter().filter(|h| h["who"] == who).cloned().collect::<Vec<_>>();
        assert_eq!((of("server").len(), of("own").len()), (3, 1));
        let first = of("server").pop().unwrap();
        let old = ask("configs.version", json!({ "path": path, "at": first["commit"], "who": "server" })).unwrap();
        assert_eq!(old["text"], "price: 1\nname: a\n");

        // another PC gets the edit with the work; stopping removes the copy
        let b = github_ctx(tmp.path().join("b"), &base);
        call(&b, "github.setToken", json!({ "token": "tok-1" })).unwrap();
        call(&a, "work.save", json!({ "distId": "dot" })).unwrap();
        call(&b, "work.bring", json!({ "owner": "o", "repo": "w", "distId": "dot" })).unwrap();
        assert_eq!(b.store.load("lobby").unwrap().items.len(), 1);
        call(&a, "items.remove", json!({ "projectId": "lobby", "itemId": item })).unwrap();
        assert!(!a.store.project_dir("lobby").unwrap().join("files/configs/server").join(path).exists());
        assert_eq!(row(&ask("configs.list", json!({})).unwrap())["state"], "server");
    }
}
