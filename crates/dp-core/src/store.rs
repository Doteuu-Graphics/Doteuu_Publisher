//! Where things live:
//! - servers: `<data>/projects/<id>/` with `dot-project.json`, `files/` (the admin's own files:
//!   configs, presets), `translations/` and `notices.json`
//! - projects (D-P13): `<data>/distributions/<id>/` with `dot-distribution.json` and the default
//!   publish folder `publish/`
//!
//! The data folder is `DP_DATA_DIR` (tests), a portable copy's `data\` folder (a file named
//! `portable` next to the executable), or the OS app-data folder.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::dist::{DIST_FILE, Dist};
use crate::error::{Error, Result, invalid, io};
use crate::project::{Project, check_id};

/// Two requests at once must not write the same file, nor save over each other unseen
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub const PROJECT_FILE: &str = "dot-project.json";
pub const FILES_DIR: &str = "files";

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub minecraft: String,
    pub servers: usize,
    pub items: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DistSummary {
    pub id: String,
    pub name: String,
    /// `owner/repo` when it uploads to GitHub
    pub repository: Option<String>,
    pub servers: Vec<ProjectSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalEntry {
    /// Relative to `files/`, with `/`
    pub path: String,
    pub dir: bool,
    pub size: u64,
}

impl Store {
    pub fn detect() -> Result<Self> {
        if let Some(dir) = std::env::var_os("DP_DATA_DIR") {
            return Ok(Self::at(PathBuf::from(dir)));
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
            && dir.join("portable").is_file()
        {
            return Ok(Self::at(dir.join("data")));
        }
        let dirs = directories::ProjectDirs::from("com", "Doteuu", "Dot Publisher")
            .ok_or_else(|| invalid("no app data folder on this system"))?;
        Ok(Self::at(dirs.data_dir().to_path_buf()))
    }

    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn project_dir(&self, id: &str) -> Result<PathBuf> {
        check_id(id, "project id")?;
        Ok(self.root.join("projects").join(id))
    }

    pub fn list(&self) -> Vec<ProjectSummary> {
        let mut out: Vec<ProjectSummary> = std::fs::read_dir(self.root.join("projects"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| self.load(&e.file_name().to_string_lossy()).ok())
            .map(|p| ProjectSummary {
                id: p.id.clone(),
                name: p.name.clone(),
                minecraft: p.minecraft.clone(),
                servers: p.targets.len(),
                items: p.items.len(),
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn load(&self, id: &str) -> Result<Project> {
        let path = self.project_dir(id)?.join(PROJECT_FILE);
        let bytes = std::fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(format!("project {id}")),
            _ => Error::Io {
                what: "read",
                path: path.display().to_string(),
                source: e,
            },
        })?;
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let project: Project =
            serde_json::from_slice(bytes).map_err(|e| invalid(format!("{PROJECT_FILE} is damaged ({e})")))?;
        if project.id != id {
            return Err(invalid(format!(
                "{PROJECT_FILE} says id {} but is in folder {id}",
                project.id
            )));
        }
        project.validate()?;
        Ok(project)
    }

    pub fn create(&self, project: &Project) -> Result<()> {
        let dir = self.project_dir(&project.id)?;
        if dir.join(PROJECT_FILE).exists() {
            return Err(invalid(format!("project {} already exists", project.id)));
        }
        std::fs::create_dir_all(dir.join(FILES_DIR)).map_err(io("create folder", &dir))?;
        self.save(project)
    }

    pub fn save(&self, project: &Project) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        self.write(project)
    }

    /// Saves `after` if the server is still as `before`: `false` when something else changed it
    pub fn replace(&self, before: &Project, after: &Project) -> Result<bool> {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if self.load(&before.id)? != *before {
            return Ok(false);
        }
        self.write(after)?;
        Ok(true)
    }

    fn write(&self, project: &Project) -> Result<()> {
        project.validate()?;
        let dir = self.project_dir(&project.id)?;
        std::fs::create_dir_all(&dir).map_err(io("create folder", &dir))?;
        let path = dir.join(PROJECT_FILE);
        let tmp = dir.join(format!("{PROJECT_FILE}.tmp"));
        let mut bytes = serde_json::to_vec_pretty(project).expect("project serializes");
        bytes.push(b'\n');
        std::fs::write(&tmp, &bytes).map_err(io("write", &tmp))?;
        std::fs::rename(&tmp, &path).map_err(io("write", &path))
    }

    /// Moves a folder into `<root>/trash/<kind>/<id>-<time>` (kept; the admin empties the trash)
    pub(crate) fn to_trash(&self, dir: &Path, kind: &str, id: &str) -> Result<PathBuf> {
        let trash = self.root.join("trash").join(kind);
        std::fs::create_dir_all(&trash).map_err(io("create folder", &trash))?;
        let name = format!("{id}-{}", crate::time::now_rfc3339().replace(':', "-"));
        let target = (1..)
            .map(|n| trash.join(if n == 1 { name.clone() } else { format!("{name}-{n}") }))
            .find(|t| !t.exists())
            .expect("some name is free");
        std::fs::rename(dir, &target).map_err(io("move to trash", dir))?;
        Ok(target)
    }

    /// Moves a server (project) folder to the trash
    pub fn trash_project(&self, id: &str) -> Result<PathBuf> {
        let dir = self.project_dir(id)?;
        if !dir.join(PROJECT_FILE).exists() {
            return Err(Error::NotFound(format!("project {id}")));
        }
        self.to_trash(&dir, "servers", id)
    }

    /// Moves a project (distribution) folder to the trash
    pub fn trash_dist(&self, id: &str) -> Result<PathBuf> {
        let dir = self.dist_dir(id)?;
        if !dir.exists() {
            return Err(Error::NotFound(format!("distribution {id}")));
        }
        self.to_trash(&dir, "projects", id)
    }

    /// Copies a server (project) under a new id and name; its publish folder is not copied
    pub fn duplicate(&self, id: &str, new_id: &str, new_name: &str) -> Result<Project> {
        let mut project = self.load(id)?;
        let from = self.project_dir(id)?;
        let to = self.project_dir(new_id)?;
        if to.exists() {
            return Err(invalid(format!("project {new_id} already exists")));
        }
        let skip = from.join(&project.publish_dir);
        fn copy(from: &Path, to: &Path, skip: &Path) -> std::io::Result<()> {
            std::fs::create_dir_all(to)?;
            for e in std::fs::read_dir(from)? {
                let e = e?;
                let path = e.path();
                if path == skip || e.file_type()?.is_symlink() {
                    continue;
                }
                if e.file_type()?.is_dir() {
                    copy(&path, &to.join(e.file_name()), skip)?;
                } else {
                    std::fs::copy(&path, to.join(e.file_name()))?;
                }
            }
            Ok(())
        }
        copy(&from, &to, &skip).map_err(io("copy", &from))?;
        project.id = new_id.to_owned();
        project.name = new_name.to_owned();
        project.storage = None;
        if let Err(e) = self.save(&project) {
            let _ = std::fs::remove_dir_all(&to);
            return Err(e);
        }
        Ok(project)
    }

    pub fn dist_dir(&self, id: &str) -> Result<PathBuf> {
        check_id(id, "project id")?;
        Ok(self.root.join("distributions").join(id))
    }

    pub fn load_dist(&self, id: &str) -> Result<Dist> {
        let path = self.dist_dir(id)?.join(DIST_FILE);
        let bytes = std::fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(format!("project {id}")),
            _ => Error::Io {
                what: "read",
                path: path.display().to_string(),
                source: e,
            },
        })?;
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let dist: Dist = serde_json::from_slice(bytes).map_err(|e| invalid(format!("{DIST_FILE} is damaged ({e})")))?;
        if dist.id != id {
            return Err(invalid(format!("{DIST_FILE} says id {} but is in folder {id}", dist.id)));
        }
        dist.validate()?;
        Ok(dist)
    }

    pub fn save_dist(&self, dist: &Dist) -> Result<()> {
        dist.validate()?;
        // a server belongs to one project at most
        for other in self.dists() {
            if other.id != dist.id
                && let Some(s) = other.servers.iter().find(|s| dist.servers.contains(s))
            {
                return Err(invalid(format!("서버 {s}는 이미 {} 프로젝트에 있어요", other.name)));
            }
        }
        let dir = self.dist_dir(&dist.id)?;
        std::fs::create_dir_all(&dir).map_err(io("create folder", &dir))?;
        let path = dir.join(DIST_FILE);
        let tmp = dir.join(format!("{DIST_FILE}.tmp"));
        let mut bytes = serde_json::to_vec_pretty(dist).expect("project serializes");
        bytes.push(b'\n');
        std::fs::write(&tmp, &bytes).map_err(io("write", &tmp))?;
        std::fs::rename(&tmp, &path).map_err(io("write", &path))
    }

    pub fn create_dist(&self, dist: &Dist) -> Result<()> {
        if self.dist_dir(&dist.id)?.join(DIST_FILE).exists() {
            return Err(invalid(format!("프로젝트 {}가 이미 있어요", dist.id)));
        }
        self.save_dist(dist)
    }

    /// Every project that loads
    pub fn dists(&self) -> Vec<Dist> {
        let mut out: Vec<Dist> = std::fs::read_dir(self.root.join("distributions"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| self.load_dist(&e.file_name().to_string_lossy()).ok())
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn list_dists(&self) -> Vec<DistSummary> {
        let servers = self.list();
        self.dists()
            .into_iter()
            .map(|d| DistSummary {
                repository: d.storage.as_ref().map(|s| match s {
                    crate::hosting::Storage::GitHub { owner, repo, .. } => format!("{owner}/{repo}"),
                }),
                servers: d
                    .servers
                    .iter()
                    .filter_map(|id| servers.iter().find(|s| &s.id == id).cloned())
                    .collect(),
                id: d.id,
                name: d.name,
            })
            .collect()
    }

    /// The project a server belongs to
    pub fn dist_of(&self, server: &str) -> Option<Dist> {
        self.dists().into_iter().find(|d| d.servers.iter().any(|s| s == server))
    }

    pub fn dist_publish_dir(&self, dist: &Dist) -> Result<PathBuf> {
        let p = PathBuf::from(&dist.publish_dir);
        Ok(if p.is_absolute() { p } else { self.dist_dir(&dist.id)?.join(p) })
    }

    /// Servers made before projects existed (D-P13) each become a project of their own, keeping
    /// their GitHub repository and publish folder, so nothing already published moves.
    pub fn migrate(&self) -> Result<Vec<String>> {
        let mut made = Vec::new();
        let owned: Vec<String> = self.dists().into_iter().flat_map(|d| d.servers).collect();
        for summary in self.list() {
            if owned.contains(&summary.id) {
                continue;
            }
            let mut server = self.load(&summary.id)?;
            let dir = self.project_dir(&server.id)?;
            let mut id = server.id.clone();
            let mut n = 2;
            while self.dist_dir(&id)?.join(DIST_FILE).exists() {
                let tail = format!("-{n}");
                id = format!("{}{tail}", &server.id[..server.id.len().min(64 - tail.len())]);
                n += 1;
            }
            let mut dist = Dist::new(&id, &server.name)?;
            dist.servers = vec![server.id.clone()];
            dist.storage = server.storage.take();
            dist.publish_dir = crate::export::publish_dir(&server, &dir).display().to_string();
            self.create_dist(&dist)?;
            self.save(&server)?;
            made.push(dist.id);
        }
        Ok(made)
    }

    /// Files and folders under the project's `files/`
    pub fn local_entries(&self, id: &str) -> Result<Vec<LocalEntry>> {
        let base = self.project_dir(id)?.join(FILES_DIR);
        let mut out = Vec::new();
        walk(&base, &base, &mut out);
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }
}

fn walk(base: &Path, dir: &Path, out: &mut Vec<LocalEntry>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        if out.len() >= 5000 {
            return;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = path
            .strip_prefix(base)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        out.push(LocalEntry {
            path: rel,
            dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
        });
        if meta.is_dir() {
            walk(base, &path, out);
        }
    }
}
