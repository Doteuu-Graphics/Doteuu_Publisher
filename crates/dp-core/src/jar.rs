//! A mod or plugin jar the admin downloaded themselves ("내 파일 넣기").
//!
//! The jar's own description says what it is: `fabric.mod.json`, `quilt.mod.json`,
//! `META-INF/mods.toml` (Forge), `META-INF/neoforge.mods.toml`, `plugin.yml` /
//! `paper-plugin.yml` (Paper and friends), `velocity-plugin.json`, `bungee.yml`. From that the
//! publisher picks where it goes, the same way as for Modrinth items: a client mod to the
//! client's `mods/` when the client loader can run it, a Paper plugin to every Paper-like
//! server's `plugins/`, a Velocity plugin to the proxy, a Fabric mod also to Fabric servers.

use std::io::Read;

use serde_json::Value;

use crate::error::{Result, invalid};
use crate::project::{CLIENT, Placement, Project, SoftwareName, SyncPolicy};

/// Where the mod says it runs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Both,
    Client,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `fabric`, `quilt`, `forge` or `neoforge`
    Mod { loader: &'static str, side: Side },
    PaperPlugin,
    VelocityPlugin,
    BungeePlugin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JarInfo {
    /// Stable id across versions (`fabric:sodium`, `plugin:LuckPerms`) — `origin.projectId`
    pub id: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub kinds: Vec<Kind>,
}

/// Biggest description file read from a jar
const MAX_ENTRY: u64 = 256 * 1024;

fn entry(zip: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut f = zip.by_name(name).ok()?;
    if f.size() > MAX_ENTRY {
        return None;
    }
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s.trim_start_matches('\u{feff}').to_owned())
}

/// A value that is really there (not a build placeholder like `${version}`)
fn real(v: Option<&str>) -> Option<String> {
    let v = v?.trim();
    (!v.is_empty() && !v.contains("${") && v.len() <= 100).then(|| v.to_owned())
}

/// `key: value` at the top level of a simple YAML file (plugin.yml)
fn yaml_top(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        if line.starts_with([' ', '\t', '#']) {
            return None;
        }
        let (k, v) = line.split_once(':')?;
        (k.trim() == key).then(|| v.split(" #").next().unwrap_or("").trim().trim_matches(['"', '\'']).to_owned())
    })
}

/// `key = "value"` inside the first `[[mods]]` table of a mods.toml (or at the top for `fallback`)
fn toml_mods(text: &str, key: &str) -> Option<String> {
    let mut in_mods = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("[[") || line.starts_with('[') {
            if in_mods {
                break;
            }
            in_mods = line == "[[mods]]";
            continue;
        }
        if in_mods
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            let v = v.split('#').next().unwrap_or("").trim();
            return Some(v.trim_matches(['"', '\'']).to_owned());
        }
    }
    None
}

fn manifest_version(zip: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>) -> Option<String> {
    let mf = entry(zip, "META-INF/MANIFEST.MF")?;
    mf.lines()
        .find_map(|l| l.strip_prefix("Implementation-Version:"))
        .and_then(|v| real(Some(v)))
}

fn side_of(env: Option<&str>) -> Side {
    match env {
        Some("client") => Side::Client,
        Some("server" | "dedicated_server") => Side::Server,
        _ => Side::Both,
    }
}

