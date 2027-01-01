//! A Modrinth modpack (`.mrpack`) as one part of a server: "모드팩 넣기".
//!
//! The pack is read once: `modrinth.index.json` lists the mods (each at its own Modrinth
//! address), `overrides/` holds settings, data packs and resource packs. Every file is given a
//! side (client, server, both) and goes into the manifests by reference:
//!
//! - an index file keeps its original download address,
//! - an overrides file is named *inside the original pack* (`archives`, MANIFEST_V1 §2.9).
//!
//! So nothing of the pack is copied or uploaded: the launcher and the Server Engine take it from
//! where its author published it. What the Publisher keeps is the list ([`Listing`],
//! `modpack.json` in the server's folder) and the admin's own choices ([`Modpack`] in the project).
//!
//! Format: https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};

use crate::check::{check_path, client_reserved, server_reserved};
use crate::error::{Error, Result, invalid, io};
use crate::modrinth;
use crate::project::{CLIENT, ItemSource, Loader, LoaderKind, Project};

/// The pack's file list, in the server's folder
pub const LISTING_FILE: &str = "modpack.json";
/// `archives[].id` of the pack in the manifests
pub const ARCHIVE_ID: &str = "modpack";
/// Largest pack file read
const MAX_PACK: u64 = 1024 * 1024 * 1024;
const MAX_INDEX: u64 = 32 * 1024 * 1024;
const MAX_FILES: usize = 20_000;
/// Hosts a `.mrpack` may name (the format's own allow list)
const HOSTS: [&str; 4] = ["cdn.modrinth.com", "github.com", "raw.githubusercontent.com", "gitlab.com"];

/// Where a file of the pack goes
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Both,
    Client,
    Server,
    None,
}

impl Side {
    fn of(client: bool, server: bool) -> Self {
        match (client, server) {
            (true, true) => Self::Both,
            (true, false) => Self::Client,
            (false, true) => Self::Server,
            (false, false) => Self::None,
        }
    }
    pub fn client(self) -> bool {
        matches!(self, Self::Both | Self::Client)
    }
    pub fn server(self) -> bool {
        matches!(self, Self::Both | Self::Server)
    }
}

/// The modpack of a server, in its project file
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Modpack {
    pub project_id: String,
    pub slug: String,
    pub name: String,
    pub version_id: String,
    pub version_number: String,
    /// Modrinth license id of the pack
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub url: String,
    pub size: u64,
    pub sha512: String,
    /// The admin's own choice for a file, by [`PackFile::key`]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, Side>,
    /// Modrinth projects the pack brings (the compatibility check needs them)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provides: Vec<Provided>,
    /// What those need, by Modrinth project. `None`: not asked yet (the check asks once)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<BTreeMap<String, Vec<String>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provided {
    pub project_id: String,
    pub name: String,
    pub side: Side,
}

/// Everything in one version of a pack
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub version_id: String,
    pub name: String,
    pub version_number: String,
    pub minecraft: String,
    pub loader: Loader,
    pub files: Vec<PackFile>,
    /// What was left out and why
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFile {
    pub path: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha512: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Its own address (index files)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
    /// Its name inside the pack (overrides)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// Where the pack puts it
    pub side: Side,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl PackFile {
    /// What a choice is kept under: the Modrinth project (its file name changes with every
    /// version), else the path
    pub fn key(&self) -> &str {
        self.project_id.as_deref().unwrap_or(&self.path)
    }

    fn top(&self) -> &str {
        self.path.split_once('/').map_or("", |(d, _)| d)
    }

    /// Settings the game rewrites follow the pack only when the pack changes them
    pub fn sync(&self) -> &'static str {
        if self.path == "options.txt" {
            return "initial";
        }
        // shaderpacks/<name>.txt holds the player's shader settings
        let shader_settings = self.top() == "shaderpacks" && self.path.matches('/').count() == 1 && self.path.ends_with(".txt");
        match self.top() {
            "mods" | "resourcepacks" | "shaderpacks" | "datapacks" | "licenses" if !shader_settings => "enforce",
            _ => "update",
        }
    }
}

impl Modpack {
    pub fn side(&self, f: &PackFile) -> Side {
        self.choices.get(f.key()).copied().unwrap_or(f.side)
    }

