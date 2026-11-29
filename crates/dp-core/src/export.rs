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
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn object_url(sha: &str) -> String {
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
            match entry(project_dir, &item.source, &item.name, p, patched) {
                Ok(e) => out.push(e),
                Err(e) => problems.push(problem(e.to_string())),
            }
        }
    }
    // localization: data files and the client language pack (crate::l10n)
    for (target, path, bytes, name) in &l10n.data {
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
            None => out.push(own_entry(target, path, bytes.clone(), &format!("{name} 한국어"))),
        }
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
        ItemSource::Local { path } => {
            check_path(path).map_err(invalid)?;
            let src = project_dir.join(FILES_DIR).join(path);
            let meta = std::fs::metadata(&src).map_err(|_| invalid(format!("{FILES_DIR}/{path} is missing")))?;
            let (bytes, unpacked) = if meta.is_dir() {
                let (b, total) = pack_folder(&src)?;
                (b, Some(total))
            } else {
                (std::fs::read(&src).map_err(io("read", &src))?, None)
            };
            let sha = sha256_hex(&bytes);
            if let Some(total) = unpacked {
                m.insert("type".into(), json!("archive"));
                m.insert("unpackedSize".into(), json!(total));
            }
            m.insert("size".into(), json!(bytes.len()));
            m.insert("hashes".into(), json!({ "sha256": sha }));
            m.insert("sources".into(), json!([{ "url": object_url(&sha) }]));
            m.insert("origin".into(), json!({ "provider": "local" }));
            m.insert("meta".into(), json!({ "name": truncate(name, 100) }));
            object = Some((sha, bytes));
        }
    }
    if p.sync == SyncPolicy::Initial {
        m.insert("sync".into(), json!("initial"));
    }
    if let Some(g) = &p.group {
        m.insert("group".into(), json!(g));
    }
    Ok(Entry {
        target: p.target.clone(),
        json: Value::Object(m),
        object,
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
    // hosted storage: the admin's files are served from there by absolute address (HOSTING H-002 B)
    if let Some(storage) = &project.storage {
        for e in &mut entries {
            if let Some((sha, _)) = &e.object {
                e.json["sources"] = json!([{ "url": storage.object_url(crate::github::WEB, sha) }]);
            }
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
        let mut software = json!({ "name": t.software.name.as_str(), "version": t.software.version });
        if let Some(b) = &t.software.build {
            software["build"] = json!(b);
        }
        m.insert("software".into(), software);
        if t.software.name == crate::project::SoftwareName::Fabric
            && let Some(l) = &project.loader
        {
            m.insert("loader".into(), json!({ "type": "fabric", "version": l.version }));
        }
        if !t.managed.is_empty() {
            m.insert("managedDirectories".into(), json!(t.managed));
        }
        let files = files_of(&t.id);
        counts.push((t.id.clone(), files.len()));
        m.insert("files".into(), json!(files));
        servers.push((t.id.clone(), Value::Object(m)));
    }
    let mut objects: Vec<(String, Vec<u8>)> = entries.into_iter().filter_map(|e| e.object).collect();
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
                if ![".png", ".jpg", ".jpeg", ".webp"].iter().any(|e| lower.ends_with(e)) {
                    problems.push(fail(format!("{path}: PNG·JPEG·WebP 이미지만 쓸 수 있어요")));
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
    let built = build(project, project_dir, &created).map_err(PublishError::Problems)?;
    let out = publish_dir(project, project_dir);
    std::fs::create_dir_all(&out).map_err(io("create folder", &out))?;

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

    let dist_path = out.join("distribution.json");
    let mut dist = std::fs::read(&dist_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok())
        .filter(|v| v["format"] == "dot.distribution" && v["servers"].is_array())
        .unwrap_or_else(|| json!({ "format": "dot.distribution", "schemaVersion": 1, "id": project.id, "name": project.name, "servers": [] }));
    if dist["schemaVersion"].as_u64() != Some(1) {
        return Err(PublishError::Failed(invalid(
            "distribution.json in the publish folder is from a newer version",
        )));
    }
    let servers = dist["servers"].as_array_mut().expect("checked");
    let old = servers.iter().position(|s| s["id"] == project.id.as_str());
    let mut entry = match old {
        Some(i) => servers.remove(i),
        None => json!({}),
    };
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
    let at = old.unwrap_or(servers.len()).min(servers.len());
    servers.insert(at, entry);
    dist["updatedAt"] = json!(created);
    dist["generator"] = json!({ "name": GENERATOR, "version": env!("CARGO_PKG_VERSION") });
    let dist_bytes = pretty(&dist);
    let tmp = out.join("distribution.json.part");
    std::fs::write(&tmp, &dist_bytes).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &dist_path).map_err(io("write", &dist_path))?;

    Ok(Published {
        dir: out.display().to_string(),
        client_manifest: client_name,
        server_manifests: server_names,
        counts: built.counts,
        objects_written: written,
        updated_at: created,
    })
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
                source: ItemSource::Local { path: path.into() },
                placements: vec![Placement {
                    target: CLIENT.into(),
                    path: dest.into(),
                    sync,
                    group: None,
                    file: None,
                }],
                notes: Vec::new(),
            });
        }
        p
    }

    #[test]
    fn publishes_a_network() {
        let tmp = tempfile::tempdir().unwrap();
        let p = with_items(tmp.path());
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
    fn publishes_icons_and_slides() {
        use crate::project::ImageSource;
        let tmp = tempfile::tempdir().unwrap();
        let mut p = with_items(tmp.path());
        std::fs::write(tmp.path().join("files/icon.png"), b"png-bytes").unwrap();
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
