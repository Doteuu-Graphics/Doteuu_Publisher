//! Project → publish folder (Core HOSTING H-001).
//!
//! ```text
//! <publish>/distribution.json         only file that changes
//! <publish>/client-<sha256>.json      client manifest (name = content hash)
//! <publish>/server-<sha256>.json      one per server target
//! <publish>/objects/<2>/<sha256>      the admin's own files (Modrinth files are not copied)
//! ```
//! An existing `distribution.json` keeps its other servers and other channels.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::check::{check_path, client_reserved, overlap, server_reserved};
use crate::dist::Dist;
use crate::error::{Result, invalid, io};
use crate::project::{CLIENT, ItemSource, Placement, Project, Role, SyncPolicy};
use crate::store::FILES_DIR;
use crate::time::now_rfc3339;

pub const GENERATOR: &str = "Dot Publisher";
/// Largest local folder packed into one archive
const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Item name, when the problem is about one item
    pub item: Option<String>,
    /// `client` or a server id
    pub target: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Published {
    pub dir: String,
    pub client_manifest: String,
    pub server_manifests: Vec<(String, String)>,
    /// Files per destination
    pub counts: Vec<(String, usize)>,
    pub objects_written: usize,
    pub updated_at: String,
}

/// A file entry and, for local files, the bytes to store under `objects/`
struct Entry {
    target: String,
    json: Value,
    object: Option<(String, Vec<u8>)>,
    /// Goes to the work repository instead of `objects/` (crate::work)
    private: bool,
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(crate) fn object_url(sha: &str) -> String {
    format!("objects/{}/{sha}", &sha[..2])
}

/// Packs a folder deterministically (sorted, fixed time) so the same folder gives the same hash
fn pack_folder(dir: &Path) -> Result<(Vec<u8>, u64)> {
    let mut files = Vec::new();
    collect(dir, dir, &mut files)?;
    files.sort();
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut total = 0u64;
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        for rel in &files {
            check_path(rel).map_err(|m| invalid(format!("{}: {m}", dir.display())))?;
            let bytes = std::fs::read(dir.join(rel)).map_err(io("read", &dir.join(rel)))?;
            total += bytes.len() as u64;
            if total > MAX_ARCHIVE {
                return Err(invalid(format!("{}: folder is larger than 512 MiB", dir.display())));
            }
            zip.start_file(rel.as_str(), options)
                .map_err(|e| invalid(e.to_string()))?;
            zip.write_all(&bytes).map_err(io("pack", dir))?;
        }
        zip.finish().map_err(|e| invalid(e.to_string()))?;
    }
    Ok((buf.into_inner(), total))
}

