//! The work repository: a private GitHub repository that keeps whole projects, so another PC can
//! go on with them (D-P14). Unlike the public backup (`hosting::backup_files`) it holds the admin's
//! own files too, and it is written without publishing.
//!
//! ```text
//! work/<project>/snapshot.json    what the save holds: path → sha256, size
//! work/<project>/project/…        project and server files, translations, small own files
//! release "dot-files"             larger own files, named by their sha256
//! ```
//! A save is one commit, so a half-finished save is never seen. Which PC has newer work follows
//! from content hashes, not clocks: this PC remembers the save it last shared with the repository
//! (`work-state.json`), and compares it with what it has now and with what the repository has.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::dist::{DIST_FILE, Dist, WorkRepo};
use crate::error::{Result, invalid, io};
use crate::github::GitHub;
use crate::project::{Project, check_id};
use crate::store::{FILES_DIR, PROJECT_FILE, Store};

const ROOT: &str = "work";
const SNAPSHOT: &str = "snapshot.json";
const FORMAT: &str = "dot.publisher-work";
/// Newest save this publisher reads
const VERSION: u32 = 2;
/// Release that holds the larger files, and the private files the Server Engine fetches
pub const RELEASE: &str = "dot-files";
/// Own files up to this size go into the commit, larger ones into the release
const IN_COMMIT: u64 = 512 * 1024;
const STATE_FILE: &str = "work-state.json";
/// `updatedAt` of the published `distribution.json` this PC last knew
pub const PUBLISHED_FILE: &str = "published.json";
const HISTORY_FILE: &str = "publish-history.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub format: String,
    pub version: u32,
    /// Project id
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub servers: Vec<String>,
    pub saved_at: String,
    /// Hash over every path and its content
    pub content: String,
    pub files: Vec<Entry>,
}

/// The save this PC last shared with the repository
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    /// `owner/repo` it was shared with
    #[serde(default)]
    repository: String,
    content: String,
    saved_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    /// Nothing saved in the repository yet
    Unsaved,
    /// Both have the same
    Same,
    /// This PC has changes the repository does not have
    Ahead,
    /// Another PC saved something newer; this PC has no changes of its own
    Behind,
    /// Both changed
    Diverged,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub standing: Standing,
    /// When the repository's save was made (or the last one this PC knows, without asking GitHub)
    pub saved_at: Option<String>,
    /// Whether the repository was asked
    pub asked: bool,
}

enum Source {
    Bytes(Vec<u8>),
    File(PathBuf),
}

struct Local {
    entry: Entry,
    source: Source,
}

impl Local {
    fn read(&self) -> Result<Vec<u8>> {
        match &self.source {
            Source::Bytes(b) => Ok(b.clone()),
            Source::File(p) => {
                let b = std::fs::read(p).map_err(io("read", p))?;
                // what is saved must be what its name and the listing say
                if sha(&b) != self.entry.sha256 {
                    return Err(invalid("저장하는 동안 파일이 바뀌었어요. 다시 저장하세요."));
                }
                Ok(b)
            }
        }
    }
}

pub(crate) fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// SHA-256 of a file, remembered while its size and time stay the same (the status is asked often)
fn sha_of_file(path: &Path) -> Result<(String, u64)> {
    type Seen = HashMap<PathBuf, (u64, SystemTime, String)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let meta = std::fs::metadata(path).map_err(io("read", path))?;
    let (len, time) = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
    if let Some((l, t, h)) = SEEN.lock().expect("lock").get_or_insert_default().get(path)
        && (*l, *t) == (len, time)
    {
        return Ok((h.clone(), len));
    }
    let mut hasher = Sha256::new();
    let mut file = std::fs::File::open(path).map_err(io("read", path))?;
    std::io::copy(&mut file, &mut hasher).map_err(io("read", path))?;
    let hash = hex::encode(hasher.finalize());
    SEEN.lock().expect("lock").get_or_insert_default().insert(path.to_owned(), (len, time, hash.clone()));
    Ok((hash, len))
}

