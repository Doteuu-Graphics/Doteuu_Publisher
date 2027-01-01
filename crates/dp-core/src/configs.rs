//! Server settings (Core HOSTING.md H-008): the Server Engine sends the settings files that mods
//! and plugins made on the server to the private work repository; here the admin reads and edits
//! them. An edited file becomes a private own file of the server with `sync: update`, so the next
//! publish carries it back and the engine puts it in place once.
//!
//! ```text
//! configs/<server>/<target>/index.json    in the work repository, written by the engine only
//! configs/<server>/<target>/files/<path>
//! files/configs/<target>/<path>           the edited copy, in the server's own files
//! ```
//! Earlier versions are the work repository's git history: of the server's copies and of the edits.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::check::{check_path, server_reserved};
use crate::dist::WorkRepo;
use crate::error::{Error, Result, invalid, io};
use crate::github::GitHub;
use crate::project::{Item, ItemSource, Placement, Project, Role, SyncPolicy, Target};
use crate::store::{FILES_DIR, Store};
use crate::work::sha;

const FORMAT: &str = "dot.server-configs";
const VERSION: u32 = 1;
/// Folder under `files/` that holds the edited copies, and the folder in the work repository
pub const DIR: &str = "configs";
/// Folder name of a server that is not a network
const SINGLE: &str = "server";
/// The engine edits and sends files up to this size
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    format: String,
    schema_version: u32,
    sent_at: String,
    files: Vec<IndexFile>,
    #[serde(default)]
    left: Vec<Left>,
}

#[derive(Debug, Clone, Deserialize)]
struct IndexFile {
    path: String,
    size: u64,
    sha256: String,
}

/// A file the engine did not send, and why (`secret`, `engine`, `encoding`, `large`)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Left {
    pub path: String,
    pub reason: String,
}

/// Where an edited file stands against the copy the server sent last
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Only on the server
    Server,
    /// Edited here; the server still has what the edit started from
    Edited,
    /// The server has the edited content
    Applied,
    /// The server's copy changed after the edit was made
    Changed,
    /// The server did not send this file
    Missing,
    /// Carried by another own file of the project: edited there
    Elsewhere,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub path: String,
    pub size: u64,
    /// What the server sent
    pub server: Option<String>,
    /// The edited copy
    pub own: Option<String>,
    pub item_id: Option<String>,
    pub state: State,
    /// The modpack has this file: without the edit its original comes back
    pub pack: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    /// Commit the copies are read from
    pub at: Option<String>,
    pub sent_at: Option<String>,
    pub rows: Vec<Row>,
    pub left: Vec<Left>,
}

/// Text for the editor: line endings as `\n`, put back when saved
#[derive(Debug, Clone, Serialize)]
pub struct Text {
    pub text: String,
    pub crlf: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Who {
    Server,
    Own,
}

#[derive(Debug, Clone, Serialize)]
pub struct Version {
    pub who: Who,
    pub commit: String,
    pub at: String,
}

/// One server program of a project, with the names its settings go under
pub struct Place<'a> {
    pub project: &'a Project,
    pub target: &'a Target,
    /// Project (distribution) the server belongs to
    pub dist: &'a str,
}

fn to_text(bytes: Vec<u8>) -> Result<Text> {
    let text = String::from_utf8(bytes).map_err(|_| invalid("UTF-8 글자 파일이 아니라서 열 수 없어요"))?;
    let crlf = text.matches("\r\n").count() * 2 > text.matches('\n').count();
    Ok(Text { text: text.replace("\r\n", "\n"), crlf })
}

/// A syntax mistake that would make the server ignore or reset the file
pub fn check_syntax(path: &str, text: &str) -> Option<Problem> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "yml" | "yaml" => saphyr_parser::Parser::new_from_str(text)
            .find_map(std::result::Result::err)
            .map(|e| Problem { line: e.marker().line().max(1), message: e.info().to_owned() }),
        "json" | "mcmeta" => serde_json::from_str::<serde_json::Value>(text)
            .err()
            .map(|e| Problem { line: e.line().max(1), message: e.to_string() }),
        "toml" => toml::from_str::<toml::Table>(text).err().map(|e| Problem {
            line: e.span().and_then(|s| text.get(..s.start)).map_or(1, |before| before.matches('\n').count() + 1),
            message: e.message().trim().to_owned(),
        }),
        _ => None,
    }
}

