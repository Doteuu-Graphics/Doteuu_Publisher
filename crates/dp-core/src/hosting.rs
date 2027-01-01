//! Where the publish folder goes (PUBLISHER_PLAN §6, Core HOSTING H-002).
//!
//! - none: the local publish folder only; the admin copies it to a web folder (method A).
//! - GitHub (method B): `distribution.json` and manifests are committed to a public repository and
//!   served by GitHub Pages; the admin's own files (`objects/`) become release assets, so the
//!   manifests point at them by absolute address.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::dist::{DIST_FILE, Dist};
use crate::error::{Result, invalid, io};
use crate::github::{GitHub, check_name};
use crate::project::{Project, check_id};
use crate::store::Store;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Storage {
    #[serde(rename_all = "camelCase")]
    GitHub {
        owner: String,
        repo: String,
        #[serde(default = "default_branch")]
        branch: String,
        /// Release tag holding the admin's files
        #[serde(default = "default_release")]
        release: String,
    },
}

fn default_branch() -> String {
    "main".into()
}

fn default_release() -> String {
    "dot-files".into()
}

impl Storage {
    pub fn validate(&self) -> Result<()> {
        match self {
            Storage::GitHub {
                owner,
                repo,
                branch,
                release,
            } => {
                check_name(owner, "owner")?;
                check_name(repo, "repository")?;
                for (v, what) in [(branch, "branch"), (release, "release tag")] {
                    let ok = !v.is_empty()
                        && v.len() <= 100
                        && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
                    if !ok {
                        return Err(invalid(format!("{what} \"{v}\": 영문·숫자·- _ . 만 써요")));
                    }
                }
                Ok(())
            }
        }
    }

    /// Absolute address of a file under `objects/` once uploaded, if this storage needs one
    pub fn object_url(&self, web: &str, sha: &str) -> String {
        match self {
            Storage::GitHub {
                owner, repo, release, ..
            } => format!("{web}/{owner}/{repo}/releases/download/{release}/{sha}"),
        }
    }

    /// Addresses the launcher can use for `distribution.json`
    pub fn distribution_urls(&self, pages: Option<&str>) -> Vec<String> {
        match self {
            Storage::GitHub {
                owner, repo, branch, ..
            } => {
                let mut out = Vec::new();
                if let Some(p) = pages {
                    out.push(format!("{}/distribution.json", p.trim_end_matches('/')));
                }
                out.push(format!(
                    "https://raw.githubusercontent.com/{owner}/{repo}/{branch}/distribution.json"
                ));
                out
            }
        }
    }
}