    /// Recomputes `provides` from the list and the choices
    pub fn refresh(&mut self, listing: &Listing) {
        self.provides = listing
            .files
            .iter()
            .filter_map(|f| {
                Some(Provided {
                    project_id: f.project_id.clone()?,
                    name: f.name.clone().unwrap_or_else(|| file_name(&f.path).to_owned()),
                    side: self.side(f),
                })
            })
            .filter(|p| p.side != Side::None)
            .collect();
    }

    /// Keeps what the pack's mods need from their Modrinth versions
    pub fn learn_needs(&mut self, versions: &[modrinth::Version]) {
        let needs = versions.iter().filter_map(|v| {
            let mut ids: Vec<String> = v
                .dependencies
                .iter()
                .filter(|d| d.dependency_type == "required")
                .filter_map(|d| d.project_id.clone())
                .filter(|id| *id != v.project_id)
                .collect();
            ids.sort();
            ids.dedup();
            (!ids.is_empty()).then(|| (v.project_id.clone(), ids))
        });
        self.needs = Some(needs.collect());
    }

    /// Puts a file of the pack somewhere else than the pack says (`None`: as the pack says)
    pub fn choose(&mut self, listing: &Listing, key: &str, side: Option<Side>) -> Result<()> {
        let file = listing.files.iter().find(|f| f.key() == key).ok_or_else(|| Error::NotFound(key.to_owned()))?;
        match side.filter(|s| *s != file.side) {
            Some(s) => self.choices.insert(key.to_owned(), s),
            None => self.choices.remove(key),
        };
        self.refresh(listing);
        Ok(())
    }

    pub fn has(&self, project_id: &str) -> bool {
        self.provides.iter().any(|p| p.project_id == project_id)
    }
}

/// Server targets the pack goes to: the mod servers with the pack's loader
pub fn server_targets(project: &Project) -> Vec<String> {
    let kind = project.loader.as_ref().map(|l| l.kind.as_str());
    project
        .targets
        .iter()
        .filter(|t| t.software.name.mod_loader().is_some() && t.software.name.mod_loader() == kind)
        .map(|t| t.id.clone())
        .collect()
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

// ---------------------------------------------------------------- reading a pack

/// Folders and files only the game itself uses
fn client_only(path: &str) -> bool {
    const FOLDERS: [&str; 6] = ["resourcepacks", "shaderpacks", "licenses", "fancymenu_data", "journeymap", "local"];
    match path.split_once('/') {
        Some((top, _)) => FOLDERS.iter().any(|f| top.eq_ignore_ascii_case(f)),
        // files at the top: options.txt, licenses, readmes. A server keeps its own files there.
        None => true,
    }
}

/// `(project id, version id)` of a Modrinth CDN address
fn cdn_ids(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://cdn.modrinth.com/data/")?;
    let mut parts = rest.split('/');
    let project = parts.next()?;
    let version = (parts.next()? == "versions").then(|| parts.next())??;
    let ok = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric());
    (ok(project) && ok(version)).then(|| (project.to_owned(), version.to_owned()))
}

fn allowed_host(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|r| r.split(['/', '?', '#']).next())
        .is_some_and(|h| HOSTS.contains(&h.to_ascii_lowercase().as_str()))
        && !url.contains(char::is_whitespace)
}

fn loader_of(deps: &Value) -> Result<Loader> {
    for (key, kind) in [
        ("fabric-loader", LoaderKind::Fabric),
        ("neoforge", LoaderKind::Neoforge),
        ("forge", LoaderKind::Forge),
    ] {
        if let Some(v) = deps[key].as_str().filter(|v| !v.is_empty()) {
            return Ok(Loader { kind, version: v.to_owned() });
        }
    }
    if deps["quilt-loader"].is_string() {
        return Err(invalid("Quilt 모드팩은 아직 쓸 수 없어요. Fabric·NeoForge·Forge 모드팩을 골라 주세요."));
    }
    Err(invalid("모드 로더가 없는 모드팩이에요. Fabric·NeoForge·Forge 모드팩만 쓸 수 있어요."))
}