impl Place<'_> {
    fn name(&self) -> &str {
        if self.target.role == Role::Single { SINGLE } else { &self.target.id }
    }
    /// `configs/<server>/<target>` in the work repository
    fn remote(&self) -> String {
        format!("{DIR}/{}/{}", self.project.id, self.name())
    }
    /// The edited copy, under the server's `files/`
    fn own(&self, path: &str) -> String {
        format!("{DIR}/{}/{path}", self.name())
    }
    fn own_file(&self, store: &Store, path: &str) -> Result<PathBuf> {
        Ok(store.project_dir(&self.project.id)?.join(FILES_DIR).join(self.own(path)))
    }

    fn index(&self, gh: &GitHub, w: &WorkRepo, commit: &str) -> Result<Option<Index>> {
        let Some(bytes) = gh.file(&w.owner, &w.repo, commit, &format!("{}/index.json", self.remote()))? else { return Ok(None) };
        let bad = || invalid("서버 엔진이 보낸 설정 목록을 읽지 못했어요");
        let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| bad())?;
        if v["format"] != FORMAT {
            return Err(bad());
        }
        if v["schemaVersion"].as_u64().is_some_and(|n| n > VERSION.into()) {
            return Err(invalid("더 새 서버 엔진이 보낸 설정이에요. 퍼블리셔를 업데이트하세요."));
        }
        let mut index: Index = serde_json::from_value(v).map_err(|_| bad())?;
        debug_assert_eq!((index.format.as_str(), index.schema_version), (FORMAT, VERSION));
        index.files.retain(|f| check_path(&f.path).is_ok());
        Ok(Some(index))
    }

    /// The server's files next to the edited ones
    pub fn list(&self, gh: &GitHub, w: &WorkRepo, store: &Store) -> Result<List> {
        let at = gh.head(&w.owner, &w.repo, &w.branch)?;
        let index = match &at {
            Some(c) => self.index(gh, w, c)?,
            None => None,
        };
        let mut rows: BTreeMap<String, Row> = BTreeMap::new();
        for f in index.iter().flat_map(|i| &i.files) {
            rows.insert(
                f.path.clone(),
                Row { path: f.path.clone(), size: f.size, server: Some(f.sha256.clone()), own: None, item_id: None, state: State::Server, pack: false },
            );
        }
        let prefix = self.own("");
        for item in &self.project.items {
            let ItemSource::Local { path: source, .. } = &item.source else { continue };
            for p in item.placements.iter().filter(|p| p.target == self.target.id) {
                if !source.starts_with(&prefix) {
                    // another own file or folder that lands on the same path
                    let inside = format!("{}/", p.path);
                    for r in rows.values_mut().filter(|r| r.path == p.path || r.path.starts_with(&inside)) {
                        r.state = State::Elsewhere;
                    }
                    continue;
                }
                let file = self.own_file(store, &p.path)?;
                let bytes = std::fs::read(&file).map_err(io("read", &file))?;
                let own = sha(&bytes);
                let row = rows.entry(p.path.clone()).or_insert_with(|| Row {
                    path: p.path.clone(),
                    size: bytes.len() as u64,
                    server: None,
                    own: None,
                    item_id: None,
                    state: State::Missing,
                    pack: false,
                });
                row.state = match &row.server {
                    None => State::Missing,
                    Some(s) if *s == own => State::Applied,
                    Some(s) if item.based_on.as_ref() == Some(s) => State::Edited,
                    Some(_) => State::Changed,
                };
                row.own = Some(own);
                row.item_id = Some(item.id.clone());
            }
        }
        if let Some(l) = crate::modpack::listing(self.project, &store.project_dir(&self.project.id)?) {
            for f in &l.files {
                if let Some(r) = rows.get_mut(&f.path) {
                    r.pack = true;
                }
            }
        }
        Ok(List {
            at,
            sent_at: index.as_ref().map(|i| i.sent_at.clone()),
            rows: rows.into_values().collect(),
            left: index.map(|i| i.left).unwrap_or_default(),
        })
    }

    /// The server's copy at commit `at`; its content must be what the list says
    pub fn server_text(&self, gh: &GitHub, w: &WorkRepo, at: &str, path: &str, sha256: &str) -> Result<Text> {
        let bytes = self.at(gh, w, at, path, Who::Server)?;
        if sha(&bytes) != sha256 {
            return Err(invalid("받은 설정 파일이 목록과 달라요. 다시 불러오세요."));
        }
        to_text(bytes)
    }

    pub fn own_text(&self, store: &Store, path: &str) -> Result<Text> {
        check_path(path).map_err(invalid)?;
        let file = self.own_file(store, path)?;
        to_text(std::fs::read(&file).map_err(io("read", &file))?)
    }

    fn repo_path(&self, path: &str, who: Who) -> Result<String> {
        check_path(path).map_err(invalid)?;
        Ok(match who {
            Who::Server => format!("{}/files/{path}", self.remote()),
            Who::Own => crate::work::saved_path(self.dist, &self.project.id, &format!("{FILES_DIR}/{}", self.own(path))),
        })
    }

    fn at(&self, gh: &GitHub, w: &WorkRepo, commit: &str, path: &str, who: Who) -> Result<Vec<u8>> {
        gh.file(&w.owner, &w.repo, commit, &self.repo_path(path, who)?)?
            .ok_or_else(|| Error::NotFound(path.to_owned()))
    }

    pub fn version(&self, gh: &GitHub, w: &WorkRepo, commit: &str, path: &str, who: Who) -> Result<Text> {
        to_text(self.at(gh, w, commit, path, who)?)
    }

    /// Earlier contents, newest first
    pub fn history(&self, gh: &GitHub, w: &WorkRepo, path: &str) -> Result<Vec<Version>> {
        let mut out = Vec::new();
        for who in [Who::Server, Who::Own] {
            let list = gh.commits(&w.owner, &w.repo, &w.branch, &self.repo_path(path, who)?)?;
            out.extend(list.into_iter().map(|(commit, at)| Version { who, commit, at }));
        }
        out.sort_by(|a, b| b.at.cmp(&a.at));
        Ok(out)
    }

    /// Keeps `text` as the edited copy. `server`: hash of the server's copy the admin had on the
    /// screen. Returns the changed project, not saved yet.
    pub fn save(&self, store: &Store, path: &str, text: &Text, server: Option<String>) -> Result<Project> {
        check_path(path).map_err(invalid)?;
        if let Some(why) = server_reserved(path, self.target.software.name) {
            return Err(invalid(format!("{path}: {why}")));
        }
        let plain = text.text.replace("\r\n", "\n");
        let bytes = if text.crlf { plain.replace('\n', "\r\n") } else { plain }.into_bytes();
        if bytes.len() > MAX_BYTES {
            return Err(invalid("1MB보다 작은 설정 파일만 고칠 수 있어요"));
        }
        let own = self.own(path);
        check_path(&own).map_err(invalid)?;
        let id = format!("local:{own}");
        let mut project = self.project.clone();
        let taken = |i: &&Item| {
            i.id != id
                && i.placements.iter().any(|p| {
                    p.target == self.target.id && crate::check::overlap(&[p.path.as_str(), path]).is_some()
                })
        };
        if let Some(other) = project.items.iter().find(taken) {
            return Err(invalid(format!("파일 탭의 \"{}\"가 이미 이 자리에 놓여요. 거기서 고치거나 먼저 빼세요.", other.name)));
        }
        let file = self.own_file(store, path)?;
        let parent = file.parent().expect("inside files/");
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
        std::fs::write(&file, bytes).map_err(io("write", &file))?;
        match project.items.iter_mut().find(|i| i.id == id) {
            Some(i) => i.based_on = server.or(i.based_on.take()),
            None => project.items.push(Item {
                id,
                name: path.split_once('/').map_or(path, |(_, rest)| rest).to_owned(),
                source: ItemSource::Local { path: own, version: None, mod_id: None },
                placements: vec![Placement {
                    target: self.target.id.clone(),
                    path: path.to_owned(),
                    sync: SyncPolicy::Update,
                    group: None,
                    file: None,
                }],
                notes: Vec::new(),
                private: true,
                based_on: server,
            }),
        }
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_and_line_endings() {
        assert_eq!(check_syntax("a.yml", "a: 1\nb: [1,\n").map(|p| p.line > 1), Some(true));
        assert_eq!(check_syntax("a.json", "{\n  \"a\": 1,\n}").map(|p| p.line), Some(3));
        assert_eq!(check_syntax("a.toml", "a = 1\nb = \n").map(|p| p.line), Some(2));
        for (path, text) in [("a.yml", "a: 1\n"), ("a.json", "{}"), ("a.toml", "a = 1\n"), ("a.json5", "{ a: 1, }"), ("a.txt", "}{")] {
            assert_eq!(check_syntax(path, text), None, "{path}");
        }
        let t = to_text(b"a\r\nb\r\n".to_vec()).unwrap();
        assert_eq!((t.text.as_str(), t.crlf), ("a\nb\n", true));
        assert!(!to_text(b"a\nb\n".to_vec()).unwrap().crlf);
        assert!(to_text(vec![0xff]).is_err());
    }
}