fn json_bytes<T: Serialize>(v: &T) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(v).expect("serializes");
    bytes.push(b'\n');
    bytes
}

/// Where a file of a save belongs on this PC. `None` for anything a save never holds.
fn place(store: &Store, id: &str, path: &str) -> Option<PathBuf> {
    crate::check::check_path(path).ok()?;
    if let Some(rest) = path.strip_prefix("servers/") {
        let (server, file) = rest.split_once('/')?;
        let known = file == PROJECT_FILE
            || file == crate::notices::NOTICES_FILE
            || file == crate::modpack::LISTING_FILE
            || file.starts_with(&format!("{FILES_DIR}/"))
            || file.starts_with(&format!("{}/", crate::l10n::TRANSLATIONS_DIR));
        return known.then(|| store.project_dir(server).ok().map(|d| d.join(file))).flatten();
    }
    [DIST_FILE, PUBLISHED_FILE, HISTORY_FILE]
        .contains(&path)
        .then(|| store.dist_dir(id).ok().map(|d| d.join(path)))
        .flatten()
}

fn walk(base: &str, dir: &Path, out: &mut Vec<Local>) -> Result<()> {
    let Ok(read) = std::fs::read_dir(dir) else { return Ok(()) };
    for e in read.flatten() {
        let path = e.path();
        let meta = std::fs::symlink_metadata(&path).map_err(io("read", &path))?;
        let rel = format!("{base}/{}", e.file_name().to_string_lossy());
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk(&rel, &path, out)?;
            continue;
        }
        crate::check::check_path(&rel).map_err(|m| invalid(format!("작업 저장소에 둘 수 없는 이름이에요. {m}")))?;
        let (sha256, size) = sha_of_file(&path)?;
        out.push(Local { entry: Entry { path: rel, sha256, size }, source: Source::File(path) });
    }
    Ok(())
}

/// Everything a save holds, as it is on this PC now
fn gather(store: &Store, dist: &Dist) -> Result<Vec<Local>> {
    let mut out = Vec::new();
    let mut bytes = |path: String, b: Vec<u8>| {
        out.push(Local { entry: Entry { path, sha256: sha(&b), size: b.len() as u64 }, source: Source::Bytes(b) });
    };
    // the publish folder is a place on this PC
    let mut shared = dist.clone();
    shared.publish_dir = "publish".into();
    bytes(DIST_FILE.into(), json_bytes(&shared));
    let dir = store.dist_dir(&dist.id)?;
    for name in [PUBLISHED_FILE, HISTORY_FILE] {
        if let Ok(b) = std::fs::read(dir.join(name)) {
            bytes(name.into(), b);
        }
    }
    for id in &dist.servers {
        let mut server = store.load(id)?;
        server.storage = None;
        server.publish_dir = "publish".into();
        bytes(format!("servers/{id}/{PROJECT_FILE}"), json_bytes(&server));
        let dir = store.project_dir(id)?;
        for name in [crate::notices::NOTICES_FILE, crate::modpack::LISTING_FILE] {
            if let Ok(b) = std::fs::read(dir.join(name)) {
                bytes(format!("servers/{id}/{name}"), b);
            }
        }
    }
    for id in &dist.servers {
        let dir = store.project_dir(id)?;
        for name in [FILES_DIR, crate::l10n::TRANSLATIONS_DIR] {
            walk(&format!("servers/{id}/{name}"), &dir.join(name), &mut out)?;
        }
    }
    out.sort_by(|a, b| a.entry.path.cmp(&b.entry.path));
    Ok(out)
}

fn content<'a>(files: impl Iterator<Item = &'a Entry>) -> String {
    let mut h = Sha256::new();
    for f in files {
        h.update(f.path.as_bytes());
        h.update([0]);
        h.update(f.sha256.as_bytes());
        h.update([b'\n']);
    }
    hex::encode(h.finalize())
}

fn read_state(store: &Store, dist: &Dist, work: &WorkRepo) -> Option<State> {
    let bytes = std::fs::read(store.dist_dir(&dist.id).ok()?.join(STATE_FILE)).ok()?;
    serde_json::from_slice::<State>(&bytes).ok().filter(|s| s.repository == format!("{}/{}", work.owner, work.repo))
}

