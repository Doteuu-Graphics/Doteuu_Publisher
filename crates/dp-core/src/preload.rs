//! "프리로드": what a server's mods hold, read from their jars before anything runs.
//!
//! Every mod and plugin of a server (the admin's own and the modpack's) is opened once: language
//! files, key bindings, commands, settings files. The result is kept per jar (by sha512) in the
//! data folder's cache; jars of a modpack are not kept. From it the admin prepares:
//!
//! - Korean text for many mods at once (`translations/preload/texts.json` → the language pack),
//! - first key bindings and options (`Project::game_options`, each player gets them once),
//! - Korean command names (`Project::command_aliases`),
//! - first settings files (ordinary files of the server).
//!
//! Key bindings and commands are read from byte code ([`crate::classfile`]): most are found, not all.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha512};

use crate::classfile::{self, Found};
use crate::error::{Result, invalid, io};
use crate::l10n::{self, Format};
use crate::project::{CLIENT, GameOption, ItemSource, Project, RemoteFile};

/// Bumped when reading jars changes: older results are read again
const CACHE: &str = "preload-6";
/// In its own folder, like the translations of an item: the backup in the repository takes it along
const TEXTS: &str = "preload/texts.json";
const MAX_ENTRY: u64 = 8 * 1024 * 1024;
const MAX_NESTED: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 60_000;
/// Jars read at the same time
const WORKERS: usize = 6;

// ---------------------------------------------------------------- one jar

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Facts {
    /// Namespace → texts of `assets/<ns>/lang/en_us.json`
    pub en: BTreeMap<String, BTreeMap<String, String>>,
    /// Korean text the jar brings, by key (keys are one list for the whole game)
    pub ko: BTreeMap<String, String>,
    pub keys: Vec<KeyFact>,
    /// Keys of the mod's authors, not in a player's game
    pub debug_keys: Vec<String>,
    pub commands: Vec<Vec<String>>,
    pub configs: Vec<ConfigFact>,
    /// Message files of a plugin that have no Korean one beside them
    pub messages: Vec<String>,
    /// Folder of a plugin's settings
    pub plugin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeyFact {
    pub name: String,
    pub default: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfigFact {
    /// Path inside the jar
    pub entry: String,
    /// Where the program puts it
    pub path: String,
    pub size: u64,
}

fn read_zip(bytes: &[u8]) -> Result<zip::ZipArchive<std::io::Cursor<&[u8]>>> {
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| invalid(format!("not a jar ({e})")))
}

fn take(zip: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, i: usize, limit: u64) -> Option<Vec<u8>> {
    let f = zip.by_index(i).ok()?;
    if f.size() > limit {
        return None;
    }
    let mut out = Vec::new();
    f.take(limit).read_to_end(&mut out).ok()?;
    Some(out)
}

fn texts(bytes: &[u8]) -> BTreeMap<String, String> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    l10n::parse(Format::Json, text)
        .map(|rows| rows.into_iter().map(|r| (r.key, r.source)).collect())
        .unwrap_or_default()
}

/// `assets/<ns>/lang/<file>` → (ns, file)
fn lang_entry(name: &str) -> Option<(&str, &str)> {
    let mut parts = name.strip_prefix("assets/")?.split('/');
    let (ns, dir, file) = (parts.next()?, parts.next()?, parts.next()?);
    (dir == "lang" && parts.next().is_none()).then_some((ns, file))
}

fn config_entry(name: &str, plugin: Option<&str>) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.')?.1;
    if !matches!(
        ext,
        "yml" | "yaml" | "toml" | "json" | "json5" | "jsonc" | "properties" | "conf" | "cfg"
    ) {
        return None;
    }
    if let Some(p) = plugin {
        // a plugin copies its own files out of the jar under the same name
        let own = !name.contains('/')
            && !matches!(
                lower.as_str(),
                "plugin.yml" | "paper-plugin.yml" | "velocity-plugin.json" | "bungee.yml"
            );
        return (own && ext != "json" && !lower.ends_with(".mixins.json")).then(|| format!("plugins/{p}/{name}"));
    }
    (lower.starts_with("config/") || lower.starts_with("defaultconfigs/")).then(|| name.to_owned())
}

fn open(bytes: &[u8], depth: u8, facts: &mut Facts, found: &mut Found) -> Result<()> {
    let mut zip = read_zip(bytes)?;
    if zip.len() > MAX_ENTRIES {
        return Err(invalid("too many files in a jar"));
    }
    let names: Vec<(usize, String, u64)> = (0..zip.len())
        .filter_map(|i| {
            zip.by_index_raw(i)
                .ok()
                .and_then(|f| Some((i, f.name().ok()?.into_owned(), f.size())))
        })
        .collect();
    let mut classes = Vec::new();
    for (i, name, size) in &names {
        if let Some((ns, file)) = lang_entry(name) {
            let korean = file.eq_ignore_ascii_case("ko_kr.json");
            if (korean || file.eq_ignore_ascii_case("en_us.json"))
                && let Some(b) = take(&mut zip, *i, MAX_ENTRY)
            {
                let t = texts(&b);
                if korean {
                    facts.ko.extend(t);
                } else {
                    facts.en.entry(ns.to_owned()).or_default().extend(t);
                }
            }
        } else if name.ends_with(".class") {
            if let Some(b) = take(&mut zip, *i, MAX_ENTRY) {
                classes.push(b);
            }
        } else if name.ends_with(".jar") && name.starts_with("META-INF/") && depth < 3 {
            if let Some(b) = take(&mut zip, *i, MAX_NESTED) {
                let _ = open(&b, depth + 1, facts, found);
            }
        } else if depth == 0
            && let Some(path) = config_entry(name, facts.plugin.as_deref())
        {
            facts.configs.push(ConfigFact {
                entry: name.clone(),
                path,
                size: *size,
            });
        }
    }
    // the mod's own kinds of key binding
    let mut own: Vec<String> = Vec::new();
    for _ in 0..3 {
        let before = own.len();
        for c in &classes {
            if let Some((this, parent)) = classfile::names(c)
                && (classfile::is_key_class(&parent) || own.contains(&parent))
                && !own.contains(&this)
            {
                own.push(this);
            }
        }
        if own.len() == before {
            break;
        }
    }
    for c in classes.iter().filter(|c| classfile::interesting(c, &own)) {
        classfile::read(c, &own, found);
    }
    Ok(())
}

/// Commands a plugin declares in plugin.yml
fn plugin_commands(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut indent = None;
    for line in text.lines() {
        let word = line.trim();
        if word.is_empty() || word.starts_with('#') {
            continue;
        }
        let depth = line.len() - line.trim_start().len();
        if depth == 0 {
            inside = word == "commands:";
            indent = None;
        } else if inside && depth == *indent.get_or_insert(depth) {
            let name = word.split(':').next().unwrap_or("").trim().trim_matches(['"', '\'']);
            if !name.is_empty() && !name.contains(char::is_whitespace) {
                out.push(vec![name.to_owned()]);
            }
        }
    }
    out
}

