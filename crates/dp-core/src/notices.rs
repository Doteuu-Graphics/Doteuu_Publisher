//! Launcher notices per server (MANIFEST_V1 §7.5, Core C-8).
//!
//! Kept in the server folder as `notices.json` (the Publisher's own shape: bodies inline as
//! Markdown). Publishing writes the public shape into the publish folder:
//!
//! ```text
//! <publish>/notices/<server>/notices.json   "format": "dot.notices"
//! <publish>/notices/<server>/<id>.md        one body per notice
//! <publish>/notices/<server>/img-<sha>.<ext> thumbnails from the server's files/
//! ```
//! Notices are not pinned by hash, so changing one only rewrites these files (and adds the
//! `notices` address to `distribution.json` the first time).

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::error::{Result, invalid, io};
use crate::project::{ImageSource, Project, check_id};
use crate::store::FILES_DIR;
use crate::time::now_rfc3339;

pub const NOTICES_FILE: &str = "notices.json";
/// Folder in the publish folder (and the repository)
pub const NOTICES_DIR: &str = "notices";
const MAX_BODY: usize = 512 * 1024;
const MAX_IMAGE: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Notices {
    #[serde(default)]
    pub items: Vec<Notice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// Empty when saving a new notice: one is made up
    #[serde(default)]
    pub id: String,
    pub title: String,
    /// RFC 3339; empty when saving a new notice: now
    #[serde(default)]
    pub published_at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// Card thumbnail (C-8)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageSource>,
    #[serde(default)]
    pub pinned: bool,
    /// Markdown
    #[serde(default)]
    pub body: String,
}

pub fn load(server_dir: &Path) -> Result<Notices> {
    let path = server_dir.join(NOTICES_FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes))
            .map_err(|e| invalid(format!("{NOTICES_FILE} is damaged ({e})"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Notices::default()),
        Err(e) => Err(io("read", &path)(e)),
    }
}

fn save(server_dir: &Path, notices: &Notices) -> Result<()> {
    std::fs::create_dir_all(server_dir).map_err(io("create folder", server_dir))?;
    let path = server_dir.join(NOTICES_FILE);
    let tmp = server_dir.join(format!("{NOTICES_FILE}.tmp"));
    let mut bytes = serde_json::to_vec_pretty(notices).expect("notices serialize");
    bytes.push(b'\n');
    std::fs::write(&tmp, &bytes).map_err(io("write", &tmp))?;
    std::fs::rename(&tmp, &path).map_err(io("write", &path))
}