fn write_state(store: &Store, id: &str, work: &WorkRepo, snapshot: &Snapshot) -> Result<()> {
    let path = store.dist_dir(id)?.join(STATE_FILE);
    let state = State {
        repository: format!("{}/{}", work.owner, work.repo),
        content: snapshot.content.clone(),
        saved_at: snapshot.saved_at.clone(),
    };
    std::fs::write(&path, json_bytes(&state)).map_err(io("write", &path))
}

/// What the repository has for a project
struct Remote {
    head: Option<String>,
    /// Path in the save → blob
    blobs: HashMap<String, String>,
    snapshot: Option<Snapshot>,
}

/// Where a save keeps a file of a server's folder
pub(crate) fn saved_path(dist: &str, server: &str, file: &str) -> String {
    format!("{}servers/{server}/{file}", folder(dist))
}

/// Version 2: a server sends files with `sync: update` (older publishers cannot open it)
fn version(store: &Store, dist: &Dist) -> u32 {
    let updates = |id: &String| {
        store.load(id).is_ok_and(|p| p.items.iter().flat_map(|i| &i.placements).any(|p| p.sync == crate::project::SyncPolicy::Update))
    };
    if dist.servers.iter().any(updates) { 2 } else { 1 }
}

fn folder(id: &str) -> String {
    format!("{ROOT}/{id}/project/")
}

fn read_snapshot(gh: &GitHub, work: &WorkRepo, id: &str, sha: &str) -> Result<Snapshot> {
    let s: Snapshot = serde_json::from_slice(&gh.blob(&work.owner, &work.repo, sha)?)
        .map_err(|e| invalid(format!("작업 저장소의 {id} 저장본을 읽지 못했어요 ({e})")))?;
    if s.format != FORMAT || s.id != id {
        return Err(invalid(format!("작업 저장소의 {id} 저장본이 올바르지 않아요")));
    }
    if s.version > VERSION {
        return Err(invalid("더 새 도트 퍼블리셔에서 저장한 작업이에요. 퍼블리셔를 업데이트하세요."));
    }
    Ok(s)
}

fn remote(gh: &GitHub, work: &WorkRepo, id: &str) -> Result<Remote> {
    let Some(head) = gh.head(&work.owner, &work.repo, &work.branch)? else {
        return Ok(Remote { head: None, blobs: HashMap::new(), snapshot: None });
    };
    let tree = gh.tree(&work.owner, &work.repo, &head)?;
    let at = format!("{ROOT}/{id}/{SNAPSHOT}");
    let snapshot = match tree.iter().find(|f| f.path == at) {
        Some(f) => Some(read_snapshot(gh, work, id, &f.sha)?),
        None => None,
    };
    let base = folder(id);
    let blobs = tree
        .into_iter()
        .filter_map(|f| f.path.strip_prefix(&base).map(|p| (p.to_owned(), f.sha.clone())))
        .collect();
    Ok(Remote { head: Some(head), blobs, snapshot })
}

fn standing(now: &str, base: Option<&State>, remote: Option<&str>) -> Standing {
    let Some(remote) = remote else { return Standing::Unsaved };
    let base = base.map(|s| s.content.as_str());
    match () {
        _ if remote == now => Standing::Same,
        _ if base == Some(remote) => Standing::Ahead,
        _ if base == Some(now) => Standing::Behind,
        _ => Standing::Diverged,
    }
}

fn work_of(dist: &Dist) -> Result<&WorkRepo> {
    dist.work.as_ref().ok_or_else(|| invalid("이 프로젝트에는 작업 저장소가 없어요. 프로젝트 설정에서 정하세요."))
}