/// Before publishing: bring the repository's `distribution.json` into the local publish folder,
/// so servers published from another PC are kept
pub fn pull(gh: &GitHub, storage: &Storage, publish_dir: &Path) -> Result<bool> {
    let Storage::GitHub {
        owner, repo, branch, ..
    } = storage;
    match gh.file(owner, repo, branch, "distribution.json")? {
        Some(bytes) => {
            std::fs::create_dir_all(publish_dir).map_err(io("create folder", publish_dir))?;
            let path = publish_dir.join("distribution.json");
            let doc = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default();
            std::fs::write(&path, bytes).map_err(io("write", &path))?;
            // manifests another PC published: what changed and which files are in use is read from them
            for (name, sha) in crate::diff::manifest_refs(&doc) {
                let ours = ["client-", "server-"].iter().any(|p| name == format!("{p}{sha}.json"));
                let path = publish_dir.join(&name);
                if !ours || check_name(&name, "manifest").is_err() || path.exists() {
                    continue;
                }
                if let Some(b) = gh.file(owner, repo, branch, &name)?.filter(|b| crate::work::sha(b) == sha) {
                    std::fs::write(&path, b).map_err(io("write", &path))?;
                }
            }
            Ok(true)
        }
        None => Ok(false),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Uploaded {
    pub repository: String,
    pub commit: String,
    pub files_uploaded: usize,
    pub files_kept: usize,
    pub pages: Option<String>,
    /// First is the one to give the launcher
    pub distribution_urls: Vec<String>,
}

/// Folder in the repository where projects are kept for restoring (public, like everything there)
pub const BACKUP_DIR: &str = ".publisher";

fn repo_marker() -> (String, Vec<u8>) {
    (
        format!("{BACKUP_DIR}/repo.json"),
        br#"{ "format": "dot.publisher-repo", "version": 2 }
"#
        .to_vec(),
    )
}

fn json_bytes<T: Serialize>(v: &T) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(v).expect("serializes");
    bytes.push(b'\n');
    bytes
}

/// One server's own files for the backup: its project file, translations and notices
fn server_backup(server: &Project, server_dir: &Path, base: &str, out: &mut Vec<(String, Vec<u8>)>) {
    let mut server = server.clone();
    server.storage = None; // the project holds the storage
    out.push((format!("{base}/{}", crate::store::PROJECT_FILE), json_bytes(&server)));
    if let Ok(b) = std::fs::read(server_dir.join(crate::notices::NOTICES_FILE)) {
        out.push((format!("{base}/{}", crate::notices::NOTICES_FILE), b));
    }
    if server.modpack.is_some()
        && let Ok(b) = std::fs::read(server_dir.join(crate::modpack::LISTING_FILE))
    {
        out.push((format!("{base}/{}", crate::modpack::LISTING_FILE), b));
    }
    let tdir = server_dir.join(crate::l10n::TRANSLATIONS_DIR);
    for item in std::fs::read_dir(&tdir).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(item.path()).into_iter().flatten().flatten() {
            let (i, n) = (
                item.file_name().to_string_lossy().into_owned(),
                f.file_name().to_string_lossy().into_owned(),
            );
            let rel = format!("{base}/translations/{i}/{n}");
            if crate::check::check_path(&rel).is_ok()
                && n.ends_with(".json")
                && let Ok(b) = std::fs::read(f.path())
            {
                out.push((rel, b));
            }
        }
    }
}

/// The project file and each server's project file, translations and notices, kept in the
/// repository so a reinstalled Publisher can bring the project back (`import`). No secrets live
/// in any of them. `files/` is not included.
pub fn backup_files(store: &Store, dist: &Dist) -> Result<Vec<(String, Vec<u8>)>> {
    let base = format!("{BACKUP_DIR}/projects/{}", dist.id);
    let mut out = vec![repo_marker(), (format!("{base}/{DIST_FILE}"), json_bytes(dist))];
    for id in &dist.servers {
        let server = store.load(id)?;
        server_backup(&server, &store.project_dir(id)?, &format!("{base}/servers/{id}"), &mut out);
    }
    Ok(out)
}

/// The public copy of a project that now has a private work repository: taken out of the public one
/// at the next publish, so it neither goes stale nor shows more than it has to
pub fn old_backup(gh: &GitHub, storage: &Storage, id: &str) -> Result<Vec<String>> {
    let Storage::GitHub { owner, repo, branch, .. } = storage;
    let Some(head) = gh.head(owner, repo, branch)? else { return Ok(Vec::new()) };
    let base = format!("{BACKUP_DIR}/projects/{id}/");
    Ok(gh.tree(owner, repo, &head)?.into_iter().map(|f| f.path).filter(|p| p.starts_with(&base)).collect())
}