/// What the jar says about itself. `Err` when it is not a jar or describes nothing we know.
pub fn read(bytes: &[u8], file_name: &str) -> Result<JarInfo> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| invalid(format!("{file_name}: jar(zip) 파일이 아니에요.")))?;
    let mut info = JarInfo { id: None, name: String::new(), version: None, kinds: Vec::new() };
    let set = |info: &mut JarInfo, id: Option<String>, name: Option<String>, version: Option<String>| {
        if info.id.is_none() {
            info.id = id;
        }
        if info.name.is_empty()
            && let Some(n) = name
        {
            info.name = n;
        }
        if info.version.is_none() {
            info.version = version;
        }
    };

    if let Some(text) = entry(&mut zip, "fabric.mod.json")
        && let Ok(v) = serde_json::from_str::<Value>(&text)
    {
        let id = real(v["id"].as_str());
        set(&mut info, id.as_ref().map(|i| format!("fabric:{i}")), real(v["name"].as_str()).or(id), real(v["version"].as_str()));
        info.kinds.push(Kind::Mod { loader: "fabric", side: side_of(v["environment"].as_str()) });
    }
    if let Some(text) = entry(&mut zip, "quilt.mod.json")
        && let Ok(v) = serde_json::from_str::<Value>(&text)
    {
        let q = &v["quilt_loader"];
        let id = real(q["id"].as_str());
        set(&mut info, id.as_ref().map(|i| format!("quilt:{i}")), real(q["metadata"]["name"].as_str()).or(id), real(q["version"].as_str()));
        info.kinds.push(Kind::Mod { loader: "quilt", side: side_of(v["minecraft"]["environment"].as_str()) });
    }
    for (file, loader) in [("META-INF/neoforge.mods.toml", "neoforge"), ("META-INF/mods.toml", "forge")] {
        if let Some(text) = entry(&mut zip, file) {
            let id = real(toml_mods(&text, "modId").as_deref());
            let version = real(toml_mods(&text, "version").as_deref()).or_else(|| manifest_version(&mut zip));
            set(&mut info, id.as_ref().map(|i| format!("{loader}:{i}")), real(toml_mods(&text, "displayName").as_deref()).or(id), version);
            info.kinds.push(Kind::Mod { loader, side: Side::Both });
        }
    }
    for file in ["paper-plugin.yml", "plugin.yml"] {
        if let Some(text) = entry(&mut zip, file) {
            let name = real(yaml_top(&text, "name").as_deref());
            set(&mut info, name.as_ref().map(|n| format!("plugin:{n}")), name, real(yaml_top(&text, "version").as_deref()));
            if !info.kinds.contains(&Kind::PaperPlugin) {
                info.kinds.push(Kind::PaperPlugin);
            }
        }
    }
    if let Some(text) = entry(&mut zip, "velocity-plugin.json")
        && let Ok(v) = serde_json::from_str::<Value>(&text)
    {
        let id = real(v["id"].as_str());
        set(&mut info, id.as_ref().map(|i| format!("velocity:{i}")), real(v["name"].as_str()).or(id), real(v["version"].as_str()));
        info.kinds.push(Kind::VelocityPlugin);
    }
    if entry(&mut zip, "bungee.yml").is_some() {
        info.kinds.push(Kind::BungeePlugin);
    }
    if info.kinds.is_empty() {
        return Err(invalid(format!(
            "{file_name}: 모드·플러그인 정보(fabric.mod.json, mods.toml, plugin.yml 등)를 찾지 못했어요. 파일 탭에서 놓을 곳을 직접 정해 넣을 수 있어요."
        )));
    }
    if info.name.is_empty() {
        info.name = file_name.trim_end_matches(".jar").to_owned();
    }
    Ok(info)
}

/// Can the client loader run a mod made for `loader`?
fn client_runs(client: &str, loader: &str) -> bool {
    client == loader || (client == "quilt" && loader == "fabric")
}