/// Where this PC stands. Without `gh` only local changes are seen, which costs no request.
pub fn status(gh: Option<&GitHub>, store: &Store, dist: &Dist) -> Result<Status> {
    let work = work_of(dist)?;
    let now = content(gather(store, dist)?.iter().map(|l| &l.entry));
    let base = read_state(store, dist, work);
    let Some(gh) = gh else {
        let standing = match &base {
            None => Standing::Unsaved,
            Some(b) if b.content == now => Standing::Same,
            Some(_) => Standing::Ahead,
        };
        return Ok(Status { standing, saved_at: base.map(|b| b.saved_at), asked: false });
    };
    let snapshot = remote(gh, work, &dist.id)?.snapshot;
    let standing = standing(&now, base.as_ref(), snapshot.as_ref().map(|s| s.content.as_str()));
    if let (Standing::Same, Some(s)) = (standing, &snapshot) {
        write_state(store, &dist.id, work, s)?;
    }
    Ok(Status { standing, saved_at: snapshot.map(|s| s.saved_at), asked: true })
}

/// The repository must be private: it holds files that may not be passed on
pub fn check_repo(gh: &GitHub, work: &WorkRepo) -> Result<()> {
    let info = gh.repo(&work.owner, &work.repo)?;
    if !info.private {
        return Err(invalid(format!(
            "{}는 공개 저장소예요. 작업 저장소에는 나눠 주면 안 되는 파일도 들어가니 비공개 저장소를 쓰세요.",
            info.full_name
        )));
    }
    if !info.can_push {
        return Err(invalid(format!("{}에 쓸 권한이 없어요.", info.full_name)));
    }
    Ok(())
}

/// Files stored in the release, name (sha256) → asset id
pub fn put_assets(
    gh: &GitHub,
    work: &WorkRepo,
    files: &[(String, &dyn Fn() -> Result<Vec<u8>>)],
    progress: &dyn Fn(&str),
) -> Result<HashMap<String, u64>> {
    if files.is_empty() {
        return Ok(HashMap::new());
    }
    let rel = gh.release(&work.owner, &work.repo, RELEASE, &work.branch)?;
    let have = gh.asset_ids(&work.owner, &work.repo, rel.id)?;
    let missing: Vec<_> = files.iter().filter(|(n, _)| !have.contains_key(n)).collect();
    if have.len() + missing.len() > 1000 {
        return Err(invalid("작업 저장소의 파일이 1000개를 넘었어요. 새 작업 저장소를 만들어 옮겨 주세요."));
    }
    for (i, (name, read)) in missing.iter().enumerate() {
        progress(&format!("비공개 저장소에 파일 올리는 중 {}/{}", i + 1, missing.len()));
        gh.upload_asset(&work.owner, &work.repo, rel.id, name, read()?)?;
    }
    let all = if missing.is_empty() { have } else { gh.asset_ids(&work.owner, &work.repo, rel.id)? };
    files
        .iter()
        .map(|(n, _)| {
            let (id, _) = all.get(n).ok_or_else(|| invalid(format!("{n}: 올린 파일을 찾지 못했어요")))?;
            Ok((n.clone(), *id))
        })
        .collect()
}