/// Only the notices part of the backup (the quick notice path)
pub fn notices_backup(store: &Store, dist: &Dist) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    for id in &dist.servers {
        let path = store.project_dir(id)?.join(crate::notices::NOTICES_FILE);
        if let Ok(b) = std::fs::read(&path) {
            out.push((
                format!("{BACKUP_DIR}/projects/{}/servers/{id}/{}", dist.id, crate::notices::NOTICES_FILE),
                b,
            ));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteServer {
    pub id: String,
    pub name: String,
    pub minecraft: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteProject {
    pub id: String,
    pub name: String,
    pub servers: Vec<RemoteServer>,
}

fn remote_server(gh: &GitHub, owner: &str, repo: &str, branch: &str, path: &str) -> Result<Option<Project>> {
    Ok(gh
        .file(owner, repo, branch, path)?
        .and_then(|bytes| serde_json::from_slice::<Project>(&bytes).ok()))
}

/// Projects kept in a repository by an earlier publish. A folder with only a server file (made
/// before projects existed) is read as a project with that one server.
pub fn remote_projects(gh: &GitHub, owner: &str, repo: &str, branch: &str) -> Result<Vec<RemoteProject>> {
    let mut out = Vec::new();
    for (id, dir) in gh
        .list_dir(owner, repo, branch, &format!("{BACKUP_DIR}/projects"))?
        .unwrap_or_default()
    {
        if !dir || check_id(&id, "project").is_err() {
            continue;
        }
        let base = format!("{BACKUP_DIR}/projects/{id}");
        if let Some(bytes) = gh.file(owner, repo, branch, &format!("{base}/{DIST_FILE}"))?
            && let Ok(d) = serde_json::from_slice::<Dist>(&bytes)
        {
            let mut servers = Vec::new();
            for sid in &d.servers {
                if check_id(sid, "server").is_ok()
                    && let Some(p) = remote_server(gh, owner, repo, branch, &format!("{base}/servers/{sid}/{}", crate::store::PROJECT_FILE))?
                {
                    servers.push(RemoteServer { id: p.id, name: p.name, minecraft: p.minecraft });
                }
            }
            out.push(RemoteProject { id, name: d.name, servers });
        } else if let Some(p) = remote_server(gh, owner, repo, branch, &format!("{base}/{}", crate::store::PROJECT_FILE))? {
            out.push(RemoteProject {
                id,
                name: p.name.clone(),
                servers: vec![RemoteServer { id: p.id, name: p.name, minecraft: p.minecraft }],
            });
        }
    }
    Ok(out)
}

fn import_server(
    gh: &GitHub,
    store: &Store,
    (owner, repo, branch): (&str, &str, &str),
    base: &str,
) -> Result<Project> {
    let bytes = gh
        .file(owner, repo, branch, &format!("{base}/{}", crate::store::PROJECT_FILE))?
        .ok_or_else(|| invalid(format!("{owner}/{repo}의 {base}에 서버 파일이 없어요")))?;
    let mut server: Project =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("저장소의 서버 파일을 읽지 못했어요 ({e})")))?;
    let storage = server.storage.take();
    store.create(&server)?;
    let dir = store.project_dir(&server.id)?;
    if let Some(b) = gh.file(owner, repo, branch, &format!("{base}/{}", crate::notices::NOTICES_FILE))? {
        let path = dir.join(crate::notices::NOTICES_FILE);
        std::fs::write(&path, b).map_err(io("write", &path))?;
    }
    if server.modpack.is_some()
        && let Some(b) = gh.file(owner, repo, branch, &format!("{base}/{}", crate::modpack::LISTING_FILE))?
    {
        let path = dir.join(crate::modpack::LISTING_FILE);
        std::fs::write(&path, b).map_err(io("write", &path))?;
    }
    for (item, is_dir) in gh
        .list_dir(owner, repo, branch, &format!("{base}/translations"))?
        .unwrap_or_default()
    {
        if !is_dir {
            continue;
        }
        for (name, _) in gh
            .list_dir(owner, repo, branch, &format!("{base}/translations/{item}"))?
            .unwrap_or_default()
        {
            let local = dir.join(crate::l10n::TRANSLATIONS_DIR).join(&item).join(&name);
            if crate::check::check_path(&format!("{item}/{name}")).is_err() || !name.ends_with(".json") {
                continue;
            }
            if let Some(b) = gh.file(owner, repo, branch, &format!("{base}/translations/{item}/{name}"))? {
                if let Some(parent) = local.parent() {
                    std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
                }
                std::fs::write(&local, b).map_err(io("write", &local))?;
            }
        }
    }
    server.storage = storage;
    Ok(server)
}

/// Brings a project and its servers back from the repository into this PC's Publisher. It keeps
/// publishing to the repository it came from.
pub fn import(gh: &GitHub, store: &Store, owner: &str, repo: &str, branch: &str, id: &str) -> Result<Dist> {
    check_id(id, "project")?;
    if store.dist_dir(id)?.join(DIST_FILE).exists() {
        return Err(invalid(format!("이 PC에 {id} 프로젝트가 이미 있어요")));
    }
    let base = format!("{BACKUP_DIR}/projects/{id}");
    let at = (owner, repo, branch);
    let (mut dist, servers): (Dist, Vec<Project>) = match gh.file(owner, repo, branch, &format!("{base}/{DIST_FILE}"))? {
        Some(bytes) => {
            let d: Dist = serde_json::from_slice(&bytes)
                .map_err(|e| invalid(format!("저장소의 프로젝트 파일을 읽지 못했어요 ({e})")))?;
            if d.id != id {
                return Err(invalid("저장소의 프로젝트 파일 id가 폴더 이름과 달라요"));
            }
            for sid in &d.servers {
                check_id(sid, "server")?;
                if store.project_dir(sid)?.join(crate::store::PROJECT_FILE).exists() {
                    return Err(invalid(format!("이 PC에 {sid} 서버가 이미 있어요")));
                }
            }
            let servers = d
                .servers
                .iter()
                .map(|sid| import_server(gh, store, at, &format!("{base}/servers/{sid}")))
                .collect::<Result<Vec<_>>>()?;
            (d, servers)
        }
        None => {
            // made before projects existed: the folder is one server
            if store.project_dir(id)?.join(crate::store::PROJECT_FILE).exists() {
                return Err(invalid(format!("이 PC에 {id} 서버가 이미 있어요")));
            }
            let server = import_server(gh, store, at, &base)?;
            let d = Dist::new(id, &server.name)?;
            (d, vec![server])
        }
    };
    dist.servers = servers.iter().map(|s| s.id.clone()).collect();
    let release = match dist.storage.clone().or_else(|| servers.iter().find_map(|s| s.storage.clone())) {
        Some(Storage::GitHub { release, .. }) => release,
        None => default_release(),
    };
    dist.storage = Some(Storage::GitHub {
        owner: owner.into(),
        repo: repo.into(),
        branch: branch.into(),
        release,
    });
    dist.publish_dir = "publish".into();
    store.create_dist(&dist)?;
    // this PC now knows what is published there
    if let Some(at) = gh
        .file(owner, repo, branch, "distribution.json")?
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["updatedAt"].as_str().map(str::to_owned))
    {
        crate::work::note_published(store, id, &at)?;
    }
    Ok(dist)
}

