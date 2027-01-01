//! `dot-project.json`: the Publisher's own source format (not a public contract, ECOSYSTEM E-007).

use serde::{Deserialize, Serialize};

use crate::error::{Result, invalid};

pub const PROJECT_FORMAT: &str = "dot.publisher-project";
pub const PROJECT_SCHEMA: u32 = 1;
/// `placement.target` value for the player's game folder
pub const CLIENT: &str = "client";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub format: String,
    pub schema_version: u32,
    /// Launcher server id and manifest id (MANIFEST_V1 §2.2)
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Shown as the manifests' `version`; the admin bumps it
    pub version: String,
    /// Game version, e.g. `26.3`
    pub minecraft: String,
    /// Client mod loader; `None` = vanilla client
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loader: Option<Loader>,
    pub address: Address,
    /// Crossplay (C-1): Bedrock players join through Geyser
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bedrock: Option<Address>,
    /// Channel written by "publish" (P0: one channel)
    pub channel: Channel,
    pub targets: Vec<Target>,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub items: Vec<Item>,
    /// A Modrinth modpack under the items (its file list is `modpack.json`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modpack: Option<crate::modpack::Modpack>,
    /// Client folders where the launcher removes files the manifest does not list (usually `mods`)
    #[serde(default)]
    pub client_managed: Vec<String>,
    /// Where the publish folder is uploaded after publishing (none = local folder only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<crate::hosting::Storage>,
    /// Filled in from the project (distribution) while building, like `storage`; never saved
    #[serde(skip)]
    pub private_files: crate::work::PrivateFiles,
    /// Where "publish" writes the publish folder; relative to the project folder or absolute
    #[serde(default = "default_publish_dir")]
    pub publish_dir: String,
    /// The admin confirmed that a public IP in the server address may be published
    /// (the publish folder is public and git history keeps it)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_ip_address: bool,
    /// Do not put the server in the players' in-game multiplayer list (Core C-4 `serverList`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_server_list: bool,
    /// Game option keys merged into the players' options.txt (Core C-5)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_options: Vec<GameOption>,
    /// Memory the game should get (Core C-10); the launcher sets or warns about it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<GameMemory>,
    /// Server icon shown in the launcher (Core C-7)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<ImageSource>,
    /// Background slides shown in the launcher, in order (Core C-7)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub banners: Vec<ImageSource>,
    /// Seconds per slide (3–600); the launcher's default when unset
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_seconds: Option<u64>,
    /// "내 필수 모드" this server does without (Modrinth project ids, crate::essentials)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without_essentials: Vec<String>,
    /// Other names for commands, on every server that can have them (crate::preload)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command_aliases: Vec<CommandAlias>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandAlias {
    /// `집` (typed as `/집`)
    pub alias: String,
    /// `home`, `openpac-claims claim`: what it stands for, without the slash
    pub command: String,
}

/// A decoration image: a file in the project's `files/` (published with a hash) or a link to an
/// image elsewhere (published as a plain link; changing the image there changes it in launchers)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ImageSource {
    File { path: String },
    Link { url: String },
}

/// Memory for the game in MiB, as the client manifest has it (MANIFEST_V1 §6.7)
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GameMemory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_mb: Option<u32>,
}

impl GameMemory {
    fn validate(&self) -> Result<()> {
        let values = [self.minimum_mb, self.recommended_mb];
        if values.iter().all(Option::is_none) {
            return Err(invalid("게임 메모리: 최소나 권장 가운데 하나는 정해 주세요."));
        }
        if values.iter().flatten().any(|mb| !(1024..=65536).contains(mb)) {
            return Err(invalid("게임 메모리는 1GB에서 64GB 사이로 정해 주세요."));
        }
        if let (Some(min), Some(rec)) = (self.minimum_mb, self.recommended_mb)
            && min > rec
        {
            return Err(invalid("게임 메모리: 최소가 권장보다 많아요."));
        }
        Ok(())
    }
}

fn default_publish_dir() -> String {
    "publish".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Loader {
    #[serde(rename = "type")]
    pub kind: LoaderKind,
    pub version: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Quilt,
    Forge,
    Neoforge,
}

impl LoaderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Quilt => "quilt",
            Self::Forge => "forge",
            Self::Neoforge => "neoforge",
        }
    }
}

