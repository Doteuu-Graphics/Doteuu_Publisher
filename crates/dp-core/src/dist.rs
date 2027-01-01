//! A project as the admin sees it (D-P13): one `distribution.json` for one launcher, holding
//! several servers. Stored as `<data>/distributions/<id>/dot-distribution.json`.
//!
//! Naming: the screen says "프로젝트" for this and "서버" for a [`crate::project::Project`]
//! (one launcher server entry with its mods, files and server targets).

use serde::{Deserialize, Serialize};

use crate::error::{Result, invalid};
use crate::hosting::Storage;
use crate::project::check_id;

pub const DIST_FORMAT: &str = "dot.publisher-distribution";
/// 2: has a work repository (crate::work). An older Publisher would publish its private files.
pub const DIST_SCHEMA: u32 = 2;
pub const DIST_FILE: &str = "dot-distribution.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Dist {
    pub format: String,
    pub schema_version: u32,
    /// `distribution.json` `id`
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Server ids in launcher order. A server belongs to one project at most.
    #[serde(default)]
    pub servers: Vec<String>,
    /// Where the publish folder is uploaded (none = local folder only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<Storage>,
    /// Private repository that keeps the whole project between PCs (crate::work)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<WorkRepo>,
    /// Release file ids of private files while publishing (`work::PrivateFiles`); never saved
    #[serde(skip)]
    pub private_ids: std::collections::HashMap<String, u64>,
    /// Publish folder; relative to the project folder or absolute
    #[serde(default = "default_publish_dir")]
    pub publish_dir: String,
}

fn default_publish_dir() -> String {
    "publish".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkRepo {
    pub owner: String,
    pub repo: String,
    #[serde(default = "main_branch")]
    pub branch: String,
}

fn main_branch() -> String {
    "main".into()
}

impl Dist {
    pub fn new(id: &str, name: &str) -> Result<Self> {
        let d = Self {
            format: DIST_FORMAT.into(),
            schema_version: 1,
            id: id.trim().into(),
            name: name.trim().into(),
            description: String::new(),
            servers: vec![],
            storage: None,
            work: None,
            private_ids: Default::default(),
            publish_dir: default_publish_dir(),
        };
        d.validate()?;
        Ok(d)
    }

    pub fn validate(&self) -> Result<()> {
        if self.format != DIST_FORMAT {
            return Err(invalid(format!("not a project file ({})", self.format)));
        }
        if self.schema_version > DIST_SCHEMA {
            return Err(invalid("이 프로젝트는 더 새 퍼블리셔에서 만들었어요"));
        }
        check_id(&self.id, "project id")?;
        if self.name.trim().is_empty() || self.name.chars().count() > 100 {
            return Err(invalid("프로젝트 이름은 1~100자예요"));
        }
        for (i, s) in self.servers.iter().enumerate() {
            check_id(s, "server id")?;
            if self.servers[..i].contains(s) {
                return Err(invalid(format!("server {s} is listed twice")));
            }
        }
        if let Some(s) = &self.storage {
            s.validate()?;
        }
        if let Some(w) = &self.work {
            crate::github::check_name(&w.owner, "owner")?;
            crate::github::check_name(&w.repo, "repository")?;
            crate::github::check_name(&w.branch, "branch")?;
        }
        if self.publish_dir.trim().is_empty() {
            return Err(invalid("배포 폴더를 적어 주세요"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates() {
        let mut d = Dist::new("dot", "도트").unwrap();
        d.servers = vec!["a".into(), "b".into()];
        assert!(d.validate().is_ok());
        d.servers.push("a".into());
        assert!(d.validate().is_err());
        assert!(Dist::new("../x", "x").is_err());
        assert!(Dist::new("ok", " ").is_err());
    }
}