/// Where the jar goes in this project, and notes for the admin. `Err` when nowhere fits.
pub fn placements(project: &Project, info: &JarInfo, file: &str) -> Result<(Vec<Placement>, Vec<String>)> {
    let mut out: Vec<Placement> = Vec::new();
    let mut notes = Vec::new();
    let mut put = |target: &str, folder: &str| {
        if !out.iter().any(|p| p.target == target) {
            out.push(Placement {
                target: target.to_owned(),
                path: format!("{folder}/{file}"),
                sync: SyncPolicy::Enforce,
                group: None,
                file: None,
            });
        }
    };
    let client_loader = project.loader.as_ref().map(|l| l.kind.as_str());
    for kind in &info.kinds {
        match kind {
            Kind::Mod { loader, side } => {
                if *side != Side::Server {
                    match client_loader {
                        Some(c) if client_runs(c, loader) => put(CLIENT, "mods"),
                        Some(c) => notes.push(format!("{loader} 모드라 클라이언트({c})에는 넣지 않았어요.")),
                        None => notes.push("클라이언트에 모드 로더가 없어 클라이언트에는 넣지 않았어요.".into()),
                    }
                }
                if *side != Side::Client {
                    // a Fabric server also takes Quilt mods, as before; NeoForge and Forge only their own
                    let runs = |server: &str| server == *loader || (server == "fabric" && *loader == "quilt");
                    for t in project.targets.iter().filter(|t| t.software.name.mod_loader().is_some_and(runs)) {
                        put(&t.id, "mods");
                    }
                }
            }
            Kind::PaperPlugin => {
                for t in project.targets.iter().filter(|t| t.software.name.takes_paper_plugins()) {
                    put(&t.id, "plugins");
                }
            }
            Kind::VelocityPlugin => {
                for t in project.targets.iter().filter(|t| t.software.name == SoftwareName::Velocity) {
                    put(&t.id, "plugins");
                }
            }
            Kind::BungeePlugin if info.kinds.len() == 1 => {
                notes.push("BungeeCord 플러그인은 Velocity 프록시에서 쓸 수 없어요.".into());
            }
            Kind::BungeePlugin => {}
        }
    }
    if out.is_empty() {
        let why = if notes.is_empty() { "이 프로젝트에는 이 파일을 쓸 곳이 없어요(클라이언트 로더·서버 종류를 확인하세요).".to_owned() } else { notes.join(" ") };
        return Err(invalid(format!("{}: {why}", info.name)));
    }
    Ok((out, notes))
}

/// File name a jar may be saved under (no folders, ends in `.jar`)
pub fn check_file_name(name: &str) -> Result<()> {
    let ok = name.len() <= 200
        && name.to_ascii_lowercase().ends_with(".jar")
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_alphanumeric() || " ._-+()[]".contains(c));
    if ok { Ok(()) } else { Err(invalid(format!("파일 이름을 쓸 수 없어요: {name:?}"))) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub fn jar(files: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            for (name, body) in files {
                z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn reads_what_each_kind_says() {
        let fabric = jar(&[("fabric.mod.json", r#"{"id":"sodium","name":"Sodium","version":"0.6.2","environment":"client"}"#)]);
        let i = read(&fabric, "sodium.jar").unwrap();
        assert_eq!((i.id.as_deref(), i.name.as_str(), i.version.as_deref()), (Some("fabric:sodium"), "Sodium", Some("0.6.2")));
        assert_eq!(i.kinds, [Kind::Mod { loader: "fabric", side: Side::Client }]);

        let plugin = jar(&[("plugin.yml", "name: LuckPerms\nversion: '5.5.71'\nmain: me.lucko.Main\n")]);
        let i = read(&plugin, "LuckPerms-Bukkit.jar").unwrap();
        assert_eq!((i.id.as_deref(), i.version.as_deref()), (Some("plugin:LuckPerms"), Some("5.5.71")));
        assert_eq!(i.kinds, [Kind::PaperPlugin]);

        let forge = jar(&[
            ("META-INF/mods.toml", "modLoader=\"javafml\"\n[[mods]]\nmodId=\"jei\"\nversion=\"${file.jarVersion}\"\ndisplayName=\"Just Enough Items\"\n"),
            ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\nImplementation-Version: 19.21.0\r\n"),
        ]);
        let i = read(&forge, "jei.jar").unwrap();
        assert_eq!((i.id.as_deref(), i.name.as_str(), i.version.as_deref()), (Some("forge:jei"), "Just Enough Items", Some("19.21.0")));

        let velocity = jar(&[("velocity-plugin.json", r#"{"id":"tab","name":"TAB","version":"5.0"}"#)]);
        assert_eq!(read(&velocity, "tab.jar").unwrap().kinds, [Kind::VelocityPlugin]);

        assert!(read(b"not a zip", "x.jar").is_err());
        assert!(read(&jar(&[("readme.txt", "hi")]), "x.jar").is_err());
    }

    #[test]
    fn file_names_stay_plain() {
        assert!(check_file_name("sodium-fabric-0.6.2+mc1.21.jar").is_ok());
        assert!(check_file_name("../x.jar").is_err());
        assert!(check_file_name("x.zip").is_err());
        assert!(check_file_name(".hidden.jar").is_err());
    }
}