fn checked_repo(gh: &GitHub, storage: &Storage) -> Result<crate::github::RepoInfo> {
    storage.validate()?;
    let Storage::GitHub { owner, repo, .. } = storage;
    let info = gh.repo(owner, repo)?;
    if info.private {
        return Err(invalid(
            "비공개 저장소의 릴리스 파일은 플레이어가 받을 수 없어요. 공개 저장소를 쓰세요.",
        ));
    }
    if !info.can_push {
        return Err(invalid(format!("{}에 쓸 권한이 없어요.", info.full_name)));
    }
    Ok(info)
}

fn read_files(publish_dir: &Path, names: &[String]) -> Result<Vec<(String, Vec<u8>)>> {
    names
        .iter()
        .map(|n| {
            let p = publish_dir.join(n);
            Ok((n.clone(), std::fs::read(&p).map_err(io("read", &p))?))
        })
        .collect()
}

/// After a local publish: release assets first (manifests point at them), then one commit with
/// `distribution.json`, the manifests and the notices. A failure before the commit leaves players
/// on the previous release.
pub fn upload(
    gh: &GitHub,
    storage: &Storage,
    publish_dir: &Path,
    names: &[String],
    updated_at: &str,
    backup: &[(String, Vec<u8>)],
    remove: &[String],
    progress: &dyn Fn(&str),
) -> Result<Uploaded> {
    let info = checked_repo(gh, storage)?;
    let Storage::GitHub {
        owner,
        repo,
        branch,
        release,
    } = storage;
    // as they are now: uploading the files takes a while
    let mut files = read_files(publish_dir, names)?;
    progress("릴리스 확인");
    let rel = gh.release(owner, repo, release, branch)?;
    let existing = gh.assets(owner, repo, rel.id)?;
    let objects_dir = publish_dir.join("objects");
    let mut objects = Vec::new();
    for shard in std::fs::read_dir(&objects_dir).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(shard.path()).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()) {
                objects.push((name, f.path()));
            }
        }
    }
    objects.sort();
    let (mut uploaded, mut kept) = (0, 0);
    let missing: Vec<_> = objects
        .iter()
        .filter(|(n, p)| existing.get(n) != std::fs::metadata(p).ok().map(|m| m.len()).as_ref())
        .collect();
    if existing.len() + missing.len() > 1000 {
        return Err(invalid(
            "GitHub 릴리스 하나에는 파일을 1000개까지 둘 수 있어요. 설정에서 릴리스 태그를 새로 정하세요.",
        ));
    }
    for (i, (name, path)) in objects.iter().enumerate() {
        if !missing.iter().any(|(n, _)| n == name) {
            kept += 1;
            continue;
        }
        progress(&format!("파일 올리는 중 {}/{}", i + 1, objects.len()));
        let bytes = std::fs::read(path).map_err(io("read", path))?;
        gh.upload_asset(owner, repo, rel.id, name, bytes)?;
        uploaded += 1;
    }
    progress("명세 올리는 중");
    // Pages serves files as they are (no Jekyll build)
    files.push((".nojekyll".into(), Vec::new()));
    files.extend(backup.iter().cloned());
    let commit = gh.commit_changes(owner, repo, branch, &files, remove, &format!("publish: {updated_at}"), None)?;
    progress("Pages 확인");
    let pages = match gh.pages(owner, repo)? {
        Some(p) => Some(p),
        None => gh.enable_pages(owner, repo, branch)?,
    };
    Ok(Uploaded {
        repository: info.full_name,
        commit,
        files_uploaded: uploaded,
        files_kept: kept,
        distribution_urls: storage.distribution_urls(pages.as_deref()),
        pages,
    })
}