/// One `options.txt` key (Core C-5)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GameOption {
    pub key: String,
    pub value: String,
    /// Set on every sync; otherwise only when the player has no value yet
    #[serde(default)]
    pub enforce: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Address {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// Channel `targets[].id` (C-6); the engine binds an instance to it
    pub id: String,
    pub name: String,
    pub role: Role,
    pub software: Software,
    /// Folders where the engine removes files the manifest does not list (MANIFEST_V1 §4.3).
    /// Off by default: the engine's network template installs Geyser/Floodgate itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub managed: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// The only server of the project (channel `serverManifest`)
    Single,
    Proxy,
    Backend,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Software {
    pub name: SoftwareName,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
}

/// MANIFEST_V1 §5.4
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SoftwareName {
    Vanilla,
    Paper,
    Purpur,
    Velocity,
    Fabric,
    /// NeoForge and Forge servers: the manifest names only the `loader` (MANIFEST_V1 §5.1)
    #[serde(rename = "neoforge")]
    NeoForge,
    Forge,
}

impl SoftwareName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vanilla => "vanilla",
            Self::Paper => "paper",
            Self::Purpur => "purpur",
            Self::Velocity => "velocity",
            Self::Fabric => "fabric",
            Self::NeoForge => "neoforge",
            Self::Forge => "forge",
        }
    }
    /// The mod loader a mod server runs (`fabric`, `neoforge`, `forge`)
    pub fn mod_loader(self) -> Option<&'static str> {
        match self {
            Self::Fabric => Some("fabric"),
            Self::NeoForge => Some("neoforge"),
            Self::Forge => Some("forge"),
            _ => None,
        }
    }
    /// Loads Bukkit/Paper plugins from `plugins/`
    pub fn takes_paper_plugins(self) -> bool {
        matches!(self, Self::Paper | Self::Purpur)
    }
    /// Loads mods from `mods/`
    pub fn takes_mods(self) -> bool {
        self.mod_loader().is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Unique in the project (`modrinth:<projectId>`, `local:<path>` or `dot:<id>`)
    pub id: String,
    pub name: String,
    pub source: ItemSource,
    pub placements: Vec<Placement>,
    /// Classification notes for the admin ("environment unknown: check")
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// An own file that must not become public (a paid plugin): it goes to the work repository and
    /// only the Server Engine fetches it, with a token. Server side only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// Server settings (crate::configs): hash of the server's copy this edit was made from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "provider", rename_all = "lowercase")]
pub enum ItemSource {
    #[serde(rename_all = "camelCase")]
    Modrinth {
        project_id: String,
        slug: String,
        project_type: String,
        /// Modrinth license id, recorded when added (localization patches check it)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        license: Option<String>,
    },
    /// A file or folder under the project's `files/` folder
    #[serde(rename_all = "camelCase")]
    Local {
        path: String,
        /// Version a jar says it is ("내 파일 넣기"), shown to players as `meta.version`
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        /// Id a jar gives itself (`fabric:sodium`, `plugin:LuckPerms`): the same id under another
        /// file name is a new version of it (`origin.projectId`)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mod_id: Option<String>,
    },
    /// An official Dot mod or plugin (crate::dotmods)
    #[serde(rename_all = "camelCase")]
    Dot {
        mod_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        license: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// `client` or a target id
    pub target: String,
    /// Path in the game folder or the server folder (MANIFEST_V1 §2.4)
    pub path: String,
    #[serde(default, skip_serializing_if = "is_enforce")]
    pub sync: SyncPolicy,
    /// Optional group (client only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The chosen Modrinth file; `None` for local items
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<RemoteFile>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SyncPolicy {
    #[default]
    Enforce,
    Initial,
    /// Placed once per version; later changes on the server stay (MANIFEST_V1 §3.1)
    Update,
}

fn is_enforce(s: &SyncPolicy) -> bool {
    *s == SyncPolicy::Enforce
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFile {
    pub version_id: String,
    pub version_number: String,
    #[serde(default)]
    pub loaders: Vec<String>,
    pub url: String,
    pub filename: String,
    pub size: u64,
    pub sha512: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha1: String,
    /// Game versions this file says it supports. Empty in projects saved before the
    /// compatibility check: `compat.check` fills it from Modrinth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_versions: Vec<String>,
    /// `release`, `beta` or `alpha`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<FileDependency>,
}

/// One dependency of a Modrinth version (`required`, `optional`, `incompatible`, `embedded`)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileDependency {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// A dependency pinned to one version of its project
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
    pub kind: String,
}

/// What "new project" asks for
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProject {
    pub id: String,
    pub name: String,
    pub minecraft: String,
    #[serde(default)]
    pub loader: Option<Loader>,
    pub address: Address,
    #[serde(default)]
    pub bedrock: Option<Address>,
    pub layout: Layout,
}

/// Server shape of a new project
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Layout {
    /// One server
    Single { software: Software },
    /// A Velocity proxy and Paper backends (same shape as the engine's network template)
    #[serde(rename_all = "camelCase")]
    Network {
        proxy_version: String,
        backends: Vec<NewBackend>,
    },
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewBackend {
    pub id: String,
    pub name: String,
    pub software: Software,
}

impl Project {
    pub fn create(new: NewProject) -> Result<Self> {
        let targets = match new.layout {
            Layout::Single { software } => vec![Target {
                id: "server".into(),
                name: new.name.clone(),
                role: Role::Single,
                software,
                managed: Vec::new(),
            }],
            Layout::Network {
                proxy_version,
                backends,
            } => {
                let mut t = vec![Target {
                    id: "proxy".into(),
                    name: "프록시".into(),
                    role: Role::Proxy,
                    software: Software {
                        name: SoftwareName::Velocity,
                        version: proxy_version,
                        build: None,
                    },
                    managed: Vec::new(),
                }];
                t.extend(backends.into_iter().map(|b| Target {
                    id: b.id,
                    name: b.name,
                    role: Role::Backend,
                    software: b.software,
                    managed: Vec::new(),
                }));
                t
            }
        };
        let project = Project {
            format: PROJECT_FORMAT.into(),
            schema_version: PROJECT_SCHEMA,
            id: new.id,
            name: new.name,
            description: String::new(),
            version: "1".into(),
            minecraft: new.minecraft,
            loader: new.loader.clone(),
            address: new.address,
            bedrock: new.bedrock,
            channel: Channel {
                id: "stable".into(),
                name: "안정".into(),
            },
            targets,
            groups: Vec::new(),
            items: Vec::new(),
            modpack: None,
            client_managed: if new.loader.is_some() {
                vec!["mods".into()]
            } else {
                Vec::new()
            },
            publish_dir: default_publish_dir(),
            storage: None,
            private_files: Default::default(),
            allow_ip_address: false,
            no_server_list: false,
            game_options: Vec::new(),
            memory: None,
            without_essentials: Vec::new(),
            command_aliases: Vec::new(),
            icon: None,
            banners: Vec::new(),
            slide_seconds: None,
        };
        project.validate()?;
        Ok(project)
    }

    /// Structural rules the editor must keep (manifest rules are in `check`)
    pub fn validate(&self) -> Result<()> {
        if let Some(m) = &self.memory {
            m.validate()?;
        }
        if self.game_options.len() > 200 {
            return Err(invalid("at most 200 game options"));
        }
        for (n, o) in self.game_options.iter().enumerate() {
            let key_ok = (1..=128).contains(&o.key.len()) && o.key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
            if !key_ok || o.value.chars().count() > 1024 || o.value.chars().any(char::is_control) {
                return Err(invalid(&format!("game option {:?}: letters, digits, _ . - only in the key, one line value", o.key)));
            }
            if self.game_options[..n].iter().any(|x| x.key == o.key) {
                return Err(invalid(&format!("game option {:?} is listed twice", o.key)));
            }
        }
        for (n, a) in self.command_aliases.iter().enumerate() {
            let name_ok = (1..=32).contains(&a.alias.chars().count()) && !a.alias.chars().any(|c| c.is_whitespace() || c.is_control() || "/\\\"':$<>".contains(c));
            let command_ok = (1..=200).contains(&a.command.chars().count()) && !a.command.starts_with(['/', ' ']) && !a.command.chars().any(char::is_control);
            if !name_ok || !command_ok {
                return Err(invalid(format!("한글 명령어 \"{}\": 이름은 띄어쓰기·기호 없이 32자까지, 원래 명령어는 / 없이 적어요.", a.alias)));
            }
            if self.command_aliases[..n].iter().any(|x| x.alias == a.alias) {
                return Err(invalid(format!("한글 명령어 \"{}\"이(가) 두 번 있어요.", a.alias)));
            }
        }
        if self.format != PROJECT_FORMAT {
            return Err(invalid("not a Dot Publisher project"));
        }
        if self.schema_version > PROJECT_SCHEMA {
            return Err(invalid(
                "this project was saved by a newer Dot Publisher; update the program",
            ));
        }
        check_id(&self.id, "project id")?;
        check_id(&self.channel.id, "channel id")?;
        if self.name.trim().is_empty() || self.name.chars().count() > 100 {
            return Err(invalid("project name must be 1-100 characters"));
        }
        if self.version.is_empty() || self.version.chars().count() > 64 {
            return Err(invalid("version must be 1-64 characters"));
        }
        if self.minecraft.trim().is_empty() {
            return Err(invalid("game version is missing"));
        }
        if self.address.host.trim().is_empty() {
            return Err(invalid("server address is missing"));
        }
        if let Some(s) = &self.storage {
            s.validate()?;
        }
        if self.targets.is_empty() {
            return Err(invalid("a project needs at least one server"));
        }
        let single = self.targets.iter().filter(|t| t.role == Role::Single).count();
        let proxies = self.targets.iter().filter(|t| t.role == Role::Proxy).count();
        if single > 1 || (single == 1 && self.targets.len() > 1) {
            return Err(invalid("a single-server project has exactly one server"));
        }
        if proxies > 1 {
            return Err(invalid("a network has one proxy at most"));
        }
        let mut seen = std::collections::HashSet::new();
        for t in &self.targets {
            check_id(&t.id, "server id")?;
            if t.id == CLIENT {
                return Err(invalid("\"client\" cannot be a server id"));
            }
            if !seen.insert(t.id.as_str()) {
                return Err(invalid(format!("server id {} is used twice", t.id)));
            }
            if (t.role == Role::Proxy) != (t.software.name == SoftwareName::Velocity) {
                return Err(invalid(format!("{}: only the proxy runs Velocity", t.id)));
            }
        }
        let mut groups = std::collections::HashSet::new();
        for g in &self.groups {
            check_id(&g.id, "group id")?;
            if !groups.insert(g.id.as_str()) {
                return Err(invalid(format!("group {} is defined twice", g.id)));
            }
        }
        let mut items = std::collections::HashSet::new();
        for item in &self.items {
            if !items.insert(item.id.as_str()) {
                return Err(invalid(format!("item {} is added twice", item.id)));
            }
            for p in &item.placements {
                if p.target != CLIENT && !seen.contains(p.target.as_str()) {
                    return Err(invalid(format!("{}: unknown server {}", item.name, p.target)));
                }
                if let Some(g) = &p.group {
                    if p.target != CLIENT {
                        return Err(invalid(format!(
                            "{}: optional groups are for the client only",
                            item.name
                        )));
                    }
                    if !groups.contains(g.as_str()) {
                        return Err(invalid(format!("{}: unknown group {g}", item.name)));
                    }
                }
                if matches!(item.source, ItemSource::Modrinth { .. } | ItemSource::Dot { .. }) && p.file.is_none() {
                    return Err(invalid(format!("{}: no version chosen for {}", item.name, p.target)));
                }
            }
        }
        Ok(())
    }

    pub fn target(&self, id: &str) -> Option<&Target> {
        self.targets.iter().find(|t| t.id == id)
    }

    pub fn proxy(&self) -> Option<&Target> {
        self.targets.iter().find(|t| t.role == Role::Proxy)
    }
}

/// MANIFEST_V1 §2.2 identifier
pub fn check_id(id: &str, what: &str) -> Result<()> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} \"{id}\": use a-z, 0-9, . _ - (start with a letter or digit, 64 at most)"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn network() -> Project {
        Project::create(NewProject {
            id: "dot-network".into(),
            name: "도트 네트워크".into(),
            minecraft: "26.3".into(),
            loader: Some(Loader {
                kind: LoaderKind::Fabric,
                version: "0.20.1".into(),
            }),
            address: Address {
                host: "play.example.com".into(),
                port: None,
            },
            bedrock: None,
            layout: Layout::Network {
                proxy_version: "3.4.0".into(),
                backends: ["lobby", "life"]
                    .iter()
                    .map(|id| NewBackend {
                        id: (*id).into(),
                        name: (*id).into(),
                        software: Software {
                            name: SoftwareName::Paper,
                            version: "26.3".into(),
                            build: None,
                        },
                    })
                    .collect(),
            },
        })
        .unwrap()
    }

    #[test]
    fn creates_a_network_and_round_trips() {
        let p = network();
        assert_eq!(p.targets.len(), 3);
        assert_eq!(p.proxy().unwrap().software.name, SoftwareName::Velocity);
        let json = serde_json::to_string_pretty(&p).unwrap();
        let back: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn rejects_bad_structure() {
        let mut p = network();
        p.targets[1].id = "client".into();
        assert!(p.validate().is_err());
        let mut p = network();
        p.targets[2].id = "lobby".into();
        assert!(p.validate().is_err());
        let mut p = network();
        p.targets[1].software.name = SoftwareName::Velocity;
        assert!(p.validate().is_err());
        assert!(check_id("Dot", "id").is_err());
        assert!(check_id("-dot", "id").is_err());
        assert!(check_id("dot.net_1-a", "id").is_ok());
    }
}