pub fn read(jar: &[u8]) -> Result<Facts> {
    let info = l10n::scan(jar)?;
    let mut facts = Facts {
        plugin: info.plugin_name.clone(),
        ..Facts::default()
    };
    let mut found = Found::default();
    open(jar, 0, &mut facts, &mut found)?;
    if info.plugin_name.is_some() {
        facts.messages = info
            .candidates
            .iter()
            .filter(|c| c.recommended && c.korean.is_none() && c.format != Format::Json)
            .map(|c| c.entry.clone())
            .collect();
        for meta in ["plugin.yml", "paper-plugin.yml"] {
            if let Ok(t) = l10n::read_entry(jar, meta) {
                found.commands.extend(plugin_commands(&t));
            }
        }
    }
    // "sort" → the one key name in the language file that ends with it
    for t in std::mem::take(&mut found.tails) {
        let end = format!(".{}", t.name);
        let mut full = facts
            .en
            .values()
            .flat_map(|m| m.keys())
            .filter(|k| k.starts_with("key") && k.ends_with(&end));
        if let (Some(name), None) = (full.next(), full.next())
            && !found.keys.iter().any(|k| k.name == *name)
        {
            found.keys.push(classfile::Key {
                name: name.clone(),
                default: t.default,
            });
        }
    }
    facts.debug_keys = std::mem::take(&mut found.debug);
    facts.keys = found
        .keys
        .into_iter()
        .map(|k| KeyFact {
            name: k.name,
            default: k.default,
        })
        .collect();
    facts.keys.sort_by(|a, b| a.name.cmp(&b.name));
    found.commands.sort();
    found.commands.dedup();
    facts.commands = found.commands;
    facts.configs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(facts)
}

// ---------------------------------------------------------------- every jar of a server

enum From {
    Remote(RemoteFile),
    Own(PathBuf),
}

pub struct Jar {
    /// `item:<id>` or `pack:<key>`
    pub id: String,
    pub name: String,
    pub targets: Vec<String>,
    /// The admin's own item, to open it on the localization tab
    pub item: Option<String>,
    from: From,
}

/// Every mod and plugin jar, each file once
pub fn jars(project: &Project, dir: &Path) -> Vec<Jar> {
    let mut out: Vec<Jar> = Vec::new();
    let add = |out: &mut Vec<Jar>, jar: Jar| {
        let same = |a: &Jar| match (&a.from, &jar.from) {
            (From::Remote(x), From::Remote(y)) => x.sha512 == y.sha512,
            (From::Own(x), From::Own(y)) => x == y,
            _ => false,
        };
        match out.iter_mut().find(|a| same(a)) {
            Some(a) => a.targets.extend(jar.targets),
            None => out.push(jar),
        }
    };
    let is_jar = |p: &str| p.to_ascii_lowercase().ends_with(".jar");
    for item in &project.items {
        for p in &item.placements {
            let from = match (&p.file, &item.source) {
                (Some(f), _) if is_jar(&f.filename) => From::Remote(f.clone()),
                (None, ItemSource::Local { path, .. }) if is_jar(path) && crate::check::check_path(path).is_ok() => {
                    From::Own(dir.join(crate::store::FILES_DIR).join(path))
                }
                _ => continue,
            };
            add(
                &mut out,
                Jar {
                    id: format!("item:{}", item.id),
                    name: item.name.clone(),
                    targets: vec![p.target.clone()],
                    item: Some(item.id.clone()),
                    from,
                },
            );
        }
    }
    if let (Some(pack), Some(listing)) = (&project.modpack, crate::modpack::listing(project, dir)) {
        let servers = crate::modpack::server_targets(project);
        let own: HashMap<&str, Vec<String>> = std::iter::once(CLIENT)
            .chain(servers.iter().map(String::as_str))
            .map(|t| (t, crate::modpack::own_projects(project, t)))
            .collect();
        for f in listing
            .files
            .iter()
            .filter(|f| f.path.starts_with("mods/") && is_jar(&f.path))
        {
            let (Some(sha512), Some(url)) = (&f.sha512, f.urls.first()) else {
                continue;
            };
            let side = pack.side(f);
            let targets: Vec<String> = std::iter::once((CLIENT, side.client()))
                .chain(servers.iter().map(|s| (s.as_str(), side.server())))
                .filter(|(t, here)| *here && !f.project_id.as_ref().is_some_and(|id| own[t].contains(id)))
                .map(|(t, _)| t.to_owned())
                .collect();
            if targets.is_empty() {
                continue;
            }
            let file = RemoteFile {
                version_id: f.version_id.clone().unwrap_or_default(),
                version_number: f.version.clone().unwrap_or_default(),
                loaders: Vec::new(),
                url: url.clone(),
                filename: f.path.rsplit('/').next().unwrap_or(&f.path).to_owned(),
                size: f.size,
                sha512: sha512.clone(),
                sha1: String::new(),
                game_versions: Vec::new(),
                version_type: String::new(),
                dependencies: Vec::new(),
            };
            let name = f.name.clone().unwrap_or_else(|| file.filename.clone());
            add(
                &mut out,
                Jar {
                    id: format!("pack:{}", f.key()),
                    name,
                    targets,
                    item: None,
                    from: From::Remote(file),
                },
            );
        }
    }
    out
}

fn cache_file(root: &Path, sha512: &str) -> PathBuf {
    root.join("cache").join(CACHE).join(format!("{sha512}.json"))
}

fn bytes_of(dir: &Path, from: &From) -> Result<Vec<u8>> {
    match from {
        From::Remote(f) => l10n::fetch(dir, f),
        From::Own(p) => std::fs::read(p).map_err(io("read", p)),
    }
}

fn facts_of(root: &Path, dir: &Path, jar: &Jar, download: bool) -> Result<Option<Facts>> {
    let (sha, own) = match &jar.from {
        From::Remote(f) => (f.sha512.clone(), None),
        From::Own(p) => {
            let b = std::fs::read(p).map_err(io("read", p))?;
            (hex::encode(Sha512::digest(&b)), Some(b))
        }
    };
    if sha.len() != 128 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("bad sha512"));
    }
    let cache = cache_file(root, &sha);
    if let Ok(b) = std::fs::read(&cache)
        && let Ok(f) = serde_json::from_slice(&b)
    {
        return Ok(Some(f));
    }
    if own.is_none() && !download {
        return Ok(None);
    }
    let bytes = match own {
        Some(b) => b,
        None => bytes_of(dir, &jar.from)?,
    };
    let facts = read(&bytes)?;
    if let Some(parent) = cache.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    let tmp = cache.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&facts).expect("json")).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &cache).map_err(io("write", &cache))?;
    Ok(Some(facts))
}

