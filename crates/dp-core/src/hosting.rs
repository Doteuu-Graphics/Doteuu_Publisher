//! Where the publish folder goes (PUBLISHER_PLAN §6, Core HOSTING H-002).
//!
//! - none: the local publish folder only; the admin copies it to a web folder (method A).
//! - GitHub (method B): `distribution.json` and manifests are committed to a public repository and
//!   served by GitHub Pages; the admin's own files (`objects/`) become release assets, so the
//!   manifests point at them by absolute address.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Result, invalid, io};
use crate::export::Published;
use crate::github::{GitHub, check_name};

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
            std::fs::write(&path, bytes).map_err(io("write", &path))?;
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

/// After a local publish: release assets first (manifests point at them), then one commit with
/// `distribution.json` and the new manifests. A failure before the commit leaves players on the
/// previous release.
/// Folder in the repository where projects are kept for restoring (public, like everything there)
pub const BACKUP_DIR: &str = ".publisher";

/// The project file and its translations, kept in the repository so a reinstalled Publisher can
/// bring the project back (`import`). No secrets live in either. `files/` is not included.
pub fn backup_files(project: &crate::project::Project, project_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let base = format!("{BACKUP_DIR}/projects/{}", project.id);
    let mut bytes = serde_json::to_vec_pretty(project).expect("project serializes");
    bytes.push(b'\n');
    let mut out = vec![
        (
            format!("{BACKUP_DIR}/repo.json"),
            br#"{ "format": "dot.publisher-repo", "version": 1 }
"#
            .to_vec(),
        ),
        (format!("{base}/{}", crate::store::PROJECT_FILE), bytes),
    ];
    let tdir = project_dir.join(crate::l10n::TRANSLATIONS_DIR);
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
    out
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteProject {
    pub id: String,
    pub name: String,
    pub minecraft: String,
}

/// Projects kept in a repository by an earlier publish
pub fn remote_projects(gh: &GitHub, owner: &str, repo: &str, branch: &str) -> Result<Vec<RemoteProject>> {
    let mut out = Vec::new();
    for (id, dir) in gh
        .list_dir(owner, repo, branch, &format!("{BACKUP_DIR}/projects"))?
        .unwrap_or_default()
    {
        if !dir || crate::project::check_id(&id, "project").is_err() {
            continue;
        }
        let path = format!("{BACKUP_DIR}/projects/{id}/{}", crate::store::PROJECT_FILE);
        if let Some(bytes) = gh.file(owner, repo, branch, &path)?
            && let Ok(p) = serde_json::from_slice::<crate::project::Project>(&bytes)
        {
            out.push(RemoteProject {
                id,
                name: p.name,
                minecraft: p.minecraft,
            });
        }
    }
    Ok(out)
}

/// Brings a project back from the repository into this PC's Publisher
pub fn import(
    gh: &GitHub,
    store: &crate::store::Store,
    owner: &str,
    repo: &str,
    branch: &str,
    id: &str,
) -> Result<crate::project::Project> {
    crate::project::check_id(id, "project")?;
    let base = format!("{BACKUP_DIR}/projects/{id}");
    let bytes = gh
        .file(owner, repo, branch, &format!("{base}/{}", crate::store::PROJECT_FILE))?
        .ok_or_else(|| invalid(format!("{owner}/{repo}에 {id} 프로젝트가 없어요")))?;
    let mut project: crate::project::Project =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("저장소의 프로젝트 파일을 읽지 못했어요 ({e})")))?;
    if project.id != id {
        return Err(invalid("저장소의 프로젝트 파일 id가 폴더 이름과 달라요"));
    }
    // keep publishing to the repository it came from
    let release = match &project.storage {
        Some(Storage::GitHub { release, .. }) => release.clone(),
        None => default_release(),
    };
    project.storage = Some(Storage::GitHub {
        owner: owner.into(),
        repo: repo.into(),
        branch: branch.into(),
        release,
    });
    store.create(&project)?;
    let dir = store.project_dir(id)?;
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
    Ok(project)
}

pub fn upload(
    gh: &GitHub,
    storage: &Storage,
    publish_dir: &Path,
    published: &Published,
    backup: &[(String, Vec<u8>)],
    progress: &dyn Fn(&str),
) -> Result<Uploaded> {
    storage.validate()?;
    let Storage::GitHub {
        owner,
        repo,
        branch,
        release,
    } = storage;
    let info = gh.repo(owner, repo)?;
    if info.private {
        return Err(invalid(
            "비공개 저장소의 릴리스 파일은 플레이어가 받을 수 없어요. 공개 저장소를 쓰세요.",
        ));
    }
    if !info.can_push {
        return Err(invalid(format!("{}에 쓸 권한이 없어요.", info.full_name)));
    }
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
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut names: Vec<String> = vec![published.client_manifest.clone()];
    names.extend(published.server_manifests.iter().map(|(_, n)| n.clone()));
    names.push("distribution.json".into());
    for n in names {
        let p = publish_dir.join(&n);
        files.push((n, std::fs::read(&p).map_err(io("read", &p))?));
    }
    // Pages serves files as they are (no Jekyll build)
    files.push((".nojekyll".into(), Vec::new()));
    files.extend(backup.iter().cloned());
    let commit = gh.commit_files(
        owner,
        repo,
        branch,
        &files,
        &format!("publish: {}", published.updated_at),
    )?;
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
    }

    pub fn serve(state: Arc<Mutex<Fake>>, token: &'static str) -> String {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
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
                    route(&state, &method, &url, &body)
                };
                let _ = req.respond(
                    tiny_http::Response::from_data(serde_json::to_vec(&out).unwrap()).with_status_code(status),
                );
            }
        });
        addr
    }

    fn route(state: &Arc<Mutex<Fake>>, method: &str, url: &str, body: &[u8]) -> (u16, Value) {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut s = state.lock().unwrap();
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
                (200, json!(list))
            }
            ("POST", "/user/repos") => {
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
                json!({ "full_name": "o/r", "default_branch": "main", "private": false, "permissions": { "push": true }, "html_url": "https://github.com/o/r" }),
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
            ("GET", p) if p.starts_with("/repos/o/r/contents/") => {
                let path = &p["/repos/o/r/contents/".len()..];
                if let Some(f) = s.files.get(path) {
                    return (200, json!({ "content": b64.encode(f) }));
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
                            e["sha"].as_str().unwrap().to_owned(),
                        )
                    })
                    .collect();
                s.trees.insert(n.clone(), entries);
                (201, json!({ "sha": n }))
            }
            ("POST", "/repos/o/r/git/commits") => {
                let tree = v["tree"].as_str().unwrap().to_owned();
                for (path, blob) in s.trees.get(&tree).cloned().unwrap() {
                    let bytes = s.blobs[&blob].clone();
                    s.files.insert(path, bytes);
                }
                s.commits += 1;
                (201, json!({ "sha": format!("c{}", s.commits) }))
            }
            ("PATCH", "/repos/o/r/git/refs/heads/main") => {
                s.head = v["sha"].as_str().map(str::to_owned);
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
                    .map(|(n, b)| json!({ "name": n, "size": b.len() }))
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