/// Reads a pack: every file with its side, without unpacking anything to disk
pub fn read(pack: impl Read + Seek, version_id: &str) -> Result<Listing> {
    let mut zip = zip::ZipArchive::new(pack).map_err(|_| invalid("모드팩 파일(.mrpack)을 읽지 못했어요."))?;
    let index: Value = {
        let f = zip
            .by_name("modrinth.index.json")
            .map_err(|_| invalid("모드팩에 modrinth.index.json이 없어요."))?;
        let mut bytes = Vec::new();
        f.take(MAX_INDEX).read_to_end(&mut bytes).map_err(|e| invalid(format!("모드팩 목록: {e}")))?;
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("모드팩 목록이 올바르지 않아요 ({e})")))?
    };
    if index["formatVersion"].as_u64() != Some(1) || index["game"].as_str() != Some("minecraft") {
        return Err(invalid("이 퍼블리셔가 모르는 형식의 모드팩이에요."));
    }
    let deps = &index["dependencies"];
    let minecraft = deps["minecraft"].as_str().ok_or_else(|| invalid("모드팩에 게임 버전이 없어요."))?.to_owned();
    let loader = loader_of(deps)?;

    let mut notes = Vec::new();
    // lowercase path → file; overrides of the same path win over the index
    let mut files: BTreeMap<String, PackFile> = BTreeMap::new();
    for f in index["files"].as_array().into_iter().flatten() {
        let path = f["path"].as_str().unwrap_or_default().to_owned();
        check_path(&path).map_err(invalid)?;
        let sha512 = f["hashes"]["sha512"].as_str().unwrap_or_default().to_ascii_lowercase();
        let size = f["fileSize"].as_u64();
        let urls: Vec<String> = f["downloads"].as_array().into_iter().flatten().filter_map(|u| u.as_str()).map(encode).filter(|u| allowed_host(u)).collect();
        let (Some(size), 128, false) = (size, sha512.len(), urls.is_empty()) else {
            return Err(invalid(format!("{path}: 크기·해시·받을 주소가 없거나 허용되지 않은 곳이에요.")));
        };
        let env = |side: &str| f["env"][side].as_str() != Some("unsupported");
        let server = env("server") && !client_only(&path);
        let ids = urls.iter().find_map(|u| cdn_ids(u));
        files.insert(
            path.to_lowercase(),
            PackFile {
                side: Side::of(env("client"), server),
                path,
                size,
                sha512: Some(sha512),
                sha256: None,
                urls,
                entry: None,
                project_id: ids.as_ref().map(|i| i.0.clone()),
                version_id: ids.map(|i| i.1),
                name: None,
                version: None,
            },
        );
    }

    // overrides: `overrides/` for both, then the side's own folder wins on that side
    let mut found: BTreeMap<(u8, String), PackFile> = BTreeMap::new();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i).map_err(|e| invalid(format!("모드팩: {e}")))?;
        let entry = e.name().map_err(|e| invalid(format!("모드팩: {e}")))?.into_owned();
        if e.is_dir() || entry.ends_with('/') {
            continue;
        }
        let Some((rank, path)) = [(0u8, "overrides/"), (1, "client-overrides/"), (2, "server-overrides/")]
            .iter()
            .find_map(|(r, p)| entry.strip_prefix(p).map(|rest| (*r, rest.to_owned())))
        else {
            continue;
        };
        if e.is_symlink() || check_path(&path).is_err() || check_path(&entry).is_err() {
            notes.push(format!("{path}: 이름을 쓸 수 없는 파일이라 뺐어요."));
            continue;
        }
        let mut hash = Sha256::new();
        let mut jar = (path.starts_with("mods/") && path.ends_with(".jar") && e.size() <= 200 * 1024 * 1024).then(Vec::new);
        let mut size = 0u64;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = e.read(&mut buf).map_err(|e| invalid(format!("{entry}: {e}")))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            size += n as u64;
            if size > MAX_PACK {
                return Err(invalid(format!("{path}: 너무 큰 파일이에요.")));
            }
            if let Some(j) = &mut jar {
                j.extend_from_slice(&buf[..n]);
            }
        }
        let mut side = match rank {
            1 => Side::Client,
            2 => Side::Server,
            _ => Side::of(true, !client_only(&path)),
        };
        let (mut name, mut version) = (None, None);
        // a jar says itself where it runs
        if let Some(info) = jar.and_then(|j| crate::jar::read(&j, file_name(&path)).ok()) {
            for k in &info.kinds {
                match k {
                    crate::jar::Kind::Mod { side: crate::jar::Side::Client, .. } if rank == 0 => side = Side::Client,
                    crate::jar::Kind::Mod { side: crate::jar::Side::Server, .. } if rank == 0 => side = Side::Server,
                    _ => {}
                }
            }
            (name, version) = (Some(info.name), info.version);
        }
        found.insert(
            (rank, path.to_lowercase()),
            PackFile {
                path,
                size,
                sha512: None,
                sha256: Some(hex::encode(hash.finalize())),
                urls: Vec::new(),
                entry: Some(entry),
                side,
                project_id: None,
                version_id: None,
                name,
                version,
            },
        );
        if found.len() + files.len() > MAX_FILES {
            return Err(invalid("파일이 너무 많은 모드팩이에요."));
        }
    }
    let mut out: Vec<PackFile> = Vec::new();
    for f in files.into_values().chain(found.into_values()) {
        // a later one (side folder over `overrides`, overrides over the index) takes its side
        for old in out.iter_mut().filter(|o| o.path.eq_ignore_ascii_case(&f.path)) {
            old.side = Side::of(old.side.client() && !f.side.client(), old.side.server() && !f.side.server());
        }
        out.push(f);
    }
    // places the launcher and the engine keep for themselves
    for f in &mut out {
        let client = f.side.client() && client_reserved(&f.path).is_none();
        let server = f.side.server() && server_reserved(&f.path, crate::project::SoftwareName::Fabric).is_none();
        if f.side != Side::None && !client && !server {
            notes.push(format!("{}: 런처·서버 엔진이 직접 관리하는 파일이라 뺐어요.", f.path));
        }
        f.side = Side::of(client, server);
    }
    out.retain(|f| f.side != Side::None);
    out.sort_by(|a, b| a.path.to_lowercase().cmp(&b.path.to_lowercase()));
    Ok(Listing {
        version_id: version_id.to_owned(),
        name: index["name"].as_str().unwrap_or("모드팩").chars().take(100).collect(),
        version_number: index["versionId"].as_str().unwrap_or("").chars().take(64).collect(),
        minecraft,
        loader,
        files: out,
        notes,
    })
}