/// What is known about a server's jars
pub struct Scan {
    pub jars: Vec<(Jar, Facts)>,
    /// Not read yet (`download: false`)
    pub waiting: usize,
    /// (name, why)
    pub failed: Vec<(String, String)>,
    /// Keys the modpack sets for new players
    pub pack_keys: BTreeMap<String, String>,
}

/// Reads every jar. `download: false` only uses what was read before.
pub fn scan(root: &Path, project: &Project, dir: &Path, download: bool, step: &(dyn Fn(&str) + Sync)) -> Scan {
    let list = jars(project, dir);
    let total = list.len();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::atomic::AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Result<Option<Facts>>)>> = Mutex::new(Vec::with_capacity(total));
    std::thread::scope(|s| {
        for _ in 0..WORKERS.min(total) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(jar) = list.get(i) else { break };
                    let r = facts_of(root, dir, jar, download);
                    let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    if download {
                        step(&format!("모드 읽는 중 {n}/{total} · {}", jar.name));
                    }
                    results.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    results.sort_by_key(|(i, _)| *i);
    let mut out = Scan {
        jars: Vec::new(),
        waiting: 0,
        failed: Vec::new(),
        pack_keys: BTreeMap::new(),
    };
    match pack_keys(root, project, dir, download) {
        Ok(Some(k)) => out.pack_keys = k,
        Ok(None) => {}
        Err(e) => out.failed.push(("모드팩의 기본 조작키".into(), e.to_string())),
    }
    for (jar, (_, r)) in list.into_iter().zip(results) {
        match r {
            Ok(Some(f)) => out.jars.push((jar, f)),
            Ok(None) => out.waiting += 1,
            Err(e) => out.failed.push((jar.name, e.to_string())),
        }
    }
    out
}

/// A text file inside one of the jars (a default settings file)
pub fn config_text(project: &Project, dir: &Path, jar: &str, entry: &str) -> Result<String> {
    let list = jars(project, dir);
    let j = list
        .iter()
        .find(|j| j.id == jar)
        .ok_or_else(|| crate::error::Error::NotFound(jar.to_owned()))?;
    l10n::read_entry(&bytes_of(dir, &j.from)?, entry)
}

// ---------------------------------------------------------------- a modpack's own settings

/// A file on the web read in pieces: one settings file out of a pack of hundreds of MB
struct Ranged {
    agent: ureq::Agent,
    url: String,
    size: u64,
    pos: u64,
    start: u64,
    block: Vec<u8>,
}

impl Ranged {
    const BLOCK: u64 = 512 * 1024;
}

impl Read for Ranged {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        if self.pos < self.start || self.pos >= self.start + self.block.len() as u64 {
            // the end of a ZIP is its table of contents: a block that ends there holds most of it
            let start = if self.size - self.pos < 64 * 1024 {
                self.size.saturating_sub(Self::BLOCK)
            } else {
                self.pos
            };
            let end = (start + Self::BLOCK).min(self.size);
            let fail = |e: ureq::Error| std::io::Error::other(e.to_string());
            let mut r = self
                .agent
                .get(&self.url)
                .header("Range", format!("bytes={start}-{}", end - 1))
                .call()
                .map_err(fail)?;
            if r.status().as_u16() != 206 {
                return Err(std::io::Error::other("the site does not send parts of a file"));
            }
            self.block = r
                .body_mut()
                .with_config()
                .limit(Self::BLOCK + 1)
                .read_to_vec()
                .map_err(fail)?;
            if self.block.len() as u64 != end - start {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            self.start = start;
        }
        let at = (self.pos - self.start) as usize;
        let n = buf.len().min(self.block.len() - at);
        buf[..n].copy_from_slice(&self.block[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl std::io::Seek for Ranged {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let to = match to {
            std::io::SeekFrom::Start(n) => i128::from(n),
            std::io::SeekFrom::End(n) => i128::from(self.size) + i128::from(n),
            std::io::SeekFrom::Current(n) => i128::from(self.pos) + i128::from(n),
        };
        self.pos = u64::try_from(to).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// Text files out of the server's modpack, checked against the hashes in its list
fn pack_texts(pack: &crate::modpack::Modpack, files: &[&crate::modpack::PackFile]) -> Result<Vec<String>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let net = |e: String| crate::error::Error::Network(format!("{}: {e}", pack.name));
    let web = Ranged {
        agent: l10n::agent(),
        url: pack.url.clone(),
        size: pack.size,
        pos: 0,
        start: 0,
        block: Vec::new(),
    };
    let mut zip = zip::ZipArchive::new(web).map_err(|e| net(e.to_string()))?;
    files
        .iter()
        .map(|f| {
            let entry = f
                .entry
                .as_deref()
                .ok_or_else(|| crate::error::Error::NotFound(f.path.clone()))?;
            let mut out = Vec::new();
            zip.by_name(entry)
                .map_err(|e| net(e.to_string()))?
                .take(f.size + 1)
                .read_to_end(&mut out)
                .map_err(|e| net(e.to_string()))?;
            if f.sha256.as_deref() != Some(hex::encode(sha2::Sha256::digest(&out)).as_str()) {
                return Err(net(format!("{} does not match its hash", f.path)));
            }
            String::from_utf8(out).map_err(|_| invalid(format!("{}: UTF-8 글자가 아니에요", f.path)))
        })
        .collect()
}

/// The pack's own settings files that go to the servers
pub fn pack_configs(project: &Project, dir: &Path) -> Vec<ConfigFact> {
    let (Some(pack), Some(listing)) = (&project.modpack, crate::modpack::listing(project, dir)) else {
        return Vec::new();
    };
    listing
        .files
        .iter()
        .filter(|f| f.entry.is_some() && f.size <= 1024 * 1024 && pack.side(f).server())
        .filter_map(|f| {
            config_entry(&f.path, None).map(|path| ConfigFact {
                entry: f.path.clone(),
                path,
                size: f.size,
            })
        })
        .collect()
}

pub fn pack_config(project: &Project, dir: &Path, path: &str) -> Result<String> {
    let missing = || crate::error::Error::NotFound(path.to_owned());
    let pack = project.modpack.as_ref().ok_or_else(missing)?;
    let listing = crate::modpack::listing(project, dir).ok_or_else(missing)?;
    let f = listing
        .files
        .iter()
        .find(|f| f.path == path && f.entry.is_some() && f.size <= 1024 * 1024)
        .ok_or_else(missing)?;
    Ok(pack_texts(pack, &[f])?.remove(0))
}

/// Keys the pack itself starts players with: its `options.txt`, or the "Default Options" mod's files
fn pack_keys(root: &Path, project: &Project, dir: &Path, download: bool) -> Result<Option<BTreeMap<String, String>>> {
    let Some(pack) = &project.modpack else {
        return Ok(Some(BTreeMap::new()));
    };
    let cache = cache_file(
        root,
        &format!("pack-{}", hex::encode(Sha512::digest(pack.url.as_bytes()))),
    );
    if let Ok(b) = std::fs::read(&cache)
        && let Ok(keys) = serde_json::from_slice(&b)
    {
        return Ok(Some(keys));
    }
    if !download {
        return Ok(None);
    }
    let Some(listing) = crate::modpack::listing(project, dir) else {
        return Ok(None);
    };
    let files: Vec<_> = [
        "config/defaultoptions/options.txt",
        "config/defaultoptions/keybindings.txt",
        "options.txt",
    ]
    .iter()
    .filter_map(|p| {
        listing
            .files
            .iter()
            .find(|f| f.path == *p && f.entry.is_some() && f.size < MAX_ENTRY && pack.side(f).client())
    })
    .collect();
    let keys: BTreeMap<String, String> = pack_texts(pack, &files)?.iter().flat_map(|t| read_options(t)).collect();
    if let Some(parent) = cache.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    std::fs::write(&cache, serde_json::to_vec(&keys).expect("json")).map_err(io("write", &cache))?;
    Ok(Some(keys))
}

// ---------------------------------------------------------------- Korean for many mods

/// namespace → key → Korean
pub type Texts = BTreeMap<String, BTreeMap<String, String>>;

pub fn texts_of(dir: &Path) -> Result<Texts> {
    let path = dir.join(l10n::TRANSLATIONS_DIR).join(TEXTS);
    match std::fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| invalid(format!("{TEXTS}: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Texts::new()),
        Err(e) => Err(io("read", &path)(e)),
    }
}

fn write_texts(dir: &Path, texts: &Texts) -> Result<()> {
    let path = dir.join(l10n::TRANSLATIONS_DIR).join(TEXTS);
    let parent = path.parent().expect("has a folder");
    std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(texts).expect("json")).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &path).map_err(io("write", &path))
}

/// Something a person would translate: has letters that are not only a placeholder
pub fn translatable(s: &str) -> bool {
    let mut rest = s.to_owned();
    for t in tokens(s) {
        rest = rest.replacen(&t, "", 1);
    }
    rest.chars().filter(|c| c.is_alphabetic()).count() > 1
}

/// Placeholders and formatting codes a translation must keep
pub fn tokens(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let rest = &c[i..];
        let len = match c[i] {
            '%' => {
                let mut n = 1;
                while rest
                    .get(n)
                    .is_some_and(|x| x.is_ascii_digit() || matches!(x, '$' | '.' | '-' | '+' | '#' | ','))
                {
                    n += 1;
                }
                rest.get(n)
                    .filter(|x| x.is_ascii_alphabetic() || **x == '%')
                    .map(|_| n + 1)
            }
            '§' => rest.get(1).filter(|x| x.is_ascii_alphanumeric()).map(|_| 2),
            '{' => rest
                .iter()
                .position(|x| *x == '}')
                .filter(|n| *n <= 40 && !rest[..*n].contains(&' '))
                .map(|n| n + 1),
            '\n' => Some(1),
            _ => None,
        };
        match len {
            Some(n) => {
                out.push(rest[..n].iter().collect());
                i += n;
            }
            None => i += 1,
        }
    }
    out
}

/// What is wrong with a translation's placeholders
pub fn token_problem(source: &str, value: &str) -> Option<String> {
    // `%1$s` and `%s` may trade places: only how many there are counts
    let plain = |t: &String| match (t.strip_prefix('%'), t.split_once('$')) {
        (Some(_), Some((_, kind))) => format!("%{kind}"),
        _ => t.clone(),
    };
    let count = |s: &str| {
        let mut m: BTreeMap<String, i32> = BTreeMap::new();
        tokens(s).iter().for_each(|t| *m.entry(plain(t)).or_default() += 1);
        m
    };
    let (a, b) = (count(source), count(value));
    let more = |a: &BTreeMap<String, i32>, b: &BTreeMap<String, i32>| -> Vec<String> {
        a.iter()
            .filter(|(t, n)| b.get(*t).unwrap_or(&0) < n)
            .map(|(t, _)| t.replace('\n', "줄바꿈"))
            .collect()
    };
    let (lost, added) = (more(&a, &b), more(&b, &a));
    let mut out = Vec::new();
    if !lost.is_empty() {
        out.push(format!("빠짐: {}", lost.join(" ")));
    }
    if !added.is_empty() {
        out.push(format!("더해짐: {}", added.join(" ")));
    }
    (!out.is_empty()).then(|| out.join(" · "))
}

/// Every text on the players' side: namespace, key, English, whether Korean exists already
pub struct Lines<'a> {
    ko: HashMap<&'a str, &'a str>,
    saved: &'a Texts,
    units: HashSet<(String, String)>,
}

impl<'a> Lines<'a> {
    pub fn new(project: &Project, dir: &Path, scan: &'a Scan, saved: &'a Texts) -> Result<Self> {
        let mut units = HashSet::new();
        for item in &project.items {
            for u in l10n::units(dir, &item.id, CLIENT)? {
                if let Some((ns, _)) = lang_entry(&u.entry) {
                    units.extend(u.strings.keys().map(|k| (ns.to_owned(), k.clone())));
                }
            }
        }
        let ko = scan
            .jars
            .iter()
            .flat_map(|(_, f)| f.ko.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .collect();
        Ok(Self { ko, saved, units })
    }
    pub fn saved(&self, ns: &str, key: &str) -> Option<&'a str> {
        self.saved.get(ns).and_then(|m| m.get(key)).map(String::as_str)
    }
    pub fn existing(&self, key: &str) -> Option<&'a str> {
        self.ko.get(key).copied()
    }
    /// Korean is there: the mod's own, from the localization tab, or saved here
    pub fn done(&self, ns: &str, key: &str) -> bool {
        self.saved(ns, key).is_some()
            || self.existing(key).is_some()
            || self.units.contains(&(ns.to_owned(), key.to_owned()))
    }
    pub fn missing<'f>(&self, facts: &'f Facts) -> Vec<(&'f str, &'f str, &'f str)> {
        facts
            .en
            .iter()
            .flat_map(|(ns, m)| m.iter().map(move |(k, v)| (ns.as_str(), k.as_str(), v.as_str())))
            .filter(|(ns, k, v)| translatable(v) && !self.done(ns, k))
            .collect()
    }
}