/// Saves the project as it is now. Refuses when another PC saved something this PC has not seen,
/// unless `force`.
pub fn save(gh: &GitHub, store: &Store, dist: &Dist, force: bool, progress: &dyn Fn(&str)) -> Result<Status> {
    let work = work_of(dist)?;
    check_repo(gh, work)?;
    progress("바뀐 것 살펴보는 중");
    let local = gather(store, dist)?;
    let now = content(local.iter().map(|l| &l.entry));
    let remote = remote(gh, work, &dist.id)?;
    let base = read_state(store, dist, work);
    let stand = standing(&now, base.as_ref(), remote.snapshot.as_ref().map(|s| s.content.as_str()));
    if stand == Standing::Same {
        let s = remote.snapshot.expect("same as something");
        write_state(store, &dist.id, work, &s)?;
        return Ok(Status { standing: Standing::Same, saved_at: Some(s.saved_at), asked: true });
    }
    if !force && matches!(stand, Standing::Behind | Standing::Diverged) {
        return Err(invalid("다른 PC에서 저장한 더 새 작업이 있어요. 먼저 받거나, 이 PC의 내용으로 덮어쓸지 정하세요."));
    }
    let in_commit = |e: &Entry| !e.path.contains(&format!("/{FILES_DIR}/")) || e.size <= IN_COMMIT;
    let readers: Vec<(String, Box<dyn Fn() -> Result<Vec<u8>> + '_>)> = {
        let mut seen = std::collections::HashSet::new();
        local
            .iter()
            .filter(|l| !in_commit(&l.entry) && seen.insert(l.entry.sha256.clone()))
            .map(|l| (l.entry.sha256.clone(), Box::new(move || l.read()) as Box<dyn Fn() -> Result<Vec<u8>>>))
            .collect()
    };
    let refs: Vec<(String, &dyn Fn() -> Result<Vec<u8>>)> = readers.iter().map(|(n, f)| (n.clone(), f.as_ref())).collect();
    put_assets(gh, work, &refs, progress)?;

    let old: HashMap<&str, &str> = remote
        .snapshot
        .iter()
        .flat_map(|s| s.files.iter().map(|f| (f.path.as_str(), f.sha256.as_str())))
        .collect();
    let base_path = folder(&dist.id);
    let mut files = Vec::new();
    for l in local.iter().filter(|l| in_commit(&l.entry)) {
        let same = old.get(l.entry.path.as_str()) == Some(&l.entry.sha256.as_str()) && remote.blobs.contains_key(&l.entry.path);
        if !same {
            files.push((format!("{base_path}{}", l.entry.path), l.read()?));
        }
    }
    let keep: std::collections::HashSet<&str> =
        local.iter().filter(|l| in_commit(&l.entry)).map(|l| l.entry.path.as_str()).collect();
    let remove: Vec<String> =
        remote.blobs.keys().filter(|p| !keep.contains(p.as_str())).map(|p| format!("{base_path}{p}")).collect();
    let snapshot = Snapshot {
        format: FORMAT.into(),
        version: version(store, dist),
        id: dist.id.clone(),
        name: dist.name.clone(),
        servers: dist.servers.iter().filter_map(|s| store.load(s).ok()).map(|s| s.name).collect(),
        saved_at: crate::time::now_rfc3339(),
        content: now,
        files: local.iter().map(|l| l.entry.clone()).collect(),
    };
    files.push((format!("{ROOT}/{}/{SNAPSHOT}", dist.id), json_bytes(&snapshot)));
    progress("작업 저장하는 중");
    gh.commit_changes(
        &work.owner,
        &work.repo,
        &work.branch,
        &files,
        &remove,
        &format!("work({}): {}", dist.id, snapshot.saved_at),
        remote.head.as_deref(),
    )?;
    write_state(store, &dist.id, work, &snapshot)?;
    Ok(Status { standing: Standing::Same, saved_at: Some(snapshot.saved_at), asked: true })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub id: String,
    pub name: String,
    pub servers: Vec<String>,
    pub saved_at: String,
}

/// Projects a work repository keeps
pub fn list(gh: &GitHub, work: &WorkRepo) -> Result<Vec<Kept>> {
    let Some(head) = gh.head(&work.owner, &work.repo, &work.branch)? else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for f in gh.tree(&work.owner, &work.repo, &head)? {
        let Some(id) = f
            .path
            .strip_prefix(&format!("{ROOT}/"))
            .and_then(|p| p.strip_suffix(&format!("/{SNAPSHOT}")))
            .filter(|id| check_id(id, "project").is_ok())
        else {
            continue;
        };
        let s = read_snapshot(gh, work, id, &f.sha)?;
        out.push(Kept { id: s.id, name: s.name, servers: s.servers, saved_at: s.saved_at });
    }
    Ok(out)
}