/// Pack indexes may carry unencoded spaces in addresses
fn encode(url: &str) -> String {
    url.replace(' ', "%20")
}

/// Names and versions from Modrinth, and mods Modrinth itself calls client- or server-only.
/// Without a connection the file names stay.
fn describe(client: &modrinth::Client, listing: &mut Listing) {
    let ids = |f: fn(&PackFile) -> Option<String>| -> Vec<String> {
        let mut v: Vec<String> = listing.files.iter().filter_map(f).collect();
        v.sort();
        v.dedup();
        v
    };
    let (projects, versions) = (ids(|f| f.project_id.clone()), ids(|f| f.version_id.clone()));
    let mut titles = HashMap::new();
    for chunk in projects.chunks(100) {
        titles.extend(client.projects(chunk).unwrap_or_default().into_iter().map(|p| (p.id, p.title)));
    }
    let mut numbers = HashMap::new();
    for chunk in versions.chunks(100) {
        numbers.extend(client.versions_by_id(chunk).unwrap_or_default().into_iter().map(|v| (v.id, (v.version_number, v.environment))));
    }
    for f in &mut listing.files {
        f.name = f.name.take().or_else(|| f.project_id.as_ref().and_then(|id| titles.get(id).cloned()));
        if let Some((number, environment)) = f.version_id.as_ref().and_then(|id| numbers.get(id)) {
            f.version = Some(number.clone());
            // never the other way round: a file the pack keeps off a side stays off
            match environment.as_deref() {
                Some("client_only") if f.side == Side::Both => f.side = Side::Client,
                Some("dedicated_server_only") if f.side == Side::Both => f.side = Side::Server,
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------- fetching

/// Downloads to `dest`, checked against size and hash
fn download(url: &str, size: u64, sha512: &str, dest: &Path) -> Result<()> {
    let net = |e: ureq::Error| Error::Network(format!("{url}: {e}"));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(60 + size / (256 * 1024))))
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(net)?;
    let mut body = response.body_mut().with_config().limit(size + 1).reader();
    let mut file = std::fs::File::create(dest).map_err(io("write", dest))?;
    let mut hash = Sha512::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = body.read(&mut buf).map_err(|e| Error::Network(format!("{url}: {e}")))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(io("write", dest))?;
    }
    if total != size || hex::encode(hash.finalize()) != sha512 {
        return Err(Error::Network(format!("{url}: 받은 파일이 Modrinth의 크기·해시와 달라요.")));
    }
    Ok(())
}

/// A pack version from Modrinth: what it is and everything in it. The list is kept in the data
/// folder's cache; the pack file itself is deleted after reading.
pub fn fetch(client: &modrinth::Client, data_root: &Path, project: &str, version_id: &str, step: &dyn Fn(&str)) -> Result<(Modpack, Listing)> {
    step("모드팩 정보 확인하는 중");
    let page = client.project(project)?;
    if page.project_type != "modpack" {
        return Err(invalid(format!("{}은(는) 모드팩이 아니에요.", page.title)));
    }
    let version = client.version(version_id)?;
    if version.project_id != page.id {
        return Err(invalid("that version belongs to another project"));
    }
    let file = version
        .files
        .iter()
        .filter(|f| f.filename.to_ascii_lowercase().ends_with(".mrpack"))
        .find(|f| f.primary)
        .or_else(|| version.files.iter().find(|f| f.filename.to_ascii_lowercase().ends_with(".mrpack")))
        .ok_or_else(|| invalid("이 판에는 모드팩 파일(.mrpack)이 없어요."))?;
    if file.size > MAX_PACK || !allowed_host(&file.url) {
        return Err(invalid("받을 수 없는 모드팩 파일이에요(1GB보다 크거나 Modrinth 밖의 주소)."));
    }
    let mut pack = Modpack {
        project_id: page.id.clone(),
        slug: page.slug.clone(),
        name: page.title.chars().take(100).collect(),
        version_id: version.id.clone(),
        version_number: version.version_number.clone(),
        license: page.license.as_ref().map(|l| l.id.clone()),
        url: file.url.clone(),
        size: file.size,
        sha512: file.hashes.sha512.to_ascii_lowercase(),
        choices: BTreeMap::new(),
        provides: Vec::new(),
        needs: None,
    };
    let cache = data_root.join("cache").join("modpacks");
    std::fs::create_dir_all(&cache).map_err(io("create folder", &cache))?;
    let listed = cache.join(format!("{}.json", version.id));
    let listing = match read_listing(&listed, &version.id) {
        Some(l) => l,
        None => {
            step(&format!("모드팩 받는 중 ({} MB)", file.size / 1024 / 1024));
            let tmp = cache.join(format!("{}.part", version.id));
            let read_it = || -> Result<Listing> {
                download(&file.url, file.size, &pack.sha512, &tmp)?;
                step("모드팩 파일을 서버용·플레이어용으로 나누는 중");
                let mut listing = read(std::io::BufReader::new(std::fs::File::open(&tmp).map_err(io("read", &tmp))?), &version.id)?;
                step("모드 이름 확인하는 중");
                describe(client, &mut listing);
                Ok(listing)
            };
            let result = read_it();
            let _ = std::fs::remove_file(&tmp);
            let listing = result?;
            write_listing(&listed, &listing)?;
            listing
        }
    };
    pack.refresh(&listing);
    Ok((pack, listing))
}

fn read_listing(path: &Path, version_id: &str) -> Option<Listing> {
    let l: Listing = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (l.version_id == version_id).then_some(l)
}

fn write_listing(path: &Path, listing: &Listing) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(listing).expect("listing serializes")).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, path).map_err(io("write", path))
}