fn collect(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in std::fs::read_dir(dir).map_err(io("read folder", dir))?.flatten() {
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).map_err(io("read", &path))?;
        if meta.file_type().is_symlink() {
            return Err(invalid(format!("{}: links cannot be published", path.display())));
        }
        if meta.is_dir() {
            collect(base, &path, out)?;
        } else {
            out.push(
                path.strip_prefix(base)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    Ok(())
}

/// Builds every file entry; problems are collected, not thrown, so the admin sees all of them
fn entries(
    project: &Project,
    project_dir: &Path,
    l10n: &crate::l10n::Output,
    problems: &mut Vec<Problem>,
) -> Vec<Entry> {
    let mut out = Vec::new();
    for item in &project.items {
        for p in &item.placements {
            let problem = |message: String| Problem {
                item: Some(item.name.clone()),
                target: p.target.clone(),
                message,
            };
            if let Err(m) = check_path(&p.path) {
                problems.push(problem(m));
                continue;
            }
            let reserved = if p.target == CLIENT {
                client_reserved(&p.path)
            } else {
                project
                    .target(&p.target)
                    .and_then(|t| server_reserved(&p.path, t.software.name))
            };
            if let Some(why) = reserved {
                problems.push(problem(format!("{}: {why}", p.path)));
                continue;
            }
            let patched = l10n.patched.get(&(item.id.clone(), p.target.clone()));
            if item.private {
                let why = if p.target == CLIENT {
                    Some("비공개 파일은 플레이어에게 보낼 수 없어요(런처는 로그인 없이 받아요). 서버에만 두거나 비공개를 꺼 주세요.")
                } else if project.private_files.repo.is_none() {
                    Some("비공개 파일을 두려면 프로젝트 설정에서 작업 저장소를 먼저 정하세요.")
                } else {
                    None
                };
                if let Some(why) = why {
                    problems.push(problem(why.to_owned()));
                    continue;
                }
            }
            match entry(project_dir, &item.source, &item.name, p, patched) {
                Ok(e) => out.push(Entry { private: item.private, ..e }),
                Err(e) => problems.push(problem(e.to_string())),
            }
        }
    }
    // localization: data files and the client language pack (crate::l10n)
    for crate::l10n::DataFile { target, path, bytes, name, private } in &l10n.data {
        let reserved = if target == CLIENT {
            client_reserved(path)
        } else {
            project
                .target(target)
                .and_then(|t| server_reserved(path, t.software.name))
        };
        match check_path(path).err().or(reserved.map(str::to_owned)) {
            Some(why) => problems.push(Problem {
                item: Some(name.clone()),
                target: target.clone(),
                message: format!("{path}: {why}"),
            }),
            None => out.push(Entry { private: *private, ..own_entry(target, path, bytes.clone(), &format!("{name} 한국어")) }),
        }
    }
    // Korean command names (crate::preload)
    for t in &project.targets {
        for (path, bytes) in crate::preload::alias_files(project, t) {
            out.push(own_entry(&t.id, &path, bytes, "한글 명령어"));
        }
    }
    for target in crate::preload::aliases_without_mod(project) {
        problems.push(Problem {
            item: Some("한글 명령어".into()),
            target,
            message: "모드 서버에서 한글 명령어를 쓰려면 Command Aliases 모드가 서버에 있어야 해요. 프리로드 탭의 명령어에서 넣을 수 있어요.".into(),
        });
    }
    if let Some(pack) = &l10n.pack {
        out.push(own_entry(
            CLIENT,
            crate::l10n::PACK_PATH,
            pack.clone(),
            &format!("{} 한국어 팩", project.name),
        ));
    }
    out
}

/// The modpack's files on every destination they go to, except what the admin's own items replace
fn pack_entries(project: &Project, pack: &crate::modpack::Modpack, listing: &crate::modpack::Listing, entries: &mut Vec<Entry>) {
    let mut destinations = vec![CLIENT.to_owned()];
    destinations.extend(crate::modpack::server_targets(project));
    for target in destinations {
        let own = crate::modpack::own_projects(project, &target);
        let paths: std::collections::HashSet<String> =
            entries.iter().filter(|e| e.target == target).filter_map(|e| e.json["path"].as_str()).map(str::to_lowercase).collect();
        let taken = |path: &str, id: Option<&str>| paths.contains(&path.to_lowercase()) || id.is_some_and(|id| own.iter().any(|o| o == id));
        let list = crate::modpack::entries(pack, listing, &target, &taken);
        entries.extend(list.into_iter().map(|json| Entry { target: target.clone(), json, object: None, private: false }));
    }
}

/// `archives`, when a file of this manifest is inside the pack (MANIFEST_V1 §2.9)
fn put_archives(manifest: &mut Map<String, Value>, project: &Project, files: &[Value]) {
    if let Some(pack) = &project.modpack
        && files.iter().any(|f| f["sources"][0]["archive"].is_string())
    {
        manifest.insert("archives".into(), json!([crate::modpack::archive_json(pack)]));
    }
}

/// An entry for a file the admin made (stored under `objects/`)
fn own_entry(target: &str, path: &str, bytes: Vec<u8>, name: &str) -> Entry {
    let sha = sha256_hex(&bytes);
    let json = json!({
        "path": path,
        "size": bytes.len(),
        "hashes": { "sha256": sha },
        "sources": [{ "url": object_url(&sha) }],
        "origin": { "provider": "local" },
        "meta": { "name": truncate(name, 100) },
    });
    Entry {
        target: target.to_owned(),
        json,
        object: Some((sha, bytes)),
        private: false,
    }
}

fn entry(
    project_dir: &Path,
    source: &ItemSource,
    name: &str,
    p: &Placement,
    patched: Option<&Vec<u8>>,
) -> Result<Entry> {
    let mut m = Map::new();
    m.insert("path".into(), json!(p.path));
    let mut object = None;
    match source {
        ItemSource::Modrinth {
            project_id,
            slug,
            project_type,
            ..
        } => {
            let f = p.file.as_ref().ok_or_else(|| invalid("no version chosen"))?;
            if !f.url.starts_with("https://") {
                return Err(invalid(format!("not an https address: {}", f.url)));
            }
            let mut hashes = json!({ "sha512": f.sha512 });
            if !f.sha1.is_empty() {
                hashes["sha1"] = json!(f.sha1);
            }
            m.insert("size".into(), json!(f.size));
            m.insert("hashes".into(), hashes);
            m.insert("sources".into(), json!([{ "url": f.url }]));
            m.insert(
                "origin".into(),
                json!({ "provider": "modrinth", "projectId": project_id, "versionId": f.version_id }),
            );
            let page = match project_type.as_str() {
                "plugin" | "resourcepack" | "shader" | "datapack" => project_type.as_str(),
                _ => "mod",
            };
            let mut display = truncate(name, 100);
            if let Some(bytes) = patched {
                // Korean written into a copy of the original (license checked when saved, crate::l10n)
                let sha = sha256_hex(bytes);
                m.insert("size".into(), json!(bytes.len()));
                m.insert("hashes".into(), json!({ "sha256": sha }));
                m.insert("sources".into(), json!([{ "url": object_url(&sha) }]));
                m.insert(
                    "x-dot-patch".into(),
                    json!({ "language": crate::l10n::LANG, "base": { "url": f.url, "size": f.size, "sha512": f.sha512 } }),
                );
                object = Some((sha, bytes.clone()));
                display = truncate(&format!("{name} (한국어)"), 100);
            }
            m.insert("meta".into(), json!({ "name": display, "version": truncate(&f.version_number, 64), "url": format!("https://modrinth.com/{page}/{slug}") }));
        }
        ItemSource::Dot { mod_id, .. } => {
            let f = p.file.as_ref().ok_or_else(|| invalid("no version chosen"))?;
            m.insert("size".into(), json!(f.size));
            m.insert("hashes".into(), json!({ "sha512": f.sha512 }));
            m.insert("sources".into(), json!([{ "url": f.url }]));
            m.insert("origin".into(), json!({ "provider": "url", "projectId": format!("dot:{mod_id}"), "versionId": f.version_number }));
            let mut display = truncate(name, 100);
            if let Some(bytes) = patched {
                let sha = sha256_hex(bytes);
                m.insert("size".into(), json!(bytes.len()));
                m.insert("hashes".into(), json!({ "sha256": sha }));
                m.insert("sources".into(), json!([{ "url": object_url(&sha) }]));
                m.insert("x-dot-patch".into(), json!({ "language": crate::l10n::LANG, "base": { "url": f.url, "size": f.size, "sha512": f.sha512 } }));
                object = Some((sha, bytes.clone()));
                display = truncate(&format!("{name} (한국어)"), 100);
            }
            m.insert("meta".into(), json!({ "name": display, "version": truncate(&f.version_number, 64), "url": crate::dotmods::PAGE }));
        }
        ItemSource::Local { path, version, mod_id } => {
            check_path(path).map_err(invalid)?;
            let src = project_dir.join(FILES_DIR).join(path);
            let meta = std::fs::metadata(&src).map_err(|_| invalid(format!("{FILES_DIR}/{path} is missing")))?;
            let (bytes, unpacked) = if let Some(bytes) = patched {
                // an own jar with Korean written into it (license confirmed when saved, crate::l10n)
                (bytes.clone(), None)
            } else if meta.is_dir() {
                let (b, total) = pack_folder(&src)?;
                (b, Some(total))
            } else {
                (std::fs::read(&src).map_err(io("read", &src))?, None)
            };
            let sha = sha256_hex(&bytes);
            if unpacked.is_some() && p.sync == SyncPolicy::Update {
                return Err(invalid(format!("{path}: 폴더는 \"바뀔 때만\"으로 보낼 수 없어요")));
            }
            if let Some(total) = unpacked {
                m.insert("type".into(), json!("archive"));
                m.insert("unpackedSize".into(), json!(total));
            }
            m.insert("size".into(), json!(bytes.len()));
            m.insert("hashes".into(), json!({ "sha256": sha }));
            m.insert("sources".into(), json!([{ "url": object_url(&sha) }]));
            m.insert(
                "origin".into(),
                match mod_id {
                    Some(id) => json!({ "provider": "local", "projectId": truncate(id, 100) }),
                    None => json!({ "provider": "local" }),
                },
            );
            m.insert(
                "meta".into(),
                {
                    let shown = if patched.is_some() { format!("{name} (한국어)") } else { name.to_owned() };
                    match version {
                        Some(v) => json!({ "name": truncate(&shown, 100), "version": truncate(v, 64) }),
                        None => json!({ "name": truncate(&shown, 100) }),
                    }
                },
            );
            object = Some((sha, bytes));
        }
    }
    match p.sync {
        SyncPolicy::Enforce => {}
        SyncPolicy::Initial => drop(m.insert("sync".into(), json!("initial"))),
        SyncPolicy::Update => drop(m.insert("sync".into(), json!("update"))),
    }
    if let Some(g) = &p.group {
        m.insert("group".into(), json!(g));
    }
    Ok(Entry {
        target: p.target.clone(),
        json: Value::Object(m),
        object,
        private: false,
    })
}

fn truncate(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn head(project: &Project, format: &str, id: &str, name: &str, created: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("format".into(), json!(format));
    m.insert("schemaVersion".into(), json!(1));
    m.insert("id".into(), json!(id));
    m.insert("name".into(), json!(truncate(name, 100)));
    m.insert("version".into(), json!(project.version));
    // no createdAt: a manifest is named by its content hash, so the same content must give
    // the same bytes (republishing an unchanged project adds nothing); the time is in
    // distribution.json `updatedAt`
    let _ = created;
    m.insert(
        "generator".into(),
        json!({ "name": GENERATOR, "version": env!("CARGO_PKG_VERSION") }),
    );
    m.insert(
        "minecraft".into(),
        json!({ "edition": "java", "version": project.minecraft }),
    );
    m
}

/// Manifest bodies per destination, without writing anything
struct Built {
    icon: Option<Value>,
    banners: Vec<Value>,
    client: Value,
    servers: Vec<(String, Value)>,
    objects: Vec<(String, Vec<u8>)>,
    /// Files for the work repository only
    private: Vec<(String, Vec<u8>)>,
    counts: Vec<(String, usize)>,
}

fn build(project: &Project, project_dir: &Path, created: &str) -> std::result::Result<Built, Vec<Problem>> {
    let mut problems = Vec::new();
    if let Err(e) = project.validate() {
        problems.push(Problem {
            item: None,
            target: CLIENT.into(),
            message: e.to_string(),
        });
        return Err(problems);
    }
    // the server address ends up in a public file: no unreachable addresses, no IP without consent
    let mut hosts = vec![("접속 주소", &project.address.host)];
    if let Some(b) = &project.bedrock {
        hosts.push(("베드락 주소", &b.host));
    }
    for (what, host) in hosts {
        let message = match crate::check::host_kind(host) {
            crate::check::HostKind::Name => None,
            crate::check::HostKind::Unreachable => Some(format!(
                "{what} {host}: 집 안·이 PC에서만 닿는 주소라 바깥 플레이어는 접속할 수 없어요. 도메인이나 외부 주소를 적으세요."
            )),
            crate::check::HostKind::PublicIp if !project.allow_ip_address => Some(format!(
                "{what} {host}: IP 주소가 공개 배포 파일에 그대로 올라가요(누구나 볼 수 있고 git 기록에 남아요). 도메인을 쓰거나, 설정에서 공개해도 된다고 확인하세요."
            )),
            crate::check::HostKind::PublicIp => None,
        };
        if let Some(message) = message {
            problems.push(Problem {
                item: None,
                target: CLIENT.into(),
                message,
            });
        }
    }
    let l10n = match crate::l10n::output(project, project_dir) {
        Ok(out) => out,
        Err(list) => {
            problems.extend(list.into_iter().map(|(item, target, message)| Problem {
                item: Some(item),
                target,
                message,
            }));
            crate::l10n::Output::default()
        }
    };
    let mut entries = entries(project, project_dir, &l10n, &mut problems);
    if let Some(pack) = &project.modpack {
        match crate::modpack::listing(project, project_dir) {
            Some(listing) => pack_entries(project, pack, &listing, &mut entries),
            None => problems.push(Problem {
                item: Some(pack.name.clone()),
                target: CLIENT.into(),
                message: "모드팩의 파일 목록이 이 PC에 없어요. 모드·플러그인 탭의 모드팩에서 \"다시 읽기\"를 눌러 주세요.".into(),
            }),
        }
    }
    // hosted storage: the admin's files are served from there by absolute address (HOSTING H-002 B)
    for e in &mut entries {
        let Some((sha, _)) = &e.object else { continue };
        let url = if e.private {
            project.private_files.url(sha)
        } else {
            project.storage.as_ref().map(|s| s.object_url(crate::github::WEB, sha))
        };
        if let Some(url) = url {
            e.json["sources"] = json!([{ "url": url }]);
        }
    }
    let mut destinations: Vec<(String, Vec<String>)> = vec![(CLIENT.into(), project.client_managed.clone())];
    destinations.extend(project.targets.iter().map(|t| (t.id.clone(), t.managed.clone())));
    for (target, managed) in &destinations {
        let paths: Vec<&str> = entries
            .iter()
            .filter(|e| &e.target == target)
            .filter_map(|e| e.json["path"].as_str())
            .collect();
        if let Some((a, b)) = overlap(&paths) {
            problems.push(Problem {
                item: None,
                target: target.clone(),
                message: format!("같은 곳에 두 파일이 있어요: {a} · {b}"),
            });
        }
        for dir in managed {
            if let Err(m) = check_path(dir) {
                problems.push(Problem {
                    item: None,
                    target: target.clone(),
                    message: format!("관리 폴더: {m}"),
                });
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let files_of = |target: &str| -> Vec<Value> {
        entries
            .iter()
            .filter(|e| e.target == target)
            .map(|e| e.json.clone())
            .collect()
    };
    let mut client = head(project, "dot.client-manifest", &project.id, &project.name, created);
    if let Some(l) = &project.loader {
        client.insert(
            "loader".into(),
            json!({ "type": l.kind.as_str(), "version": l.version }),
        );
    }
    if !project.client_managed.is_empty() {
        client.insert("managedDirectories".into(), json!(project.client_managed));
    }
    // options.txt keys (Core C-5)
    if !project.game_options.is_empty() {
        let group = |enforce: bool| -> serde_json::Map<String, Value> {
            project.game_options.iter().filter(|o| o.enforce == enforce).map(|o| (o.key.clone(), json!(o.value))).collect()
        };
        let keys_without_version = project.game_options.iter().any(|o| o.key.starts_with("key_")) && !project.game_options.iter().any(|o| o.key == "version");
        let mut options = serde_json::Map::new();
        for (name, enforce) in [("enforce", true), ("initial", false)] {
            let mut g = group(enforce);
            if !enforce && keys_without_version {
                g.insert("version".into(), json!(crate::preload::options_version(&project.minecraft)));
            }
            if !g.is_empty() {
                options.insert(name.into(), Value::Object(g));
            }
        }
        client.insert("options".into(), Value::Object(options));
    }
    // memory for the game (Core C-10); Java clients only
    if let Some(memory) = &project.memory
        && client["minecraft"]["edition"] == "java"
    {
        client.insert("memory".into(), json!(memory));
    }
    // the server in the players' multiplayer list (Core C-4); Java clients only
    if !project.no_server_list && client["minecraft"]["edition"] == "java" && !project.address.host.trim().is_empty() {
        let address = match project.address.port {
            Some(port) => format!("{}:{port}", project.address.host.trim()),
            None => project.address.host.trim().to_owned(),
        };
        client.insert("serverList".into(), json!([{ "name": project.name, "address": address }]));
    }
    let used: Vec<&str> = entries.iter().filter_map(|e| e.json["group"].as_str()).collect();
    let groups: Vec<Value> = project
        .groups
        .iter()
        .filter(|g| used.contains(&g.id.as_str()))
        .map(|g| {
            let mut v = json!({ "id": g.id, "name": g.name, "default": g.default });
            if !g.description.is_empty() {
                v["description"] = json!(g.description);
            }
            v
        })
        .collect();
    if !groups.is_empty() {
        client.insert("optionalGroups".into(), json!(groups));
    }
    let client_files = files_of(CLIENT);
    let mut counts = vec![(CLIENT.to_owned(), client_files.len())];
    put_archives(&mut client, project, &client_files);
    client.insert("files".into(), json!(client_files));

    let mut servers = Vec::new();
    for t in &project.targets {
        let id = if t.role == Role::Single {
            project.id.clone()
        } else {
            format!("{}.{}", project.id, t.id)
        };
        let mut m = head(
            project,
            "dot.server-manifest",
            &truncate(&id, 64),
            &format!("{} · {}", project.name, t.name),
            created,
        );
        match t.software.name.mod_loader() {
            // A mod server names its loader only (§5.1): `software` would need the loader's
            // version as its version (§5.4), and NeoForge·Forge have no `software` name. The
            // version is the project's loader version when the players use the same loader.
            Some(kind) => {
                let mut loader = json!({ "type": kind });
                if let Some(l) = project.loader.as_ref().filter(|l| l.kind.as_str() == kind && !l.version.trim().is_empty()) {
                    loader["version"] = json!(l.version.trim());
                }
                m.insert("loader".into(), loader);
            }
            None => {
                let mut software = json!({ "name": t.software.name.as_str(), "version": t.software.version });
                if let Some(b) = &t.software.build {
                    software["build"] = json!(b);
                }
                m.insert("software".into(), software);
            }
        }
        if !t.managed.is_empty() {
            m.insert("managedDirectories".into(), json!(t.managed));
        }
        let files = files_of(&t.id);
        counts.push((t.id.clone(), files.len()));
        put_archives(&mut m, project, &files);
        m.insert("files".into(), json!(files));
        servers.push((t.id.clone(), Value::Object(m)));
    }
    let (private, public): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|e| e.private);
    let mut private: Vec<(String, Vec<u8>)> = private.into_iter().filter_map(|e| e.object).collect();
    private.sort_by(|a, b| a.0.cmp(&b.0));
    private.dedup_by(|a, b| a.0 == b.0);
    let mut objects: Vec<(String, Vec<u8>)> = public.into_iter().filter_map(|e| e.object).collect();
    objects.sort_by(|a, b| a.0.cmp(&b.0));
    objects.dedup_by(|a, b| a.0 == b.0);
    // launcher decoration (Core C-7): files become objects with a hash, links stay links
    let mut image = |src: &crate::project::ImageSource, what: &str| -> Option<Value> {
        let fail = |message: String| Problem {
            item: Some(what.to_owned()),
            target: CLIENT.into(),
            message,
        };
        match src {
            crate::project::ImageSource::Link { url } => {
                if !url.starts_with("https://") || url.contains(char::is_whitespace) {
                    problems.push(fail(format!("{url}: 이미지 링크는 https:// 주소여야 해요")));
                    return None;
                }
                Some(json!({ "url": url }))
            }
            crate::project::ImageSource::File { path } => {
                if let Err(m) = check_path(path) {
                    problems.push(fail(m));
                    return None;
                }
                let lower = path.to_ascii_lowercase();
                if ![".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| lower.ends_with(e)) {
                    problems.push(fail(format!(
                        "{path}: PNG·JPEG·WebP·GIF 이미지만 쓸 수 있어요 (동영상은 \"움직이는 이미지로 바꾸기\")"
                    )));
                    return None;
                }
                let file = project_dir.join(FILES_DIR).join(path);
                let bytes = match std::fs::read(&file) {
                    Ok(b) => b,
                    Err(_) => {
                        problems.push(fail(format!("{FILES_DIR}/{path}가 없어요")));
                        return None;
                    }
                };
                // the content, not just the name (Core E-017: PNG, JPEG, WebP, GIF)
                if crate::media::image_kind(&bytes).is_none() {
                    problems.push(fail(format!("{path}: 이미지 파일이 아니에요(이름만 이미지예요)")));
                    return None;
                }
                if bytes.len() > 16 * 1024 * 1024 {
                    problems.push(fail(format!("{path}: 이미지는 16MiB보다 작아야 해요")));
                    return None;
                }
                let sha = sha256_hex(&bytes);
                let url = match &project.storage {
                    Some(s) => s.object_url(crate::github::WEB, &sha),
                    None => object_url(&sha),
                };
                let v = json!({ "url": url, "size": bytes.len(), "hashes": { "sha256": sha } });
                objects.push((sha, bytes));
                Some(v)
            }
        }
    };
    let icon = project.icon.as_ref().and_then(|i| image(i, "서버 아이콘"));
    let banners: Vec<Value> = project
        .banners
        .iter()
        .enumerate()
        .filter_map(|(i, b)| image(b, &format!("배경 {}", i + 1)))
        .collect();
    if project.banners.len() > 20 {
        problems.push(Problem {
            item: None,
            target: CLIENT.into(),
            message: "배경 슬라이드는 20장까지예요".into(),
        });
    }
    if project.slide_seconds.is_some_and(|s| !(3..=600).contains(&s)) {
        problems.push(Problem {
            item: None,
            target: CLIENT.into(),
            message: "슬라이드 시간은 3~600초예요".into(),
        });
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    objects.sort_by(|a, b| a.0.cmp(&b.0));
    objects.dedup_by(|a, b| a.0 == b.0);
    Ok(Built {
        icon,
        banners,
        client: Value::Object(client),
        servers,
        objects,
        private,
        counts,
    })
}

/// Problems that would stop "publish"
pub fn check(project: &Project, project_dir: &Path) -> Vec<Problem> {
    build(project, project_dir, "1970-01-01T00:00:00Z")
        .err()
        .unwrap_or_default()
}

pub fn publish_dir(project: &Project, project_dir: &Path) -> PathBuf {
    let p = PathBuf::from(&project.publish_dir);
    if p.is_absolute() { p } else { project_dir.join(p) }
}

fn pretty(v: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(v).expect("json serializes");
    bytes.push(b'\n');
    bytes
}

/// Writes a content-addressed file unless it is already there
fn put(path: &Path, bytes: &[u8]) -> Result<bool> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, bytes).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, path).map_err(io("write", path))?;
    Ok(true)
}

fn reference(name: &str, bytes: &[u8]) -> Value {
    json!({ "url": name, "size": bytes.len(), "hashes": { "sha256": sha256_hex(bytes) } })
}

pub enum PublishError {
    Problems(Vec<Problem>),
    Failed(crate::Error),
}

impl From<crate::Error> for PublishError {
    fn from(e: crate::Error) -> Self {
        Self::Failed(e)
    }
}

pub fn publish(project: &Project, project_dir: &Path) -> std::result::Result<Published, PublishError> {
    let created = now_rfc3339();
    let out = publish_dir(project, project_dir);
    let mut dist = read_distribution(&out, &project.id, &project.name)?;
    let servers = dist["servers"].as_array_mut().expect("checked");
    let old = servers.iter().position(|s| s["id"] == project.id.as_str());
    let old_entry = old.map(|i| servers.remove(i));
    let (published, entry) = write_server(project, project_dir, &out, &created, old_entry)?;
    let at = old.unwrap_or(servers.len()).min(servers.len());
    servers.insert(at, entry);
    write_distribution(&out, &mut dist, &created)?;
    Ok(published)
}

/// The publish folder's `distribution.json`, or a new one
fn read_distribution(out: &Path, id: &str, name: &str) -> std::result::Result<Value, PublishError> {
    let dist = std::fs::read(out.join("distribution.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok())
        .filter(|v| v["format"] == "dot.distribution" && v["servers"].is_array())
        .unwrap_or_else(|| json!({ "format": "dot.distribution", "schemaVersion": 1, "id": id, "name": name, "servers": [] }));
    if dist["schemaVersion"].as_u64() != Some(1) {
        return Err(PublishError::Failed(invalid(
            "distribution.json in the publish folder is from a newer version",
        )));
    }
    Ok(dist)
}

fn write_distribution(out: &Path, dist: &mut Value, created: &str) -> Result<()> {
    dist["updatedAt"] = json!(created);
    dist["generator"] = json!({ "name": GENERATOR, "version": env!("CARGO_PKG_VERSION") });
    std::fs::create_dir_all(out).map_err(io("create folder", out))?;
    let path = out.join("distribution.json");
    let tmp = out.join("distribution.json.part");
    std::fs::write(&tmp, pretty(dist)).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &path).map_err(io("write", &path))
}

/// Writes one server's objects and manifests into `out` and returns its `servers[]` entry,
/// built on the entry it had before (other channels and unknown fields are kept)
fn write_server(
    project: &Project,
    project_dir: &Path,
    out: &Path,
    created: &str,
    old: Option<Value>,
) -> std::result::Result<(Published, Value), PublishError> {
    let built = build(project, project_dir, created).map_err(PublishError::Problems)?;
    // what the manifests name has to be in the work repository already
    if built.private.iter().any(|(sha, _)| !project.private_files.ids.contains_key(sha)) {
        return Err(PublishError::Failed(invalid("게시하는 동안 비공개 파일이 바뀌었어요. 다시 게시하세요.")));
    }
    std::fs::create_dir_all(out).map_err(io("create folder", out))?;

    let mut written = 0;
    for (sha, bytes) in &built.objects {
        if put(&out.join(object_url(sha)), bytes)? {
            written += 1;
        }
    }
    let client_bytes = pretty(&built.client);
    let client_name = format!("client-{}.json", sha256_hex(&client_bytes));
    put(&out.join(&client_name), &client_bytes)?;
    let mut server_refs = Vec::new();
    let mut server_names = Vec::new();
    for (target, manifest) in &built.servers {
        let bytes = pretty(manifest);
        let name = format!("server-{}.json", sha256_hex(&bytes));
        put(&out.join(&name), &bytes)?;
        server_refs.push((target.clone(), reference(&name, &bytes)));
        server_names.push((target.clone(), name));
    }

    // channel (C-6: one server → serverManifest, a network → targets)
    let mut channel = json!({ "id": project.channel.id, "name": project.channel.name, "manifest": reference(&client_name, &client_bytes) });
    if project.targets.len() == 1 && project.targets[0].role == Role::Single {
        channel["serverManifest"] = server_refs[0].1.clone();
    } else {
        channel["targets"] = Value::Array(
            project
                .targets
                .iter()
                .zip(&server_refs)
                .map(|(t, (_, r))| json!({ "id": t.id, "name": t.name, "role": if t.role == Role::Proxy { "proxy" } else { "backend" }, "serverManifest": r }))
                .collect(),
        );
    }

    let mut entry = old.filter(Value::is_object).unwrap_or_else(|| json!({}));
    let mut channels: Vec<Value> = entry["channels"].as_array().cloned().unwrap_or_default();
    channels.retain(|c| c["id"] != project.channel.id.as_str());
    channels.insert(0, channel);
    let e = entry.as_object_mut().expect("object");
    e.insert("id".into(), json!(project.id));
    e.insert("name".into(), json!(project.name));
    if project.description.is_empty() {
        e.remove("description");
    } else {
        e.insert("description".into(), json!(project.description));
    }
    e.insert("edition".into(), json!("java"));
    e.insert(
        "address".into(),
        serde_json::to_value(&project.address).expect("address"),
    );
    match &project.bedrock {
        Some(b) => e.insert("bedrock".into(), json!({ "address": b })),
        None => e.remove("bedrock"),
    };
    e.insert("channels".into(), json!(channels));
    e.insert("defaultChannel".into(), json!(project.channel.id));
    e.remove("banner");
    match &built.icon {
        Some(v) => e.insert("icon".into(), v.clone()),
        None => e.remove("icon"),
    };
    if built.banners.is_empty() {
        e.remove("banners");
    } else {
        e.insert("banners".into(), json!(built.banners));
    }
    match project.slide_seconds {
        Some(s) => e.insert("slideSeconds".into(), json!(s)),
        None => e.remove("slideSeconds"),
    };

    Ok((
        Published {
            dir: out.display().to_string(),
            client_manifest: client_name,
            server_manifests: server_names,
            counts: built.counts,
            objects_written: written,
            updated_at: created.to_owned(),
        },
        entry,
    ))
}

/// A problem in one server of a project
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DistProblem {
    pub server: String,
    pub server_name: String,
    #[serde(flatten)]
    pub problem: Problem,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerPublished {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub published: Published,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DistPublished {
    pub dir: String,
    pub servers: Vec<ServerPublished>,
    /// Notice files written, relative to the publish folder
    pub notices: Vec<String>,
    pub updated_at: String,
}

impl DistPublished {
    /// Files to commit (manifests, notices and `distribution.json`)
    pub fn files(&self) -> Vec<String> {
        let mut out = Vec::new();
        for s in &self.servers {
            out.push(s.published.client_manifest.clone());
            out.extend(s.published.server_manifests.iter().map(|(_, n)| n.clone()));
        }
        out.extend(self.notices.iter().cloned());
        out.push("distribution.json".into());
        out
    }
}

pub enum DistPublishError {
    Problems(Vec<DistProblem>),
    Failed(crate::Error),
}

impl From<crate::Error> for DistPublishError {
    fn from(e: crate::Error) -> Self {
        Self::Failed(e)
    }
}

fn failed(e: PublishError) -> crate::Error {
    match e {
        PublishError::Failed(e) => e,
        PublishError::Problems(list) => invalid(format!("{} problems", list.len())),
    }
}

/// The project's servers, each seen with the project's storage (object addresses depend on it)
fn dist_servers(store: &crate::store::Store, dist: &Dist) -> Result<Vec<(Project, PathBuf)>> {
    dist.servers
        .iter()
        .map(|id| {
            let mut p = store.load(id)?;
            p.storage = dist.storage.clone();
            p.private_files = crate::work::PrivateFiles { repo: dist.work.clone(), ids: dist.private_ids.clone() };
            Ok((p, store.project_dir(id)?))
        })
        .collect()
}

/// The files that go to the work repository only, sha256 → bytes. Problems are reported by
/// `check_dist`; a server that has some gives nothing here.
pub fn private_objects(store: &crate::store::Store, dist: &Dist) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = std::collections::BTreeMap::new();
    for (p, dir) in dist_servers(store, dist)? {
        if crate::work::has_private(&p)
            && let Ok(built) = build(&p, &dir, "")
        {
            out.extend(built.private);
        }
    }
    Ok(out.into_iter().collect())
}

/// Problems in every server of the project
pub fn check_dist(store: &crate::store::Store, dist: &Dist) -> Result<Vec<DistProblem>> {
    let mut out = Vec::new();
    for (p, dir) in dist_servers(store, dist)? {
        out.extend(check(&p, &dir).into_iter().map(|problem| DistProblem {
            server: p.id.clone(),
            server_name: p.name.clone(),
            problem,
        }));
    }
    Ok(out)
}

/// Publishes the whole project into its publish folder: every server's manifests, every server's
/// notices, and one `distribution.json` listing exactly the project's servers in order.
pub fn publish_dist(store: &crate::store::Store, dist: &Dist) -> std::result::Result<DistPublished, DistPublishError> {
    let problems = check_dist(store, dist)?;
    if !problems.is_empty() {
        return Err(DistPublishError::Problems(problems));
    }
    let created = now_rfc3339();
    let out = store.dist_publish_dir(dist)?;
    let mut doc = read_distribution(&out, &dist.id, &dist.name).map_err(failed)?;
    let mut old: Vec<Value> = doc["servers"].as_array().cloned().unwrap_or_default();
    let mut servers = Vec::new();
    let mut entries = Vec::new();
    let mut notices = Vec::new();
    for (p, dir) in dist_servers(store, dist)? {
        let prev = old.iter().position(|s| s["id"] == p.id.as_str()).map(|i| old.remove(i));
        let (published, mut entry) = write_server(&p, &dir, &out, &created, prev).map_err(failed)?;
        let ex = crate::notices::export(&p, &dir, &out)?;
        set_notices(&mut entry, ex.url.as_deref());
        notices.extend(ex.files);
        entries.push(entry);
        servers.push(ServerPublished { id: p.id.clone(), name: p.name.clone(), published });
    }
    // servers no longer in the project leave the launcher list
    doc["servers"] = Value::Array(entries);
    doc["id"] = json!(dist.id);
    doc["name"] = json!(dist.name);
    write_distribution(&out, &mut doc, &created)?;
    Ok(DistPublished {
        dir: out.display().to_string(),
        servers,
        notices,
        updated_at: created,
    })
}

/// What publishing now would change, without writing anything: each server built in memory and
/// compared with what the publish folder publishes. Servers with problems are left out.
pub fn preview_dist(store: &crate::store::Store, dist: &Dist) -> Result<Vec<crate::diff::ServerDiff>> {
    use crate::diff::{self, ServerSnap, Side};
    let out = store.dist_publish_dir(dist)?;
    let before = diff::snapshot(&out);
    let created = now_rfc3339();
    let mut after = diff::Snapshot::new();
    for (p, dir) in dist_servers(store, dist)? {
        let Ok(built) = build(&p, &dir, &created) else { continue };
        let mut s = ServerSnap { name: p.name.clone(), sides: Default::default() };
        s.sides.insert(diff::CLIENT.into(), Side { name: "클라이언트".into(), files: Some(diff::client_of(&built.client)) });
        let single = p.targets.len() == 1 && p.targets[0].role == Role::Single;
        for (target, manifest) in &built.servers {
            let (id, name) = if single {
                (diff::SERVER.to_owned(), "서버".to_owned())
            } else {
                (target.clone(), p.target(target).map(|t| t.name.clone()).unwrap_or_else(|| target.clone()))
            };
            s.sides.insert(id, Side { name, files: Some(diff::files_of(manifest)) });
        }
        after.insert(p.id.clone(), s);
    }
    Ok(diff::diff(&before, &after))
}

fn set_notices(entry: &mut Value, url: Option<&str>) {
    let e = entry.as_object_mut().expect("object");
    match url {
        Some(u) => e.insert("notices".into(), json!({ "url": u })),
        None => e.remove("notices"),
    };
}

/// Writes only the notices (and their addresses in `distribution.json`): the quick path after a
/// notice is added, changed or removed. Servers not published yet are skipped. Returns the notice
/// files and whether `distribution.json` changed.
pub fn publish_notices(store: &crate::store::Store, dist: &Dist) -> Result<(Vec<String>, bool)> {
    let out = store.dist_publish_dir(dist)?;
    let created = now_rfc3339();
    let mut doc = read_distribution(&out, &dist.id, &dist.name).map_err(failed)?;
    let before = doc["servers"].clone();
    let mut files = Vec::new();
    for (p, dir) in dist_servers(store, dist)? {
        let ex = crate::notices::export(&p, &dir, &out)?;
        files.extend(ex.files);
        if let Some(entry) = doc["servers"]
            .as_array_mut()
            .and_then(|list| list.iter_mut().find(|s| s["id"] == p.id.as_str()))
        {
            set_notices(entry, ex.url.as_deref());
        }
    }
    let changed = doc["servers"] != before;
    if changed {
        write_distribution(&out, &mut doc, &created)?;
    }
    Ok((files, changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::{plan, tests as fixtures};
    use crate::modrinth::ModProject;
    use crate::project::{Item, ItemSource};

    fn with_items(dir: &Path) -> Project {
        let mut p = fixtures::network();
        let versions = vec![
            fixtures::version(
                "fabric-2",
                &["fabric"],
                "client_or_server_prefers_both",
                "release",
                "2026-10-28",
            ),
            fixtures::version("bukkit-2", &["paper", "bukkit"], "unknown", "release", "2026-10-28"),
            fixtures::version("velocity-2", &["velocity"], "unknown", "release", "2026-10-28"),
        ];
        let mp = ModProject {
            id: "9eGKb6K1".into(),
            slug: "simple-voice-chat".into(),
            title: "Simple Voice Chat".into(),
            description: String::new(),
            project_type: "mod".into(),
            loaders: Vec::new(),
            icon_url: None,
            license: None,
        };
        let planned = plan(&p, &mp, &versions).unwrap();
        p.items.push(Item {
            id: "modrinth:9eGKb6K1".into(),
            name: mp.title.clone(),
            source: ItemSource::Modrinth {
                project_id: mp.id.clone(),
                slug: mp.slug.clone(),
                project_type: mp.project_type.clone(),
                license: Some("LGPL-3.0-only".into()),
            },
            placements: planned.placements,
            notes: planned.notes,
            private: false,
            based_on: None,
        });
        std::fs::create_dir_all(dir.join("files/dot")).unwrap();
        std::fs::write(dir.join("files/options.txt"), "lang:ko_kr\n").unwrap();
        std::fs::write(dir.join("files/dot/a.json"), "{}").unwrap();
        for (path, dest, sync) in [
            ("options.txt", "options.txt", SyncPolicy::Initial),
            ("dot", "config/dot", SyncPolicy::Enforce),
        ] {
            p.items.push(Item {
                id: format!("local:{path}"),
                name: path.into(),
                source: ItemSource::Local { path: path.into(), version: None, mod_id: None },
                placements: vec![Placement {
                    target: CLIENT.into(),
                    path: dest.into(),
                    sync,
                    group: None,
                    file: None,
                }],
                notes: Vec::new(),
                private: false,
                based_on: None,
            });
        }
        p
    }

    /// A single mod server: the manifest names the loader, not `software` (§5.1); a mod made for
    /// the server's loader goes to its `mods`, another loader's does not
    #[test]
    fn publishes_mod_servers() {
        use crate::project::{Layout, Loader, LoaderKind, NewProject, Software, SoftwareName};
        for (server, client, expect) in [
            (SoftwareName::NeoForge, Some(LoaderKind::Neoforge), json!({ "type": "neoforge", "version": "26.3.0.119" })),
            (SoftwareName::Forge, Some(LoaderKind::Forge), json!({ "type": "forge", "version": "26.3.0.119" })),
            // players without mods: the loader version is the engine's pick
            (SoftwareName::Fabric, None, json!({ "type": "fabric" })),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let mut p = Project::create(NewProject {
                id: "mods".into(),
                name: "모드 서버".into(),
                minecraft: "26.3".into(),
                loader: client.map(|kind| Loader { kind, version: "26.3.0.119".into() }),
                address: crate::project::Address { host: "play.example.com".into(), port: None },
                bedrock: None,
                layout: Layout::Single { software: Software { name: server, version: "26.3".into(), build: None } },
            })
            .unwrap();
            let loader = server.mod_loader().unwrap();
            for (id, loaders) in [("own", vec![loader]), ("other", vec![if loader == "fabric" { "neoforge" } else { "fabric" }])] {
                let v = fixtures::version(id, &loaders, "server_only", "release", "2026-10-28");
                let mp = ModProject {
                    id: id.into(),
                    slug: id.into(),
                    title: id.into(),
                    description: String::new(),
                    project_type: "mod".into(),
                    loaders: Vec::new(),
                    icon_url: None,
                    license: None,
                };
                if let Ok(planned) = plan(&p, &mp, &[v]) {
                    p.items.push(Item {
                        id: format!("modrinth:{id}"),
                        name: id.into(),
                        source: ItemSource::Modrinth { project_id: id.into(), slug: id.into(), project_type: "mod".into(), license: None },
                        placements: planned.placements,
                        notes: planned.notes,
                        private: false,
                        based_on: None,
                    });
                }
            }
            let Ok(r) = publish(&p, tmp.path()) else { panic!("publish failed for {loader}") };
            let out = tmp.path().join("publish");
            let (_, path) = &r.server_manifests[0];
            let m: Value = serde_json::from_slice(&std::fs::read(out.join(path)).unwrap()).unwrap();
            assert_eq!(m["loader"], expect, "{loader}");
            assert!(m.get("software").is_none(), "{loader}");
            let paths: Vec<&str> = m["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
            assert_eq!(paths, ["mods/own.jar"], "{loader}");
            // the installers' launch files stay the engine's
            assert!(crate::check::server_reserved("run.bat", server).is_some());
            assert!(crate::check::server_reserved("config/x.toml", server).is_none());
        }
    }

    #[test]
    fn publishes_a_network() {
        let tmp = tempfile::tempdir().unwrap();
        let mut p = with_items(tmp.path());
        p.game_options = vec![
            crate::project::GameOption { key: "lang".into(), value: "ko_kr".into(), enforce: true },
            crate::project::GameOption { key: "renderDistance".into(), value: "12".into(), enforce: false },
        ];
        let Ok(r) = publish(&p, tmp.path()) else {
            panic!("publish failed")
        };
        let out = tmp.path().join("publish");
        let dist: Value = serde_json::from_slice(&std::fs::read(out.join("distribution.json")).unwrap()).unwrap();
        let channel = &dist["servers"][0]["channels"][0];
        assert_eq!(channel["targets"].as_array().unwrap().len(), 3);
        assert_eq!(channel["targets"][0]["role"], "proxy");
        assert!(channel.get("serverManifest").is_none());
        let client: Value = serde_json::from_slice(&std::fs::read(out.join(&r.client_manifest)).unwrap()).unwrap();
        let files = client["files"].as_array().unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(client["managedDirectories"], json!(["mods"]));
        assert_eq!(client["options"], json!({ "enforce": { "lang": "ko_kr" }, "initial": { "renderDistance": "12" } }));
        // nothing about memory until the admin sets it (Core C-10)
        assert!(client.get("memory").is_none());
        let mut bad = p.clone();
        bad.game_options.push(crate::project::GameOption { key: "a:b".into(), value: "1".into(), enforce: false });
        assert!(bad.validate().is_err());
        // the server goes into the players' multiplayer list (Core C-4)
        assert_eq!(client["serverList"].as_array().unwrap().len(), 1);
        assert!(client["serverList"][0]["address"].as_str().is_some_and(|a| !a.is_empty()));
        let archive = files.iter().find(|f| f["path"] == "config/dot").unwrap();
        assert_eq!(archive["type"], "archive");
        let url = archive["sources"][0]["url"].as_str().unwrap();
        assert!(out.join(url).is_file());
        assert_eq!(r.objects_written, 2);
        // same project again: same manifests, nothing new
        let Ok(again) = publish(&p, tmp.path()) else { panic!() };
        assert_eq!(again.client_manifest, r.client_manifest);
        assert_eq!(again.objects_written, 0);
        let dist2: Value = serde_json::from_slice(&std::fs::read(out.join("distribution.json")).unwrap()).unwrap();
        assert_eq!(dist2["servers"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn publishes_the_game_memory() {
        use crate::project::GameMemory;
        let tmp = tempfile::tempdir().unwrap();
        let mut p = with_items(tmp.path());
        p.memory = Some(GameMemory { minimum_mb: Some(6144), recommended_mb: Some(8192) });
        let Ok(r) = publish(&p, tmp.path()) else { panic!("publish failed") };
        let client: Value = serde_json::from_slice(&std::fs::read(tmp.path().join("publish").join(&r.client_manifest)).unwrap()).unwrap();
        assert_eq!(client["memory"], json!({ "minimumMb": 6144, "recommendedMb": 8192 }));
        p.memory = Some(GameMemory { minimum_mb: None, recommended_mb: Some(8192) });
        assert!(p.validate().is_ok());
        for bad in [
            GameMemory { minimum_mb: None, recommended_mb: None },
            GameMemory { minimum_mb: Some(8192), recommended_mb: Some(4096) },
            GameMemory { minimum_mb: Some(8), recommended_mb: None },
        ] {
            p.memory = Some(bad);
            assert!(p.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn publishes_icons_and_slides() {
        use crate::project::ImageSource;
        let tmp = tempfile::tempdir().unwrap();
        let mut p = with_items(tmp.path());
        std::fs::write(tmp.path().join("files/icon.png"), b"\x89PNG\r\n\x1a\n-").unwrap();
        p.icon = Some(ImageSource::File {
            path: "icon.png".into(),
        });
        p.banners = vec![ImageSource::Link {
            url: "https://images.example.com/a.jpg".into(),
        }];
        p.slide_seconds = Some(10);
        let Ok(_) = publish(&p, tmp.path()) else {
            panic!("publish failed")
        };
        let out = tmp.path().join("publish");
        let dist: Value = serde_json::from_slice(&std::fs::read(out.join("distribution.json")).unwrap()).unwrap();
        let s = &dist["servers"][0];
        let icon_url = s["icon"]["url"].as_str().unwrap();
        assert!(out.join(icon_url).is_file());
        assert_eq!(s["icon"]["size"], 9);
        assert_eq!(s["icon"]["url"].as_str().map(|u| u.starts_with("objects/")), Some(true));
        assert_eq!(s["banners"], json!([{ "url": "https://images.example.com/a.jpg" }]));
        assert_eq!(s["slideSeconds"], 10);
        // bad images are problems, not silent
        p.banners = vec![
            ImageSource::Link {
                url: "http://images.example.com/a.jpg".into(),
            },
            ImageSource::File {
                path: "nope.gif".into(),
            },
        ];
        assert_eq!(check(&p, tmp.path()).len(), 2);
        // a file named like an image is checked by its content
        std::fs::write(tmp.path().join("files/fake.png"), b"<html>").unwrap();
        p.banners = vec![ImageSource::File { path: "fake.png".into() }];
        assert!(check(&p, tmp.path())[0].message.contains("이미지 파일이 아니에요"));
        // moving images are fine (Core E-017)
        std::fs::write(tmp.path().join("files/moving.gif"), b"GIF89a....").unwrap();
        p.banners = vec![ImageSource::File { path: "moving.gif".into() }];
        assert!(check(&p, tmp.path()).is_empty());
    }

    #[test]
    fn guards_the_server_address() {
        let tmp = tempfile::tempdir().unwrap();
        let mut p = fixtures::network();
        p.address.host = "192.168.0.10".into();
        assert!(check(&p, tmp.path())[0].message.contains("바깥 플레이어"));
        p.address.host = "8.8.8.8".into();
        assert!(check(&p, tmp.path())[0].message.contains("IP 주소"));
        p.allow_ip_address = true;
        assert!(check(&p, tmp.path()).is_empty());
        p.address.host = "play.example.com".into();
        p.allow_ip_address = false;
        assert!(check(&p, tmp.path()).is_empty());
    }

    #[test]
    fn reports_every_problem() {
        let tmp = tempfile::tempdir().unwrap();
        let mut p = with_items(tmp.path());
        p.items[1].placements[0].path = "servers.dat".into();
        p.items[0].placements[2].path = "world/a.jar".into();
        p.items[2].placements[0].path = "mods/voicechat.jar".into();
        p.items[0].placements[0].path = "mods/VoiceChat.jar".into();
        let problems = check(&p, tmp.path());
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems.iter().any(|x| x.message.contains("servers.dat")));
        assert!(
            problems
                .iter()
                .any(|x| x.message.contains("world/a.jar") && x.target == "lobby")
        );
        assert!(problems.iter().any(|x| x.message.contains("같은 곳")));
        // nothing was written
        assert!(!tmp.path().join("publish").exists());
    }
}