/// Takes the repository's save onto this PC. What was here goes to the trash folder, never away.
/// Refuses when this PC has changes of its own, unless `force`.
pub fn load(gh: &GitHub, store: &Store, work: &WorkRepo, id: &str, force: bool, progress: &dyn Fn(&str)) -> Result<Dist> {
    check_id(id, "project")?;
    progress("작업 저장소 살펴보는 중");
    let remote = remote(gh, work, id)?;
    let snapshot = remote.snapshot.ok_or_else(|| invalid(format!("작업 저장소에 {id} 프로젝트가 없어요")))?;
    let here = match store.load_dist(id) {
        Ok(d) => Some(d),
        Err(crate::Error::NotFound(_)) => None,
        Err(e) => return Err(e),
    };
    let mut local: HashMap<String, PathBuf> = HashMap::new();
    if let Some(d) = &here {
        let files = gather(store, d)?;
        let now = content(files.iter().map(|l| &l.entry));
        let base = read_state(store, d, work);
        if !force && base.is_none_or(|b| b.content != now) && now != snapshot.content {
            return Err(invalid("이 PC에 아직 저장하지 않은 작업이 있어요. 받으면 이 PC의 내용은 휴지통 폴더로 옮겨져요."));
        }
        for l in files {
            if let Source::File(p) = l.source {
                local.insert(l.entry.sha256, p);
            }
        }
    }

    // everything is downloaded and checked before anything here changes
    let incoming = Store::at(store.root().join("incoming"));
    let _ = std::fs::remove_dir_all(incoming.root());
    let result = (|| -> Result<Dist> {
        let mut assets: Option<HashMap<String, (u64, u64)>> = None;
        let mut servers: BTreeMap<String, ()> = BTreeMap::new();
        for (i, f) in snapshot.files.iter().enumerate() {
            progress(&format!("작업 받는 중 {}/{}", i + 1, snapshot.files.len()));
            let to = place(&incoming, id, &f.path).ok_or_else(|| invalid(format!("저장본에 알 수 없는 파일이 있어요: {}", f.path)))?;
            if let Some((server, _)) = f.path.strip_prefix("servers/").and_then(|r| r.split_once('/')) {
                servers.insert(server.to_owned(), ());
            }
            let parent = to.parent().expect("inside a folder");
            std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
            if let Some(from) = local.get(&f.sha256) {
                std::fs::copy(from, &to).map_err(io("copy", from))?;
                continue;
            }
            let bytes = match remote.blobs.get(&f.path) {
                Some(blob) => gh.blob(&work.owner, &work.repo, blob)?,
                None => {
                    if assets.is_none() {
                        let rel = gh.release(&work.owner, &work.repo, RELEASE, &work.branch)?;
                        assets = Some(gh.asset_ids(&work.owner, &work.repo, rel.id)?);
                    }
                    let (asset, _) = assets
                        .as_ref()
                        .and_then(|a| a.get(&f.sha256))
                        .ok_or_else(|| invalid(format!("작업 저장소에 {} 파일이 없어요", f.path)))?;
                    gh.download_asset(&work.owner, &work.repo, *asset, f.size)?
                }
            };
            if bytes.len() as u64 != f.size || sha(&bytes) != f.sha256 {
                return Err(invalid(format!("{}: 받은 파일이 저장본과 달라요", f.path)));
            }
            std::fs::write(&to, &bytes).map_err(io("write", &to))?;
        }
        let mut dist = incoming.load_dist(id)?;
        for s in &dist.servers {
            incoming.load(s)?;
            std::fs::create_dir_all(incoming.project_dir(s)?.join(FILES_DIR)).map_err(io("create folder", incoming.root()))?;
            if let Some(other) = store.dist_of(s).filter(|d| d.id != id) {
                return Err(invalid(format!("서버 {s}는 이 PC의 {} 프로젝트에 이미 있어요", other.name)));
            }
        }
        if servers.keys().any(|s| !dist.servers.contains(s)) {
            return Err(invalid("저장본에 프로젝트에 없는 서버가 있어요"));
        }
        if let Some(h) = &here {
            dist.publish_dir = h.publish_dir.clone();
        }
        dist.work = Some(work.clone());
        dist.schema_version = dist.schema_version.max(2);
        incoming.save_dist(&dist)?;
        write_state(&incoming, id, work, &snapshot)?;
        Ok(dist)
    })();
    let dist = match result {
        Ok(d) => d,
        Err(e) => {
            let _ = std::fs::remove_dir_all(incoming.root());
            return Err(e);
        }
    };
    progress("이 PC에 놓는 중");
    swap(store, &incoming, here.as_ref(), &dist)?;
    let _ = std::fs::remove_dir_all(incoming.root());
    Ok(dist)
}