/// English texts without Korean of the chosen jars, in files an AI can take in one go
pub fn batch(scan: &Scan, lines: &Lines, chosen: &[String], limit: usize) -> Vec<Map<String, Value>> {
    let mut out: Vec<Map<String, Value>> = Vec::new();
    let mut size = usize::MAX;
    let mut seen = HashSet::new();
    for (_, facts) in scan
        .jars
        .iter()
        .filter(|(j, _)| chosen.contains(&j.id) && j.targets.iter().any(|t| t == CLIENT))
    {
        for (_, key, en) in lines.missing(facts) {
            if !seen.insert(key) {
                continue;
            }
            let n = key.len() + en.len() + 8;
            if size.saturating_add(n) > limit {
                out.push(Map::new());
                size = 0;
            }
            size += n;
            out.last_mut()
                .expect("one was pushed")
                .insert(key.to_owned(), Value::String(en.to_owned()));
        }
    }
    out
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub saved: usize,
    /// Came back in English
    pub unchanged: usize,
    pub unknown: usize,
    /// Not saved: placeholders differ
    pub broken: Vec<Broken>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Broken {
    pub key: String,
    pub source: String,
    pub value: String,
    pub problem: String,
}

/// Saves Korean by key. An empty text takes the saved one back. Keys no mod has are ignored.
pub fn save_texts(dir: &Path, scan: &Scan, strings: &BTreeMap<String, String>) -> Result<Saved> {
    let mut by_key: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
    for (_, f) in scan.jars.iter().filter(|(j, _)| j.targets.iter().any(|t| t == CLIENT)) {
        for (ns, m) in &f.en {
            for (k, v) in m {
                by_key.entry(k).or_default().push((ns, v));
            }
        }
    }
    let mut all = texts_of(dir)?;
    let mut out = Saved::default();
    for (key, value) in strings {
        let Some(places) = by_key.get(key.as_str()) else {
            out.unknown += 1;
            continue;
        };
        let source = places[0].1;
        // line breaks at the end are the source's own: an editor or an AI easily loses them
        let breaks = |s: &str| s.trim_end_matches(['\r', '\n']).len();
        let value = format!("{}{}", &value[..breaks(value)], &source[breaks(source)..]);
        if value.trim().is_empty() {
            for (ns, _) in places {
                if let Some(m) = all.get_mut(*ns) {
                    m.remove(key);
                }
            }
            continue;
        }
        if value == source {
            out.unchanged += 1;
            continue;
        }
        if let Some(problem) = token_problem(source, &value) {
            out.broken.push(Broken {
                key: key.clone(),
                source: source.to_owned(),
                value: value.to_owned(),
                problem,
            });
            continue;
        }
        for (ns, _) in places {
            all.entry((*ns).to_owned())
                .or_default()
                .insert(key.clone(), value.to_owned());
        }
        out.saved += 1;
    }
    all.retain(|_, m| !m.is_empty());
    write_texts(dir, &all)?;
    Ok(out)
}

// ---------------------------------------------------------------- key bindings

/// The game's own keys: name, usual key, Korean
const GAME_KEYS: [(&str, &str, &str); 36] = [
    ("key.forward", "key.keyboard.w", "앞으로 걷기"),
    ("key.back", "key.keyboard.s", "뒤로 걷기"),
    ("key.left", "key.keyboard.a", "왼쪽으로 걷기"),
    ("key.right", "key.keyboard.d", "오른쪽으로 걷기"),
    ("key.jump", "key.keyboard.space", "점프"),
    ("key.sneak", "key.keyboard.left.shift", "웅크리기"),
    ("key.sprint", "key.keyboard.left.control", "달리기"),
    ("key.attack", "key.mouse.left", "공격·부수기"),
    ("key.use", "key.mouse.right", "사용·놓기"),
    ("key.pickItem", "key.mouse.middle", "블록 고르기"),
    ("key.inventory", "key.keyboard.e", "보관함 열기"),
    ("key.swapOffhand", "key.keyboard.f", "반대 손으로 바꾸기"),
    ("key.drop", "key.keyboard.q", "아이템 버리기"),
    ("key.chat", "key.keyboard.t", "채팅 열기"),
    ("key.command", "key.keyboard.slash", "명령어 열기"),
    ("key.playerlist", "key.keyboard.tab", "플레이어 목록"),
    ("key.socialInteractions", "key.keyboard.p", "소셜 상호작용"),
    ("key.advancements", "key.keyboard.l", "발전 과제"),
    ("key.screenshot", "key.keyboard.f2", "스크린샷 찍기"),
    ("key.togglePerspective", "key.keyboard.f5", "시점 바꾸기"),
    ("key.fullscreen", "key.keyboard.f11", "전체 화면"),
    ("key.smoothCamera", "key.keyboard.unknown", "부드러운 시점"),
    ("key.spectatorOutlines", "key.keyboard.unknown", "관전자 강조"),
    (
        "key.saveToolbarActivator",
        "key.keyboard.c",
        "단축 바 저장 (크리에이티브)",
    ),
    (
        "key.loadToolbarActivator",
        "key.keyboard.x",
        "단축 바 불러오기 (크리에이티브)",
    ),
    ("key.hotbar.1", "key.keyboard.1", "단축 바 1"),
    ("key.hotbar.2", "key.keyboard.2", "단축 바 2"),
    ("key.hotbar.3", "key.keyboard.3", "단축 바 3"),
    ("key.hotbar.4", "key.keyboard.4", "단축 바 4"),
    ("key.hotbar.5", "key.keyboard.5", "단축 바 5"),
    ("key.hotbar.6", "key.keyboard.6", "단축 바 6"),
    ("key.hotbar.7", "key.keyboard.7", "단축 바 7"),
    ("key.hotbar.8", "key.keyboard.8", "단축 바 8"),
    ("key.hotbar.9", "key.keyboard.9", "단축 바 9"),
    // fixed in the game, listed so that nothing is moved there
    ("", "key.keyboard.f1", "화면 표시 숨기기"),
    ("", "key.keyboard.f3", "F3 화면"),
];
const NO_KEY: &str = "key.keyboard.unknown";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub name: String,
    pub label: String,
    /// The mod it belongs to; empty for the game itself
    pub owner: String,
    pub game: bool,
    pub default: Option<String>,
    /// What the players start with, when the admin set it
    pub value: Option<String>,
    /// Works only while a bag or chest is open: may share a key with the others
    pub screen: bool,
    /// How much its mod adds to the game: the bigger one keeps its key
    #[serde(skip)]
    pub weight: usize,
    /// `default` is what the modpack gives new players
    pub pack: bool,
}

