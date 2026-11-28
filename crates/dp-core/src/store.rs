//! Where projects live: `<data>/projects/<id>/` with `dot-project.json`, `files/` (the admin's
//! own files: configs, presets) and the default publish folder `publish/`.
//!
//! The data folder is the OS app-data folder, or `DP_DATA_DIR` (tests, portable use).

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{Error, Result, invalid, io};
use crate::project::{Project, check_id};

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