/// Old folders to the trash, new ones in their place. A failure on the way (a file open in another
/// program) puts everything back.
fn swap(store: &Store, incoming: &Store, old: Option<&Dist>, new: &Dist) -> Result<()> {
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut run = || -> Result<()> {
        let mut ids: Vec<&String> = old.iter().flat_map(|d| &d.servers).chain(&new.servers).collect();
        ids.sort();
        ids.dedup();
        for id in ids {
            let dir = store.project_dir(id)?;
            if dir.exists() {
                done.push((dir.clone(), store.to_trash(&dir, "servers", id)?));
            }
        }
        let dir = store.dist_dir(&new.id)?;
        if dir.exists() {
            done.push((dir.clone(), store.to_trash(&dir, "projects", &new.id)?));
        }
        let mut moves = vec![(incoming.dist_dir(&new.id)?, dir)];
        for id in &new.servers {
            moves.push((incoming.project_dir(id)?, store.project_dir(id)?));
        }
        for (from, to) in moves {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
            }
            std::fs::rename(&from, &to).map_err(io("move", &from))?;
            done.push((from, to));
        }
        Ok(())
    };
    let result = run();
    if result.is_err() {
        for (from, to) in done.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
    }
    result
}

// ---- what this PC knows about the published distribution ----

/// Remembers the `updatedAt` of the distribution this PC published or took over
pub fn note_published(store: &Store, id: &str, updated_at: &str) -> Result<()> {
    let path = store.dist_dir(id)?.join(PUBLISHED_FILE);
    std::fs::write(&path, json_bytes(&serde_json::json!({ "updatedAt": updated_at }))).map_err(io("write", &path))
}

/// The `updatedAt` of a distribution someone else published, if this PC never saw it. Publishing
/// over it would bring back this PC's older servers.
pub fn unseen_publish(store: &Store, dist: &Dist, hosted: &serde_json::Value) -> Option<String> {
    let theirs = hosted["updatedAt"].as_str()?;
    let dir = store.dist_dir(&dist.id).ok()?;
    let read = |name: &str| std::fs::read(dir.join(name)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let known = read(PUBLISHED_FILE)
        .and_then(|v| v["updatedAt"].as_str().map(str::to_owned))
        // published by a version that did not note it
        .or_else(|| read(HISTORY_FILE).and_then(|v| v[0]["at"].as_str().map(str::to_owned)));
    (known.as_deref() != Some(theirs)).then(|| theirs.to_owned())
}

/// Where a project's private files are, for building manifests: the work repository and the ids of
/// its release files. Not part of the project file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrivateFiles {
    pub repo: Option<WorkRepo>,
    pub ids: HashMap<String, u64>,
}

impl PrivateFiles {
    /// Address the Server Engine fetches with its token. Before the upload the id is 0.
    pub fn url(&self, sha: &str) -> Option<String> {
        let w = self.repo.as_ref()?;
        Some(crate::github::asset_api(crate::github::API, &w.owner, &w.repo, self.ids.get(sha).copied().unwrap_or(0)))
    }
}

/// Hashes of what may not be in a public repository: the files as they are published and as they
/// were put in (a translated copy has another hash)
pub fn private_hashes(store: &Store, dist: &Dist) -> Result<std::collections::BTreeSet<String>> {
    let mut out: std::collections::BTreeSet<String> =
        crate::export::private_objects(store, dist)?.into_iter().map(|(h, _)| h).collect();
    for id in &dist.servers {
        let dir = store.project_dir(id)?.join(FILES_DIR);
        for item in store.load(id)?.items.iter().filter(|i| i.private) {
            if let crate::project::ItemSource::Local { path, .. } = &item.source
                && dir.join(path).is_file()
            {
                out.insert(sha_of_file(&dir.join(path))?.0);
            }
        }
    }
    Ok(out)
}

pub fn has_private(project: &Project) -> bool {
    project.items.iter().any(|i| i.private)
}