/// The quick notice path: one commit with the notice files (and `distribution.json` when a
/// server got or lost its notices address). No release assets are involved.
pub fn upload_notices(
    gh: &GitHub,
    storage: &Storage,
    publish_dir: &Path,
    names: &[String],
    backup: &[(String, Vec<u8>)],
) -> Result<String> {
    checked_repo(gh, storage)?;
    let Storage::GitHub { owner, repo, branch, .. } = storage;
    let mut files = read_files(publish_dir, names)?;
    files.extend(backup.iter().cloned());
    gh.commit_files(owner, repo, branch, &files, &format!("notices: {}", crate::time::now_rfc3339()))
}

#[cfg(test)]
pub(crate) mod tests {
    //! A small fake of the GitHub API, enough for the publish flow
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    #[derive(Default)]
    pub struct Fake {
        pub files: HashMap<String, Vec<u8>>,
        pub assets: HashMap<String, Vec<u8>>,
        pub commits: usize,
        pub head: Option<String>,
        pub blobs: HashMap<String, Vec<u8>>,
        pub trees: HashMap<String, Vec<(String, String)>>,
        pub pages: bool,
        pub release: bool,
        /// `o/r` exists (tests that create it start with false)
        pub created: bool,
        /// `o/w`: a private repository with the same routes
        pub work: Option<Box<Fake>>,
        pub private: bool,
        /// Commit → every file as it was then
        pub past: Vec<(String, HashMap<String, Vec<u8>>)>,
    }

