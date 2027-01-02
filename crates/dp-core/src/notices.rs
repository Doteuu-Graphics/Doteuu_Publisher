//! Launcher notices per server (MANIFEST_V1 §7.5, Core C-8).
//!
//! Kept in the server folder as `notices.json` (the Publisher's own shape: bodies inline as
//! Markdown). Publishing writes the public shape into the publish folder:
//!
//! ```text
//! <publish>/notices/<server>/notices.json   "format": "dot.notices"
//! <publish>/notices/<server>/<id>.md        one body per notice
//! <publish>/notices/<server>/img-<sha>.<ext> thumbnails and body pictures from the server's files/
//! ```
//! Notices are not pinned by hash, so changing one only rewrites these files (and adds the
//! `notices` address to `distribution.json` the first time).

use std::ops::Range;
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
    for (_, path) in body_files(&n.body) {
        check_file(server_dir, path, "본문 그림")?;
    }
    match &n.image {
        Some(ImageSource::Link { url }) if !url.starts_with("https://") => {
            Err(invalid("썸네일 링크는 https:// 주소만 써요"))
        }
        Some(ImageSource::File { path }) => check_file(server_dir, path, "썸네일"),
        _ => Ok(()),
    }
}

fn check_file(server_dir: &Path, path: &str, what: &str) -> Result<()> {
    crate::check::check_path(path).map_err(invalid)?;
    let f = server_dir.join(FILES_DIR).join(path);
    let meta = std::fs::metadata(&f).map_err(|_| invalid(format!("{what}: files/{path}가 없어요")))?;
    if meta.len() > MAX_IMAGE {
        return Err(invalid(format!("{what}: {path}가 너무 커요 (8MB까지)")));
    }
    Ok(())
}

/// Pictures in a Markdown body that come from the server's `files/`: `![words](launcher/a.png)`.
/// Returns where each path stands in the body. Links (`https://…`) and code stay as written.
fn body_files(body: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    let (mut at, mut fence) = (0, None::<&str>);
    for line in body.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let bare = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| bare.starts_with(m));
        match (fence, mark) {
            (Some(open), Some(m)) if open == m => fence = None,
            (None, Some(m)) => fence = Some(m),
            _ => {}
        }
        if fence.is_some() || mark.is_some() {
            continue;
        }
        let mut pos = 0;
        while let Some(i) = line[pos..].find("![").map(|i| pos + i) {
            pos = i + 2;
            // an even number of ` before it: not inside code
            if line[..i].matches('`').count() % 2 == 1 {
                continue;
            }
            let Some(open) = line[pos..].find("](").map(|n| pos + n + 2) else { break };
            let Some(close) = line[open..].find(')').map(|n| open + n) else { break };
            pos = close;
            // `![words](path "title")`
            let path = line[open..close].split(" \"").next().unwrap_or_default().trim();
            if path.is_empty() || path.contains(':') {
                continue;
            }
            let from = start + open + line[open..close].find(path).unwrap_or(0);
            found.push((from..from + path.len(), path));
        }
    }
    found
}

/// Copies a picture from `files/` next to the notices, named by its content
fn put_image(server_dir: &Path, path: &str, dir: &Path) -> Result<String> {
    let src = server_dir.join(FILES_DIR).join(path);
    let bytes = std::fs::read(&src).map_err(io("read", &src))?;
    let ext = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .filter(|e| ["png", "jpg", "jpeg", "webp", "gif"].contains(&e.as_str()))
        .unwrap_or_else(|| "png".into());
    let name = format!("img-{}.{ext}", &hex::encode(Sha256::digest(&bytes))[..16]);
    std::fs::write(dir.join(&name), &bytes).map_err(io("write", &dir.join(&name)))?;
    Ok(name)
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
    let add = |files: &mut Vec<String>, name: &str| {
        let rel = format!("{rel_dir}/{name}");
        if !files.contains(&rel) {
            files.push(rel);
        }
    };
    for n in &list.items {
        let body = format!("{}.md", n.id);
        let mut text = n.body.clone();
        // from the end, so the places found before stay right
        for (range, path) in body_files(&n.body).into_iter().rev() {
            let name = put_image(server_dir, path, &dir)?;
            add(&mut files, &name);
            text.replace_range(range, &name);
        }
        std::fs::write(dir.join(&body), text.as_bytes()).map_err(io("write", &dir.join(&body)))?;
        add(&mut files, &body);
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
                let name = put_image(server_dir, path, &dir)?;
                add(&mut files, &name);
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

    #[test]
    fn body_pictures_go_along() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("srv");
        std::fs::create_dir_all(dir.join(FILES_DIR).join("launcher")).unwrap();
        std::fs::write(dir.join("files/launcher/keys.png"), b"keys").unwrap();
        std::fs::write(dir.join("files/launcher/큰 지도.webp"), b"map").unwrap();

        let mut n = notice("조작키");
        n.body = "조작키예요.\n\n![조작키](launcher/keys.png)\n![지도]( launcher/큰 지도.webp )\n\n\
                  ![밖](https://example.com/a.png) `![글](no.png)`\n\n```\n![코드](no.png)\n```\n![다시](launcher/keys.png \"설명\")"
            .into();
        let (_, saved) = upsert(&dir, n.clone()).unwrap();
        assert!(saved.body.contains("launcher/keys.png"), "the kept notice stays as written");

        let server: Project = crate::classify::tests::network();
        let out = tmp.path().join("publish");
        let ex = export(&server, &dir, &out).unwrap();
        let folder = out.join("notices").join(&server.id);
        let body = std::fs::read_to_string(folder.join(format!("{}.md", saved.id))).unwrap();
        let pictures: Vec<&String> = ex.files.iter().filter(|f| f.contains("/img-")).collect();
        assert_eq!(pictures.len(), 2, "{:?}", ex.files);
        for f in pictures {
            let name = f.rsplit('/').next().unwrap();
            assert!(folder.join(name).is_file() && body.contains(name), "{body}");
        }
        assert!(!body.contains("launcher/"), "{body}");
        assert!(body.contains("![밖](https://example.com/a.png) `![글](no.png)`"));
        assert!(body.contains("```\n![코드](no.png)\n```"));

        n.body = "![없음](launcher/none.png)".into();
        assert!(upsert(&dir, n.clone()).unwrap_err().to_string().contains("launcher/none.png"));
        n.body = "![밖](../secret.png)".into();
        assert!(upsert(&dir, n).is_err());
    }
}