impl Binding {
    pub fn now(&self) -> Option<&str> {
        self.value.as_deref().or(self.default.as_deref())
    }
}

fn option_key(name: &str) -> String {
    format!("key_{name}")
}

/// Key of a game option the contract can carry (MANIFEST_V1 §6.6)
fn option_ok(key: &str) -> bool {
    (1..=128).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

pub fn bindings(project: &Project, scan: &Scan, saved: &Texts) -> Vec<Binding> {
    let value = |name: &str| {
        project
            .game_options
            .iter()
            .find(|o| o.key == option_key(name))
            .map(|o| o.value.clone())
    };
    let mut out: Vec<Binding> = GAME_KEYS
        .iter()
        .filter(|(n, _, _)| !n.is_empty())
        .map(|(n, d, ko)| Binding {
            name: (*n).into(),
            label: (*ko).into(),
            owner: String::new(),
            game: true,
            default: Some((*d).into()),
            value: value(n),
            // these two only work inside the creative inventory
            screen: n.contains("ToolbarActivator"),
            weight: 0,
            pack: false,
        })
        .collect();
    let client = || scan.jars.iter().filter(|(j, _)| j.targets.iter().any(|t| t == CLIENT));
    let text = |key: &str| {
        saved
            .values()
            .find_map(|m| m.get(key))
            .or_else(|| client().find_map(|(_, f)| f.ko.get(key)))
            .or_else(|| client().find_map(|(_, f)| f.en.values().find_map(|m| m.get(key))))
            .cloned()
    };
    for (jar, facts) in client() {
        let weight = facts.en.values().map(BTreeMap::len).sum();
        // named like a key in the language file, but made in a way the code does not show
        let named = facts
            .en
            .values()
            .flat_map(|m| m.keys())
            .filter(|k| {
                (k.starts_with("key.") || k.starts_with("keybind.") || k.starts_with("keybinds."))
                    && !facts.debug_keys.contains(k)
                    && !k.contains("categor")
                    && !k.contains("keyboard")
                    && !k.starts_with("key.mouse.")
                    && !k.contains(".short.")
                    && ![".desc", ".description", ".tooltip"].iter().any(|e| k.ends_with(e))
            })
            // "key.mod" beside "key.mod.open" is a heading
            .filter(|k| {
                !facts
                    .en
                    .values()
                    .flat_map(|m| m.keys())
                    .any(|o| o.len() > k.len() + 1 && o.starts_with(k.as_str()) && o.as_bytes()[k.len()] == b'.')
            })
            .map(|k| KeyFact {
                name: k.clone(),
                default: None,
            });
        for k in facts.keys.iter().cloned().chain(named) {
            if out.iter().any(|b| b.name == k.name) {
                continue;
            }
            let lower = format!("{} {}", k.name, jar.name).to_lowercase();
            out.push(Binding {
                label: text(&k.name).unwrap_or_else(|| k.name.clone()),
                owner: jar.name.clone(),
                game: false,
                default: k.default.clone(),
                value: value(&k.name),
                screen: k.name.ends_with(".sort")
                    || [
                        "inventoryprofiles",
                        "inventory profiles",
                        "ipn",
                        "roughly enough",
                        "just enough",
                        "emi",
                        "mouse tweaks",
                        "recipe viewer",
                    ]
                    .iter()
                    .any(|w| {
                        lower
                            .split(|c: char| !c.is_alphanumeric() && c != ' ')
                            .any(|p| p.trim() == *w)
                            || (w.contains(' ') && lower.contains(w))
                    }),
                name: k.name.clone(),
                weight,
                pack: false,
            });
        }
    }
    for b in &mut out {
        if let Some(key) = scan.pack_keys.get(&b.name) {
            b.default = Some(key.clone());
            b.pack = true;
        }
    }
    // set by hand for a key no jar showed
    for o in project.game_options.iter().filter(|o| o.key.starts_with("key_")) {
        let name = &o.key[4..];
        if !out.iter().any(|b| b.name == name) {
            out.push(Binding {
                name: name.into(),
                label: text(name).unwrap_or_else(|| name.into()),
                owner: "?".into(),
                game: false,
                default: None,
                value: Some(o.value.clone()),
                screen: false,
                weight: 0,
                pack: false,
            });
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Move {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// Keys that actions of different mods answer to. Two of one mod on one key are its author's choice.
pub fn clashes(list: &[Binding]) -> BTreeMap<String, Vec<String>> {
    let mut by: BTreeMap<String, Vec<&Binding>> = BTreeMap::new();
    for b in list {
        if let Some(k) = b.now().filter(|k| *k != NO_KEY) {
            by.entry(k.to_owned()).or_default().push(b);
        }
    }
    by.retain(|_, v| {
        v.iter()
            .filter(|b| !b.screen)
            .map(|b| b.owner.as_str())
            .collect::<HashSet<_>>()
            .len()
            > 1
    });
    by.into_iter()
        .map(|(k, v)| (k, v.into_iter().filter(|b| !b.screen).map(|b| b.name.clone()).collect()))
        .collect()
}

/// Gives every action its own key: the game's and the admin's choices stay, the rest moves to the
/// nearest free key. Settings and debugging keys go to a free function key, or to no key at all.
pub fn arrange(list: &[Binding]) -> Vec<Move> {
    const NEAR: &str = "rghbvncxzjkuyiomp";
    const NEAR_SIGNS: [&str; 10] = [
        "grave.accent",
        "left.bracket",
        "right.bracket",
        "semicolon",
        "apostrophe",
        "comma",
        "period",
        "minus",
        "equal",
        "backslash",
    ];
    const FUNCTION: usize = 6;
    const FAR: [&str; 23] = [
        "f6",
        "f7",
        "f8",
        "f9",
        "f10",
        "f12",
        "keypad.0",
        "keypad.1",
        "keypad.2",
        "keypad.3",
        "keypad.4",
        "keypad.5",
        "keypad.6",
        "keypad.7",
        "keypad.8",
        "keypad.9",
        "home",
        "end",
        "page.up",
        "page.down",
        "insert",
        "delete",
        "pause",
    ];
    let full = |k: &str| format!("key.keyboard.{k}");
    let near: Vec<String> = NEAR
        .chars()
        .map(|c| full(&c.to_string()))
        .chain(NEAR_SIGNS.iter().map(|s| full(s)))
        .collect();
    let far: Vec<String> = FAR.iter().map(|s| full(s)).collect();
    let mut taken: HashSet<String> = list
        .iter()
        .filter(|b| !b.screen)
        .filter_map(|b| b.now().map(str::to_owned))
        .collect();
    taken.extend(
        GAME_KEYS
            .iter()
            .filter(|(n, _, _)| n.is_empty())
            .map(|(_, k, _)| (*k).to_owned()),
    );
    let rare = |b: &Binding| {
        let n = b.name.to_lowercase();
        // the game's own list of who to mute: few players ever open it
        b.name == "key.socialInteractions"
            || [
                "debug", "reload", "toggle", "config", "setting", "option", "increase", "decrease", "next", "prev",
                "dev", "refresh",
            ]
            .iter()
            .any(|w| n.contains(w))
    };
    let words = |b: &Binding| -> Vec<String> {
        let last = b.name.rsplit('.').next().unwrap_or(&b.name).to_lowercase();
        last.split(|c: char| !c.is_ascii_alphabetic())
            .filter_map(|w| w.chars().next())
            .map(|c| full(&c.to_string()))
            .collect()
    };
    let mut movers: Vec<(String, &Binding)> = Vec::new();
    for (key, names) in clashes(list) {
        let mut group: Vec<&Binding> = list.iter().filter(|b| names.contains(&b.name)).collect();
        // who keeps the key: the game, then the admin's choice, then an everyday action, then the one
        // the key is named after ("open backpack" on B)
        group.sort_by_key(|b| {
            (
                !b.game || rare(b),
                b.value.is_none(),
                rare(b),
                !words(b).contains(&key),
                std::cmp::Reverse(b.weight),
                b.name.clone(),
            )
        });
        for b in &group[1..] {
            // the admin chose this one on purpose: the clash is theirs to solve
            if (b.game && !rare(b))
                || b.value.is_some()
                || b.owner == group[0].owner
                || !option_ok(&option_key(&b.name))
            {
                continue;
            }
            movers.push((key.clone(), b));
        }
    }
    movers.sort_by_key(|(_, b)| (rare(b), std::cmp::Reverse(b.weight), b.name.clone()));
    let mut out = Vec::new();
    for (key, b) in movers {
        // the first letters of its English name, when one is free ("open map" → O, M)
        let letters = words(b).into_iter().filter(|k| near.contains(k));
        let order: Vec<String> = if rare(b) {
            far[..FUNCTION].iter().cloned().chain([NO_KEY.to_owned()]).collect()
        } else {
            letters.chain(near.iter().cloned()).chain(far.iter().cloned()).collect()
        };
        if let Some(to) = order.into_iter().find(|k| k == NO_KEY || !taken.contains(k)) {
            taken.insert(to.clone());
            out.push(Move {
                name: b.name.clone(),
                from: key,
                to,
            });
        }
    }
    out
}

/// Keys from a player's own `options.txt`: (name, key)
pub fn read_options(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.trim_end().strip_prefix("key_")?.split_once(':'))
        .filter(|(n, v)| option_ok(&option_key(n)) && v.starts_with("key.") && v.len() <= 80)
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
        .collect()
}

/// Sets what players start with. `None`: the mod's own default again.
pub fn set_options(project: &mut Project, values: &BTreeMap<String, Option<String>>) -> Result<()> {
    for (key, value) in values {
        if !option_ok(key) {
            return Err(invalid(format!(
                "{key}: 이 이름은 배포에 담을 수 없어요(영문·숫자·_ . - 만)"
            )));
        }
        match value {
            None => project.game_options.retain(|o| o.key != *key),
            Some(v) => match project.game_options.iter_mut().find(|o| o.key == *key) {
                Some(o) => o.value = v.clone(),
                None => project.game_options.push(GameOption {
                    key: key.clone(),
                    value: v.clone(),
                    enforce: false,
                }),
            },
        }
    }
    project.validate()
}

/// `version` for a new options.txt. Without it the game takes the file for a very old one, reads key
/// names as numbers and gives up on the whole file. A lower number than the game's own is fine.
pub fn options_version(minecraft: &str) -> &'static str {
    let mut n = minecraft.split('.').map(|p| {
        p.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0)
    });
    match (n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0)) {
        (1, 21, 0..=10) => "3953",
        (1, 21, _) => "4671",
        (1, 20, _) => "3463",
        (1, ..=19, _) => "2586",
        _ => "4671",
    }
}

// ---------------------------------------------------------------- Korean commands

/// Mod that gives commands other names on mod servers ("Command Aliases", MIT)
pub const ALIAS_MOD: &str = "dHTBnV1v";

/// Files that give a server its Korean command names: (path, bytes)
pub fn alias_files(project: &Project, target: &crate::project::Target) -> Vec<(String, Vec<u8>)> {
    use crate::project::SoftwareName as S;
    let list = &project.command_aliases;
    if list.is_empty() {
        return Vec::new();
    }
    match target.software.name {
        S::Paper | S::Purpur => {
            let aliases: Map<String, Value> = list.iter().map(|a| (a.alias.clone(), serde_json::json!([format!("{} $1-", a.command)]))).collect();
            // JSON is YAML too
            let doc = serde_json::json!({ "command-block-overrides": [], "ignore-vanilla-permissions": false, "aliases": aliases });
            vec![("commands.yml".into(), serde_json::to_vec_pretty(&doc).expect("json"))]
        }
        S::Fabric | S::NeoForge | S::Forge => list
            .iter()
            .map(|a| {
                let doc = serde_json::json!({ "schemaVersion": 1, "commandMode": "COMMAND_REDIRECT", "command": a.alias, "redirectTo": a.command });
                let name = &hex::encode(Sha512::digest(a.alias.as_bytes()))[..10];
                (format!("config/commandaliases/dot-{name}.json"), serde_json::to_vec_pretty(&doc).expect("json"))
            })
            .collect(),
        S::Vanilla | S::Velocity => Vec::new(),
    }
}

/// Mod servers that would get alias files nothing reads
pub fn aliases_without_mod(project: &Project) -> Vec<String> {
    if project.command_aliases.is_empty() {
        return Vec::new();
    }
    let pack_servers = crate::modpack::server_targets(project);
    let in_pack = project
        .modpack
        .iter()
        .flat_map(|m| &m.provides)
        .any(|p| p.project_id == ALIAS_MOD && p.side.server());
    project
        .targets
        .iter()
        .filter(|t| t.software.name.mod_loader().is_some())
        .filter(|t| !(in_pack && pack_servers.contains(&t.id)))
        .filter(|t| {
            !project.items.iter().any(|i| {
                matches!(&i.source, ItemSource::Modrinth { project_id, .. } if project_id == ALIAS_MOD)
                    && i.placements.iter().any(|p| p.target == t.id)
            })
        })
        .map(|t| t.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(name: &str, default: &str) -> Binding {
        Binding {
            name: name.into(),
            label: name.into(),
            owner: name.into(),
            game: false,
            default: Some(default.into()),
            value: None,
            screen: false,
            weight: 0,
            pack: false,
        }
    }

    #[test]
    fn placeholders_must_survive_a_translation() {
        assert_eq!(
            tokens("§aHi %1$s, %d%% {name}\n"),
            ["§a", "%1$s", "%d", "%%", "{name}", "\n"]
        );
        assert_eq!(token_problem("%1$s hits %2$s", "%2$s을(를) %1$s이 때림"), None);
        assert_eq!(token_problem("Hi %s", "안녕").as_deref(), Some("빠짐: %s"));
        assert!(!translatable("%s") && !translatable("§a%d%%") && translatable("Open %s"));
    }

    #[test]
    fn keys_move_off_the_games_and_each_other() {
        let mut list = vec![
            Binding {
                game: true,
                ..binding("key.inventory", "key.keyboard.e")
            },
            binding("key.bag.open_bag", "key.keyboard.e"),
            binding("key.map.open_map", "key.keyboard.m"),
            binding("key.menu.open", "key.keyboard.m"),
            binding("key.x.toggle_debug", "key.keyboard.m"),
            Binding {
                screen: true,
                ..binding("key.ipn.sort", "key.keyboard.e")
            },
            binding("key.unbound", NO_KEY),
            binding("key.unbound2", NO_KEY),
        ];
        assert_eq!(clashes(&list)["key.keyboard.e"], ["key.inventory", "key.bag.open_bag"]);
        let moves = arrange(&list);
        let to = |n: &str| moves.iter().find(|m| m.name == n).map(|m| m.to.as_str());
        assert_eq!(to("key.inventory"), None);
        assert_eq!(to("key.bag.open_bag"), Some("key.keyboard.o"));
        assert_eq!(to("key.x.toggle_debug"), Some("key.keyboard.f6"));
        for m in &moves {
            list.iter_mut().find(|b| b.name == m.name).unwrap().value = Some(m.to.clone());
        }
        assert!(clashes(&list).is_empty());
        assert!(arrange(&list).is_empty());
    }

    #[test]
    fn a_players_options_file_gives_keys() {
        let t = "version:3955\r\nlang:ko_kr\r\nkey_key.drop:key.keyboard.q\r\nkey_key.a b:key.keyboard.x\r\nkey_key.old:16\r\nkey_key.zoom:key.keyboard.c\r\n";
        assert_eq!(
            read_options(t),
            [
                ("key.drop".to_owned(), "key.keyboard.q".to_owned()),
                ("key.zoom".to_owned(), "key.keyboard.c".to_owned())
            ]
        );
        assert_eq!(
            (
                options_version("1.21.1"),
                options_version("26.3"),
                options_version("1.20.1")
            ),
            ("3953", "4671", "3463")
        );
    }

    #[test]
    fn a_plugins_own_files_and_commands() {
        let jar = crate::jar::tests::jar(&[
            (
                "plugin.yml",
                "name: Homes\nmain: x.Y\ncommands:\n  home:\n    description: go\n  sethome:\n    aliases: [sh]\npermissions:\n  homes.use:\n    default: true\n",
            ),
            ("config.yml", "limit: 3\n"),
            ("messages.yml", "done: Done now\n"),
            ("assets/homes/lang/en_us.json", "{\"a.b\":\"Open\"}"),
            ("assets/homes/lang/ko_kr.json", "{\"a.b\":\"열기\"}"),
        ]);
        let f = read(&jar).unwrap();
        assert_eq!(f.commands, [vec!["home".to_owned()], vec!["sethome".to_owned()]]);
        assert_eq!(
            f.configs.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(),
            ["plugins/Homes/config.yml", "plugins/Homes/messages.yml"]
        );
        assert_eq!(f.messages, ["messages.yml"]);
        assert_eq!((f.en["homes"]["a.b"].as_str(), f.ko["a.b"].as_str()), ("Open", "열기"));
    }

    #[test]
    fn korean_commands_and_texts_go_into_an_export() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = crate::classify::tests::network();
        p.command_aliases = vec![crate::project::CommandAlias {
            alias: "집".into(),
            command: "home".into(),
        }];
        p.validate().unwrap();
        let paper = p
            .targets
            .iter()
            .find(|t| t.software.name == crate::project::SoftwareName::Paper)
            .unwrap();
        let files = alias_files(&p, paper);
        let doc: Value = serde_json::from_slice(&files[0].1).unwrap();
        assert_eq!(
            (files[0].0.as_str(), &doc["aliases"]["집"][0]),
            ("commands.yml", &Value::from("home $1-"))
        );
        assert!(aliases_without_mod(&p).is_empty());

        let mut fabric = paper.clone();
        fabric.software.name = crate::project::SoftwareName::Fabric;
        let files = alias_files(&p, &fabric);
        let doc: Value = serde_json::from_slice(&files[0].1).unwrap();
        assert!(
            files[0].0.starts_with("config/commandaliases/dot-")
                && doc["redirectTo"] == "home"
                && doc["command"] == "집"
        );
        p.targets = vec![fabric];
        assert_eq!(aliases_without_mod(&p).len(), 1);
        for bad in ["/집", "내 집", ""] {
            p.command_aliases[0].alias = bad.into();
            assert!(p.validate().is_err(), "{bad}");
        }

        // texts: what broke is told, the rest is saved
        let facts = Facts {
            en: [(
                "m".to_owned(),
                [
                    ("a".to_owned(), "Open".to_owned()),
                    ("b".to_owned(), "Hi %s".to_owned()),
                    ("d".to_owned(), "List:\n".to_owned()),
                ]
                .into(),
            )]
            .into(),
            ..Facts::default()
        };
        let jar = Jar {
            id: "x".into(),
            name: "x".into(),
            targets: vec![CLIENT.into()],
            item: None,
            from: From::Own(PathBuf::new()),
        };
        let scan = Scan {
            jars: vec![(jar, facts)],
            waiting: 0,
            failed: Vec::new(),
            pack_keys: BTreeMap::new(),
        };
        let r = save_texts(
            dir.path(),
            &scan,
            &[
                ("a".to_owned(), "열기".to_owned()),
                ("b".to_owned(), "안녕".to_owned()),
                ("c".to_owned(), "?".to_owned()),
                ("d".to_owned(), "목록:".to_owned()),
            ]
            .into(),
        )
        .unwrap();
        assert_eq!((r.saved, r.unknown, r.broken.len()), (2, 1, 1));
        let saved = texts_of(dir.path()).unwrap();
        assert_eq!(saved["m"]["a"], "열기");
        assert_eq!(saved["m"]["d"], "목록:\n", "the line break at the end came back");
        let lines = Lines::new(&p, dir.path(), &scan, &saved).unwrap();
        assert_eq!(lines.missing(&scan.jars[0].1), [("m", "b", "Hi %s")]);
        assert_eq!(batch(&scan, &lines, &["x".to_owned()], 1000).len(), 1);
    }

    /// `DP_JARS=<a folder of jars> cargo test -p dp-core real_jars -- --ignored --nocapture`
    #[test]
    #[ignore = "reads jars on this PC"]
    fn real_jars() {
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("DP_JARS").unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        files.retain(|p| p.extension().is_some_and(|e| e == "jar"));
        files.sort();
        for p in files {
            let t = std::time::Instant::now();
            let f = read(&std::fs::read(&p).unwrap()).unwrap();
            let roots: Vec<String> = f
                .commands
                .iter()
                .filter(|c| c.len() == 1)
                .map(|c| c[0].clone())
                .collect();
            println!(
                "{} {}ms en {} ko {} keys {:?} commands {:?} configs {}",
                p.file_name().unwrap().to_string_lossy(),
                t.elapsed().as_millis(),
                f.en.values().map(BTreeMap::len).sum::<usize>(),
                f.ko.len(),
                f.keys
                    .iter()
                    .map(|k| format!("{}={}", k.name, k.default.as_deref().unwrap_or("?")))
                    .collect::<Vec<_>>(),
                roots,
                f.configs.len()
            );
        }
    }
}