    /// The fake GitHub for trying the screens by hand, with two `dp-dev`s as two PCs:
    /// `cargo test -p dp-core --lib fake_github_to_look_at -- --ignored`, then
    /// `DP_DEV_GITHUB=http://127.0.0.1:25599 DP_DATA_DIR=<empty folder> DP_DEV_PORT=… dp-dev`; the token is `tok-1`
    #[test]
    #[ignore]
    fn fake_github_to_look_at() {
        let mut state = Fake { created: true, ..Fake::default() };
        // `DP_FAKE_CONFIGS=<a server folder>`: settings the engine sent for the server `cobbleverse`
        if let Ok(dir) = std::env::var("DP_FAKE_CONFIGS") {
            let mut work = Fake { private: true, head: Some("c1".into()), commits: 1, ..Fake::default() };
            let mut list = Vec::new();
            let mut dirs = vec![std::path::PathBuf::from(&dir)];
            while let Some(d) = dirs.pop() {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    if e.path().is_dir() {
                        dirs.push(e.path());
                        continue;
                    }
                    let bytes = std::fs::read(e.path()).unwrap();
                    if bytes.len() > 1 << 20 || std::str::from_utf8(&bytes).is_err() {
                        continue;
                    }
                    let path = e.path().strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/");
                    list.push((path, bytes));
                }
            }
            put_configs(&mut work, "cobbleverse", "server", &list);
            state.work = Some(Box::new(work));
        }
        let fake = Arc::new(Mutex::new(state));
        println!("{}", serve_at("127.0.0.1:25599", fake, "tok-1"));
        std::thread::sleep(std::time::Duration::from_secs(1800));
    }

    /// What the Server Engine commits when it sends a server's settings
    pub fn put_configs(f: &mut Fake, server: &str, target: &str, files: &[(String, Vec<u8>)]) {
        let base = format!("configs/{server}/{target}");
        f.files.retain(|p, _| !p.starts_with(&format!("{base}/")));
        let list: Vec<Value> =
            files.iter().map(|(p, b)| json!({ "path": p, "size": b.len(), "sha256": crate::work::sha(b) })).collect();
        let index = json!({
            "format": "dot.server-configs", "schemaVersion": 1, "server": server, "target": target,
            "sentAt": "2027-01-01T12:00:00Z", "minecraft": "1.21.1", "files": list,
            "left": [{ "path": "config/hook.json", "reason": "secret" }], "future": true,
        });
        f.files.insert(format!("{base}/index.json"), serde_json::to_vec(&index).unwrap());
        for (p, b) in files {
            f.files.insert(format!("{base}/files/{p}"), b.clone());
        }
        f.commits += 1;
        f.head = Some(format!("c{}", f.commits));
        f.past.push((f.head.clone().unwrap(), f.files.clone()));
    }

    pub fn serve(state: Arc<Mutex<Fake>>, token: &'static str) -> String {
        serve_at("127.0.0.1:0", state, token)
    }

    fn serve_at(at: &str, state: Arc<Mutex<Fake>>, token: &'static str) -> String {
        let server = tiny_http::Server::http(at).unwrap();
        let addr = format!("http://{}", server.server_addr().to_ip().unwrap());
        std::thread::spawn(move || {
            for mut req in server.incoming_requests() {
                let authed = req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Authorization") && h.value.as_str() == format!("Bearer {token}"));
                let mut body = Vec::new();
                req.as_reader().read_to_end(&mut body).unwrap();
                let url = req.url().to_owned();
                let method = req.method().as_str().to_owned();
                let (status, out) = if !authed {
                    (401, json!({ "message": "Bad credentials" }))
                } else {
                    route(&mut state.lock().unwrap(), &method, &url, &body)
                };
                if let Some(raw) = out["raw"].as_array() {
                    let bytes: Vec<u8> = raw.iter().map(|b| b.as_u64().unwrap() as u8).collect();
                    let _ = req.respond(tiny_http::Response::from_data(bytes));
                    continue;
                }
                let _ = req.respond(
                    tiny_http::Response::from_data(serde_json::to_vec(&out).unwrap()).with_status_code(status),
                );
            }
        });
        addr
    }

    fn from_url(s: &str) -> String {
        let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    /// Numbers the assets by name, so ids stay the same between requests
    fn asset_id(name: &str) -> u64 {
        u64::from_str_radix(&name[..8], 16).unwrap()
    }

    fn route(s: &mut Fake, method: &str, url: &str, body: &[u8]) -> (u16, Value) {
        if url.starts_with("/repos/o/w") {
            return match &mut s.work {
                Some(w) => route(w, method, &url.replacen("/repos/o/w", "/repos/o/r", 1), body),
                None => (404, json!({ "message": "Not Found" })),
            };
        }
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let path = url.split('?').next().unwrap();
        match (method, path) {
            ("GET", "/user") => (200, json!({ "login": "example-admin" })),
            ("GET", "/user/repos") => {
                let mut list = vec![
                    json!({ "owner": { "login": "o" }, "name": "other", "full_name": "o/other", "description": "notes", "private": false, "permissions": { "push": true }, "default_branch": "main" }),
                ];
                if s.created {
                    list.push(json!({ "owner": { "login": "o" }, "name": "r", "full_name": "o/r", "description": "Dot Publisher distribution — x", "private": false, "permissions": { "push": true }, "default_branch": "main", "has_pages": s.pages }));
                }
                list.push(json!({ "owner": { "login": "o" }, "name": "readonly", "full_name": "o/readonly", "permissions": { "push": false } }));
                if s.work.is_some() {
                    list.push(json!({ "owner": { "login": "o" }, "name": "w", "full_name": "o/w", "description": "Dot Publisher work — x", "private": true, "permissions": { "push": true }, "default_branch": "main" }));
                }
                (200, json!(list))
            }
            ("POST", "/user/repos") => {
                if v["name"] == "w" && v["private"] == true && s.work.is_none() {
                    s.work = Some(Box::new(Fake { private: true, head: Some("c1".into()), commits: 1, ..Fake::default() }));
                    return (201, json!({ "full_name": "o/w", "default_branch": "main", "html_url": "https://github.com/o/w" }));
                }
                if v["name"] != "r" || s.created {
                    return (422, json!({ "message": "name already exists" }));
                }
                s.created = true;
                s.files.insert("README.md".into(), b"# r".to_vec());
                s.commits += 1;
                s.head = Some(format!("c{}", s.commits));
                (
                    201,
                    json!({ "full_name": "o/r", "default_branch": "main", "html_url": "https://github.com/o/r" }),
                )
            }
            ("GET", "/repos/o/r") => (
                200,
                json!({ "full_name": "o/r", "default_branch": "main", "private": s.private, "permissions": { "push": true }, "html_url": "https://github.com/o/r" }),
            ),
            ("GET", "/repos/o/r/git/ref/heads/main") => match &s.head {
                Some(h) => (200, json!({ "object": { "sha": h } })),
                None => (409, json!({ "message": "Git Repository is empty." })),
            },
            ("PUT", "/repos/o/r/contents/README.md") => {
                s.files
                    .insert("README.md".into(), b64.decode(v["content"].as_str().unwrap()).unwrap());
                s.commits += 1;
                s.head = Some(format!("c{}", s.commits));
                (201, json!({}))
            }
            ("GET", "/repos/o/r/commits") => {
                let path = from_url(url.split("path=").nth(1).unwrap());
                let mut list = Vec::new();
                let mut before: Option<&Vec<u8>> = None;
                for (i, (c, files)) in s.past.iter().enumerate() {
                    let now = files.get(&path);
                    if now != before {
                        let date = format!("2027-01-01T00:{:02}:{:02}Z", i / 60, i % 60);
                        list.insert(0, json!({ "sha": c, "commit": { "committer": { "date": date } } }));
                    }
                    before = now;
                }
                (200, json!(list))
            }
            ("GET", p) if p.starts_with("/repos/o/r/contents/") => {
                let path = &from_url(&p["/repos/o/r/contents/".len()..]);
                let at = url.split("ref=").nth(1).unwrap_or("main");
                let files = s.past.iter().find(|(c, _)| c == at).map_or(&s.files, |(_, f)| f);
                if let Some(f) = files.get(path) {
                    if f.len() > 1_000_000 {
                        // as GitHub answers for files over 1 MB
                        return (200, json!({ "content": "", "encoding": "none", "sha": crate::work::sha(f) }));
                    }
                    return (200, json!({ "content": b64.encode(f), "encoding": "base64" }));
                }
                // a folder: its direct children
                let prefix = format!("{path}/");
                let mut names: Vec<(String, bool)> = s
                    .files
                    .keys()
                    .filter_map(|k| k.strip_prefix(&prefix))
                    .map(|rest| match rest.split_once('/') {
                        Some((d, _)) => (d.to_owned(), true),
                        None => (rest.to_owned(), false),
                    })
                    .collect();
                names.sort();
                names.dedup();
                if names.is_empty() {
                    (404, json!({ "message": "Not Found" }))
                } else {
                    (
                        200,
                        json!(
                            names
                                .iter()
                                .map(|(n, d)| json!({ "name": n, "type": if *d { "dir" } else { "file" } }))
                                .collect::<Vec<_>>()
                        ),
                    )
                }
            }
            ("GET", p) if p.starts_with("/repos/o/r/git/commits/") => (200, json!({ "tree": { "sha": "t0" } })),
            ("POST", "/repos/o/r/git/blobs") => {
                let n = format!("b{}", s.blobs.len());
                s.blobs
                    .insert(n.clone(), b64.decode(v["content"].as_str().unwrap()).unwrap());
                (201, json!({ "sha": n }))
            }
            ("POST", "/repos/o/r/git/trees") => {
                let n = format!("t{}", s.trees.len() + 1);
                let entries = v["tree"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| {
                        (
                            e["path"].as_str().unwrap().to_owned(),
                            e["sha"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect();
                s.trees.insert(n.clone(), entries);
                (201, json!({ "sha": n }))
            }
            ("POST", "/repos/o/r/git/commits") => {
                let tree = v["tree"].as_str().unwrap().to_owned();
                for (path, blob) in s.trees.get(&tree).cloned().unwrap() {
                    if blob.is_empty() {
                        assert!(s.files.remove(&path).is_some(), "{path} is not there to delete");
                        continue;
                    }
                    let bytes = s.blobs[&blob].clone();
                    s.files.insert(path, bytes);
                }
                s.commits += 1;
                (201, json!({ "sha": format!("c{}", s.commits) }))
            }
            ("GET", p) if p.starts_with("/repos/o/r/git/trees/") => {
                let list: Vec<Value> = s
                    .files
                    .iter()
                    .map(|(p, b)| json!({ "path": p, "type": "blob", "sha": crate::work::sha(b) }))
                    .collect();
                (200, json!({ "tree": list, "truncated": false }))
            }
            ("GET", p) if p.starts_with("/repos/o/r/git/blobs/") => {
                let sha = p.rsplit('/').next().unwrap();
                match s.files.values().find(|b| crate::work::sha(b) == sha) {
                    Some(b) => (200, json!({ "content": b64.encode(b), "encoding": "base64" })),
                    None => (404, json!({})),
                }
            }
            ("PATCH", "/repos/o/r/git/refs/heads/main") => {
                s.head = v["sha"].as_str().map(str::to_owned);
                s.past.push((s.head.clone().unwrap(), s.files.clone()));
                (200, json!({}))
            }
            ("GET", "/repos/o/r/releases/tags/dot-files") => {
                if s.release {
                    (200, json!({ "id": 7, "assets": [] }))
                } else {
                    (404, json!({ "message": "Not Found" }))
                }
            }
            ("POST", "/repos/o/r/releases") => {
                assert!(s.head.is_some(), "a release needs a commit");
                s.release = true;
                (201, json!({ "id": 7, "assets": [] }))
            }
            ("GET", "/repos/o/r/releases/7/assets") => {
                let list: Vec<Value> = s
                    .assets
                    .iter()
                    .map(|(n, b)| json!({ "name": n, "size": b.len(), "id": asset_id(n) }))
                    .collect();
                (200, json!(list))
            }
            ("POST", "/repos/o/r/releases/7/assets") => {
                let name = url.split("name=").nth(1).unwrap().to_owned();
                if s.assets.contains_key(&name) {
                    return (422, json!({ "errors": [{ "code": "already_exists" }] }));
                }
                s.assets.insert(name, body.to_vec());
                (201, json!({}))
            }
            (m, p) if p.starts_with("/repos/o/r/releases/assets/") => {
                let id: u64 = p.rsplit('/').next().unwrap().parse().unwrap();
                let Some(name) = s.assets.keys().find(|n| asset_id(n) == id).cloned() else { return (404, json!({})) };
                match m {
                    "GET" => (200, json!({ "raw": s.assets[&name] })),
                    "DELETE" => {
                        s.assets.remove(&name);
                        (204, json!({}))
                    }
                    _ => (404, json!({})),
                }
            }
            ("GET", "/repos/o/r/pages") => {
                if s.pages {
                    (200, json!({ "html_url": "https://o.github.io/r/" }))
                } else {
                    (404, json!({}))
                }
            }
            ("POST", "/repos/o/r/pages") => {
                s.pages = true;
                (201, json!({ "html_url": "https://o.github.io/r/" }))
            }
            _ => (404, json!({ "message": format!("fake: no route {method} {path}") })),
        }
    }
}