fn validate(n: &Notice, server_dir: &Path) -> Result<()> {
    check_id(&n.id, "notice id")?;
    let title = n.title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return Err(invalid("제목은 1~100자예요"));
    }
    if n.summary.chars().count() > 300 {
        return Err(invalid("요약은 300자까지예요"));
    }
    if n.body.len() > MAX_BODY {
        return Err(invalid("본문이 너무 길어요 (512KB까지)"));
    }
    if crate::time::rfc3339_ok(&n.published_at).is_none() {
        return Err(invalid("게시 시각은 2026-11-29T12:00:00+09:00 모양이어야 해요"));
    }
    match &n.image {
        Some(ImageSource::Link { url }) if !url.starts_with("https://") => {
            Err(invalid("썸네일 링크는 https:// 주소만 써요"))
        }
        Some(ImageSource::File { path }) => {
            crate::check::check_path(path).map_err(invalid)?;
            let f = server_dir.join(FILES_DIR).join(path);
            let meta = std::fs::metadata(&f).map_err(|_| invalid(format!("files/{path}가 없어요")))?;
            if meta.len() > MAX_IMAGE {
                return Err(invalid("썸네일은 8MB까지예요"));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn new_id(taken: &[Notice]) -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = format!("n{secs}");
    let mut id = base.clone();
    let mut n = 2;
    while taken.iter().any(|x| x.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Adds a notice or replaces the one with the same id. Returns the list and the saved notice.
pub fn upsert(server_dir: &Path, mut notice: Notice) -> Result<(Notices, Notice)> {
    let mut list = load(server_dir)?;
    if notice.id.is_empty() {
        notice.id = new_id(&list.items);
    }
    if notice.published_at.trim().is_empty() {
        notice.published_at = now_rfc3339();
    }
    notice.title = notice.title.trim().to_owned();
    notice.summary = notice.summary.trim().to_owned();
    validate(&notice, server_dir)?;
    match list.items.iter_mut().find(|x| x.id == notice.id) {
        Some(old) => *old = notice.clone(),
        None => list.items.push(notice.clone()),
    }
    save(server_dir, &list)?;
    Ok((list, notice))
}

pub fn remove(server_dir: &Path, id: &str) -> Result<Notices> {
    let mut list = load(server_dir)?;
    let before = list.items.len();
    list.items.retain(|n| n.id != id);
    if list.items.len() == before {
        return Err(crate::Error::NotFound(format!("notice {id}")));
    }
    save(server_dir, &list)?;
    Ok(list)
}

/// What [`export`] wrote
pub struct Exported {
    /// `servers[].notices.url` for `distribution.json`; `None` = this server has no notices
    pub url: Option<String>,
    /// Files written, relative to the publish folder with `/`
    pub files: Vec<String>,
}

/// Writes one server's notices into the publish folder in the public shape
pub fn export(server: &Project, server_dir: &Path, out: &Path) -> Result<Exported> {
    let list = load(server_dir)?;
    let rel_dir = format!("{NOTICES_DIR}/{}", server.id);
    let dir = out.join(NOTICES_DIR).join(&server.id);
    // start clean so removed notices do not linger in the local folder
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(io("remove folder", &dir))?;
    }
    if list.items.is_empty() {
        return Ok(Exported { url: None, files: vec![] });
    }
    std::fs::create_dir_all(&dir).map_err(io("create folder", &dir))?;
    let mut files = Vec::new();
    let mut items = Vec::new();
    for n in &list.items {
        let body = format!("{}.md", n.id);
        std::fs::write(dir.join(&body), n.body.as_bytes()).map_err(io("write", &dir.join(&body)))?;
        files.push(format!("{rel_dir}/{body}"));
        let mut item = json!({ "id": n.id, "title": n.title, "publishedAt": n.published_at, "body": body });
        if !n.summary.is_empty() {
            item["summary"] = json!(n.summary);
        }
        if n.pinned {
            item["pinned"] = json!(true);
        }
        match &n.image {
            Some(ImageSource::Link { url }) => item["image"] = json!(url),
            Some(ImageSource::File { path }) => {
                let src = server_dir.join(FILES_DIR).join(path);
                let bytes = std::fs::read(&src).map_err(io("read", &src))?;
                let ext = Path::new(path)
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .filter(|e| ["png", "jpg", "jpeg", "webp"].contains(&e.as_str()))
                    .unwrap_or_else(|| "png".into());
                let name = format!("img-{}.{ext}", &hex::encode(Sha256::digest(&bytes))[..16]);
                std::fs::write(dir.join(&name), &bytes).map_err(io("write", &dir.join(&name)))?;
                if !files.contains(&format!("{rel_dir}/{name}")) {
                    files.push(format!("{rel_dir}/{name}"));
                }
                item["image"] = json!(name);
            }
            None => {}
        }
        items.push(item);
    }
    let index = json!({ "format": "dot.notices", "schemaVersion": 1, "items": items });
    let mut bytes = serde_json::to_vec_pretty(&index).expect("json");
    bytes.push(b'\n');
    std::fs::write(dir.join(NOTICES_FILE), bytes).map_err(io("write", &dir.join(NOTICES_FILE)))?;
    files.push(format!("{rel_dir}/{NOTICES_FILE}"));
    Ok(Exported {
        url: Some(format!("{rel_dir}/{NOTICES_FILE}")),
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(title: &str) -> Notice {
        Notice {
            id: String::new(),
            title: title.into(),
            published_at: String::new(),
            summary: String::new(),
            image: None,
            pinned: false,
            body: "# 안녕\n\n본문".into(),
        }
    }

    #[test]
    fn crud_and_export() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("srv");
        std::fs::create_dir_all(dir.join(FILES_DIR)).unwrap();
        std::fs::write(dir.join("files/thumb.png"), b"png-bytes").unwrap();

        let (_, a) = upsert(&dir, notice("첫 공지")).unwrap();
        assert!(a.id.starts_with('n') && !a.published_at.is_empty());
        let mut b = notice("둘째");
        b.image = Some(ImageSource::File { path: "thumb.png".into() });
        b.pinned = true;
        let (list, b) = upsert(&dir, b).unwrap();
        assert_eq!(list.items.len(), 2);
        assert_ne!(a.id, b.id);

        let mut edited = a.clone();
        edited.title = "고친 공지".into();
        let (list, _) = upsert(&dir, edited).unwrap();
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.items[0].title, "고친 공지");

        let mut bad = notice("x");
        bad.image = Some(ImageSource::Link { url: "http://x.example/a.png".into() });
        assert!(upsert(&dir, bad).is_err());
        assert!(upsert(&dir, notice(" ")).is_err());

        let server: Project = crate::classify::tests::network();
        let out = tmp.path().join("publish");
        let ex = export(&server, &dir, &out).unwrap();
        let url = ex.url.unwrap();
        let index: serde_json::Value = serde_json::from_slice(&std::fs::read(out.join(&url)).unwrap()).unwrap();
        assert_eq!(index["format"], "dot.notices");
        assert_eq!(index["items"].as_array().unwrap().len(), 2);
        let thumb = index["items"][1]["image"].as_str().unwrap();
        assert!(thumb.starts_with("img-") && thumb.ends_with(".png"));
        assert_eq!(index["items"][1]["pinned"], true);
        assert!(ex.files.iter().any(|f| f.ends_with(&format!("{}.md", a.id))));

        remove(&dir, &a.id).unwrap();
        remove(&dir, &b.id).unwrap();
        assert!(remove(&dir, &b.id).is_err());
        let ex = export(&server, &dir, &out).unwrap();
        assert!(ex.url.is_none());
        assert!(!out.join("notices").join(&server.id).exists());
    }
}