fn listing_path(project_dir: &Path) -> PathBuf {
    project_dir.join(LISTING_FILE)
}

/// The list of the project's pack. `None`: missing (a project brought back from its repository
/// without it, or damaged): put the same version in again.
pub fn listing(project: &Project, project_dir: &Path) -> Option<Listing> {
    read_listing(&listing_path(project_dir), &project.modpack.as_ref()?.version_id)
}

// ---------------------------------------------------------------- changing a project

/// Puts a pack into a project, or another version of it. The game version and loader follow the
/// pack; the admin's choices stay. Saved by the caller, with [`save_listing`].
pub fn put(project: &mut Project, mut pack: Modpack, listing: &Listing) -> Result<()> {
    if let Some(old) = &project.modpack
        && old.project_id == pack.project_id
    {
        pack.choices = old.choices.clone();
    }
    let kind = listing.loader.kind.as_str();
    if let Some(t) = project.targets.iter().find(|t| t.software.name.mod_loader().is_some_and(|l| l != kind)) {
        return Err(invalid(format!("{}은(는) {} 서버라 {kind} 모드팩을 넣을 수 없어요.", t.name, t.software.name.as_str())));
    }
    if !project.targets.iter().any(|t| t.software.name.mod_loader() == Some(kind)) {
        return Err(invalid(format!("이 모드팩은 {kind} 서버가 필요해요. 새 서버를 만들 때 모드팩을 고르면 서버도 맞게 만들어요.")));
    }
    project.minecraft = listing.minecraft.clone();
    project.loader = Some(listing.loader.clone());
    for t in project.targets.iter_mut().filter(|t| t.software.name.mod_loader() == Some(kind)) {
        t.software.version = listing.minecraft.clone();
    }
    if !project.client_managed.iter().any(|d| d == "mods") {
        project.client_managed.push("mods".into());
    }
    pack.refresh(listing);
    project.modpack = Some(pack);
    project.validate()
}

pub fn save_listing(project_dir: &Path, listing: Option<&Listing>) -> Result<()> {
    let path = listing_path(project_dir);
    match listing {
        Some(l) => write_listing(&path, l),
        None => {
            let _ = std::fs::remove_file(&path);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------- summary for the screen

/// Files and sizes per side and top folder
pub fn summary(pack: &Modpack, listing: &Listing) -> Value {
    let side = |on: fn(Side) -> bool| {
        let mut kinds: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for f in listing.files.iter().filter(|f| on(pack.side(f))) {
            let kind = match f.top() {
                k @ ("mods" | "resourcepacks" | "shaderpacks" | "datapacks" | "config") => k,
                _ => "other",
            };
            let e = kinds.entry(kind).or_default();
            // a shader pack unpacked into a folder is one pack, not hundreds
            e.0 += 1;
            e.1 += f.size;
        }
        let total: u64 = kinds.values().map(|k| k.1).sum();
        json!({
            "size": total,
            "files": kinds.values().map(|k| k.0).sum::<usize>(),
            "kinds": kinds.iter().map(|(k, (n, s))| json!({ "kind": k, "files": n, "size": s })).collect::<Vec<_>>(),
        })
    };
    json!({
        "name": pack.name, "versionNumber": pack.version_number, "versionId": pack.version_id,
        "projectId": pack.project_id, "slug": pack.slug, "license": pack.license,
        "minecraft": listing.minecraft, "loader": listing.loader, "size": pack.size,
        "client": side(Side::client), "server": side(Side::server), "notes": listing.notes,
    })
}

// ---------------------------------------------------------------- manifests

/// `archives[]` entry of the pack (MANIFEST_V1 §2.9)
pub fn archive_json(pack: &Modpack) -> Value {
    json!({
        "id": ARCHIVE_ID,
        "size": pack.size,
        "hashes": { "sha512": pack.sha512 },
        "sources": [{ "url": pack.url }],
        "origin": { "provider": "modrinth", "projectId": pack.project_id, "versionId": pack.version_id },
        "meta": { "name": pack.name, "version": pack.version_number, "url": format!("https://modrinth.com/modpack/{}", pack.slug) },
    })
}

/// The pack's file entries for one destination. `taken` are the paths and Modrinth projects the
/// admin put there themselves: those win over the pack's.
pub fn entries(pack: &Modpack, listing: &Listing, target: &str, taken: &dyn Fn(&str, Option<&str>) -> bool) -> Vec<Value> {
    let short = |s: &str, n: usize| -> String { s.chars().take(n).collect() };
    listing
        .files
        .iter()
        .filter(|f| {
            let side = pack.side(f);
            if target == CLIENT { side.client() } else { side.server() }
        })
        .filter(|f| !taken(&f.path, f.project_id.as_deref()))
        // a choice may put a file on the other side, where it is reserved
        .filter(|f| {
            if target == CLIENT {
                client_reserved(&f.path).is_none()
            } else {
                server_reserved(&f.path, crate::project::SoftwareName::Fabric).is_none()
            }
        })
        .map(|f| {
            let mut e = json!({ "path": f.path, "size": f.size, "hashes": {}, "sources": [] });
            if let Some(h) = &f.sha512 {
                e["hashes"]["sha512"] = json!(h);
            }
            if let Some(h) = &f.sha256 {
                e["hashes"]["sha256"] = json!(h);
            }
            e["sources"] = match &f.entry {
                Some(entry) => json!([{ "archive": ARCHIVE_ID, "entry": entry }]),
                None => f.urls.iter().map(|u| json!({ "url": u })).collect(),
            };
            if f.sync() != "enforce" {
                e["sync"] = json!(f.sync());
            }
            if let (Some(p), Some(v)) = (&f.project_id, &f.version_id) {
                e["origin"] = json!({ "provider": "modrinth", "projectId": p, "versionId": v });
            }
            // many small files share one name, so readers can say "COBBLEVERSE 설정" once
            let single = matches!(f.top(), "mods" | "resourcepacks" | "datapacks");
            let (name, version) = match (&f.name, single) {
                (Some(n), _) => (n.clone(), f.version.clone()),
                (None, true) => (file_name(&f.path).to_owned(), None),
                (None, false) => {
                    let what = match f.top() {
                        "config" => "설정",
                        "shaderpacks" => "쉐이더",
                        _ => "파일",
                    };
                    (format!("{} {what}", pack.name), Some(pack.version_number.clone()))
                }
            };
            e["meta"] = match version {
                Some(v) => json!({ "name": short(&name, 100), "version": short(&v, 64) }),
                None => json!({ "name": short(&name, 100) }),
            };
            e
        })
        .collect()
}

/// Paths and Modrinth projects the admin's own items use on `target`
pub fn own_projects(project: &Project, target: &str) -> Vec<String> {
    project
        .items
        .iter()
        .filter(|i| i.placements.iter().any(|p| p.target == target))
        .filter_map(|i| match &i.source {
            ItemSource::Modrinth { project_id, .. } => Some(project_id.clone()),
            ItemSource::Local { .. } | ItemSource::Dot { .. } => None,
        })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Cursor;

    const H: &str = "ab";

    /// A small pack shaped like real ones
    pub fn mrpack(mc: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
        let file = |path: &str, pid: &str, server: &str| {
            json!({ "path": path, "fileSize": 10, "hashes": { "sha1": "x", "sha512": H.repeat(64) },
                "env": { "client": "required", "server": server },
                "downloads": [format!("https://cdn.modrinth.com/data/{pid}/versions/v1/{path}")] })
        };
        let index = json!({
            "formatVersion": 1, "game": "minecraft", "versionId": "1.0", "name": "Test Pack",
            "dependencies": { "minecraft": mc, "fabric-loader": "0.17.2" },
            "files": [
                file("mods/cobblemon.jar", "MdwFAVRL", "required"),
                file("mods/sodium.jar", "AANobbMI", "unsupported"),
                file("resourcepacks/rp.zip", "rpackAAA", "required"),
            ],
        });
        let client_jar = crate::jar::tests::jar(&[("fabric.mod.json", r#"{"id":"hud","name":"HUD","version":"2","environment":"client"}"#)]);
        let mut buf = Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut buf);
        let index = index.to_string();
        let mut all: Vec<(&str, &[u8])> = vec![
            ("modrinth.index.json", index.as_bytes()),
            ("overrides/config/a.toml", b"a=1"),
            ("overrides/config/side.toml", b"both"),
            ("client-overrides/config/side.toml", b"client"),
            ("overrides/datapacks/dp.zip", b"dp"),
            ("overrides/mods/hud.jar", &client_jar),
            ("overrides/resourcepacks/extra.zip", b"rp"),
            ("overrides/options.txt", b"lang:en_us"),
            ("overrides/servers.dat", b"x"),
            ("overrides/server.properties", b"motd=x"),
            ("overrides/shaderpacks/S/a.fsh", b"s"),
            ("overrides/shaderpacks/S.txt", b"set"),
        ];
        all.extend_from_slice(extra);
        for (n, b) in all {
            z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
        buf.into_inner()
    }

    pub fn pack() -> Modpack {
        Modpack {
            project_id: "Jkb29YJU".into(),
            slug: "test-pack".into(),
            name: "Test Pack".into(),
            version_id: "v1".into(),
            version_number: "1.0".into(),
            license: None,
            url: "https://cdn.modrinth.com/data/Jkb29YJU/versions/v1/Test%20Pack.mrpack".into(),
            size: 5,
            sha512: H.repeat(64),
            choices: BTreeMap::new(),
            provides: Vec::new(),
            needs: None,
        }
    }

    #[test]
    fn splits_a_pack_between_the_sides() {
        let l = read(Cursor::new(mrpack("1.21.1", &[])), "v1").unwrap();
        assert_eq!((l.minecraft.as_str(), l.loader.version.as_str()), ("1.21.1", "0.17.2"));
        let sides = |p: &str| -> Vec<Side> { l.files.iter().filter(|f| f.path == p).map(|f| f.side).collect() };
        assert_eq!(sides("mods/cobblemon.jar"), [Side::Both]);
        assert_eq!(sides("mods/sodium.jar"), [Side::Client]);
        // packs say "required" for the server too; a server does not read resource packs
        assert_eq!(sides("resourcepacks/rp.zip"), [Side::Client]);
        assert_eq!(sides("resourcepacks/extra.zip"), [Side::Client]);
        assert_eq!(sides("datapacks/dp.zip"), [Side::Both]);
        assert_eq!(sides("mods/hud.jar"), [Side::Client]);
        assert_eq!(sides("options.txt"), [Side::Client]);
        // the client's own version of a file wins there, the shared one stays on the server
        let mut s = sides("config/side.toml");
        s.sort_by_key(|s| format!("{s:?}"));
        assert_eq!(s, [Side::Client, Side::Server]);
        assert!(sides("servers.dat").is_empty() && l.notes.iter().any(|n| n.contains("servers.dat")));
        // server.properties is the engine's; on the client it is only an unused file
        assert_eq!(sides("server.properties"), [Side::Client]);
        let f = |p: &str| l.files.iter().find(|f| f.path == p).unwrap().sync();
        assert_eq!((f("config/a.toml"), f("options.txt"), f("mods/sodium.jar")), ("update", "initial", "enforce"));
        assert_eq!((f("shaderpacks/S/a.fsh"), f("shaderpacks/S.txt")), ("enforce", "update"));
    }

    #[test]
    fn refuses_odd_packs() {
        assert!(read(Cursor::new(b"nope".to_vec()), "v").is_err());
        let l = read(Cursor::new(mrpack("1.21.1", &[("overrides/../evil", b"x"), ("overrides/config/nul.txt", b"x")])), "v").unwrap();
        assert!(!l.files.iter().any(|f| f.path.contains("evil") || f.path.contains("nul")));
        assert_eq!(l.notes.iter().filter(|n| n.contains("이름을 쓸 수 없는")).count(), 2);
        assert!(!allowed_host("https://cdn.modrinth.com.evil.example/x") && !allowed_host("http://cdn.modrinth.com/x"));
        assert!(loader_of(&json!({ "minecraft": "1.21.1", "quilt-loader": "0.29" })).is_err());
    }

    #[test]
    fn choices_and_own_items_win() {
        let l = read(Cursor::new(mrpack("1.21.1", &[])), "v1").unwrap();
        let mut p = pack();
        p.choices.insert("AANobbMI".into(), Side::None);
        p.choices.insert("mods/hud.jar".into(), Side::Both);
        p.refresh(&l);
        assert!(p.has("MdwFAVRL") && !p.has("AANobbMI"));
        let paths = |target: &str| -> Vec<String> {
            entries(&p, &l, target, &|_, id| id == Some("MdwFAVRL")).iter().map(|e| e["path"].as_str().unwrap().to_owned()).collect()
        };
        let client = paths(CLIENT);
        assert!(!client.contains(&"mods/sodium.jar".to_owned()) && !client.contains(&"mods/cobblemon.jar".to_owned()));
        assert_eq!(paths("server"), ["config/a.toml", "config/side.toml", "datapacks/dp.zip", "mods/hud.jar"]);
    }
}
