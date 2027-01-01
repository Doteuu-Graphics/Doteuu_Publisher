//! GitHub REST API for hosting a publish folder (Core HOSTING H-002 method B).
//!
//! Small files (`distribution.json`, manifests) go into a public repository in one commit (Git
//! Data API) and are served by GitHub Pages; the admin's own files go up as release assets and
//! are referenced by absolute address. Base addresses are configurable so tests run against a
//! local fake server.

use std::collections::HashMap;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{Error, Result, invalid};

pub const API: &str = "https://api.github.com";
pub const UPLOADS: &str = "https://uploads.github.com";
pub const WEB: &str = "https://github.com";
const MAX_JSON: u64 = 64 * 1024 * 1024;
/// GitHub: release assets must be smaller than 2 GiB
pub const MAX_ASSET: u64 = 2 * 1024 * 1024 * 1024 - 1;

#[derive(Clone)]
pub struct Endpoints {
    pub api: String,
    pub uploads: String,
    pub web: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api: API.into(),
            uploads: UPLOADS.into(),
            web: WEB.into(),
        }
    }
}

pub struct GitHub {
    agent: ureq::Agent,
    pub endpoints: Endpoints,
    token: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoInfo {
    pub full_name: String,
    pub default_branch: String,
    pub private: bool,
    pub can_push: bool,
    pub html_url: String,
}

/// A repository in the signed-in account's list
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub owner: String,
    pub name: String,
    pub full_name: String,
    pub description: String,
    pub private: bool,
    pub can_push: bool,
    pub default_branch: String,
    pub has_pages: bool,
    /// Made by Dot Publisher (description marker)
    pub dot: bool,
    /// A private work repository made by Dot Publisher
    pub work: bool,
}

/// Description Dot Publisher gives the repositories it creates (how it recognises them later)
pub const REPO_MARKER: &str = "Dot Publisher distribution";
/// The same for private work repositories (crate::work)
pub const WORK_MARKER: &str = "Dot Publisher work";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: u64,
    pub tag: String,
    pub asset_count: usize,
}

/// A file in a commit
#[derive(Debug, Clone)]
pub struct TreeFile {
    pub path: String,
    pub sha: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum DevicePoll {
    Pending,
    SlowDown,
    Token { token: String },
    Denied,
    Expired,
}

/// Owner and repository names GitHub allows (they go into URL paths)
pub fn check_name(s: &str, what: &str) -> Result<()> {
    let ok = !s.is_empty()
        && s.len() <= 100
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && s != "."
        && s != "..";
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} \"{s}\": GitHub 이름은 영문·숫자·- _ . 만 써요"
        )))
    }
}

fn check_ref_name(s: &str) -> Result<()> {
    let ok = !s.is_empty()
        && s.len() <= 100
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
        && !s.contains("..")
        && !s.starts_with('/')
        && !s.ends_with('/');
    if ok {
        Ok(())
    } else {
        Err(invalid(format!("branch or tag \"{s}\" is not allowed")))
    }
}

/// API address of a release asset. Unlike the download address of the web site it also works for a
/// private repository, with a token (Core HOSTING "비공개 파일").
pub fn asset_api(api: &str, owner: &str, repo: &str, id: u64) -> String {
    format!("{api}/repos/{owner}/{repo}/releases/assets/{id}")
}

/// A file path inside a request address
fn in_url(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(v: &Value) -> Result<Vec<u8>> {
    let text: String = v["content"].as_str().unwrap_or_default().chars().filter(|c| !c.is_whitespace()).collect();
    B64.decode(text).map_err(|e| Error::Network(format!("GitHub: {e}")))
}

impl GitHub {
    pub fn new(endpoints: Endpoints, token: Option<String>) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(endpoints.api.starts_with("https://"))
            .http_status_as_error(false)
            .max_redirects(5)
            .timeout_global(Some(Duration::from_secs(600)))
            .user_agent(concat!(
                "Doteuu-Graphics/Dot-Publisher/",
                env!("CARGO_PKG_VERSION"),
                " (+https://doteuu.com)"
            ))
            .build()
            .into();
        Self {
            agent,
            endpoints,
            token,
        }
    }

    fn send(&self, method: &str, url: &str, body: Option<(&str, Vec<u8>)>) -> Result<(u16, Vec<u8>)> {
        let auth = self.token.as_ref().map(|t| format!("Bearer {t}"));
        macro_rules! common {
            ($r:expr) => {{
                let mut r = $r
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28");
                if let Some(a) = &auth {
                    r = r.header("Authorization", a);
                }
                r
            }};
        }
        let result = match (method, body) {
            ("GET", _) => common!(self.agent.get(url)).call(),
            ("POST", Some((ct, b))) => common!(self.agent.post(url)).content_type(ct).send(&b[..]),
            ("PUT", Some((ct, b))) => common!(self.agent.put(url)).content_type(ct).send(&b[..]),
            ("PATCH", Some((ct, b))) => common!(self.agent.patch(url)).content_type(ct).send(&b[..]),
            ("DELETE", _) => common!(self.agent.delete(url)).call(),
            _ => return Err(invalid(format!("unsupported request {method}"))),
        };
        let mut response = result.map_err(|e| Error::Network(format!("GitHub: {e}")))?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_JSON)
            .read_to_vec()
            .map_err(|e| Error::Network(format!("GitHub: {e}")))?;
        Ok((status, bytes))
    }

    fn json(&self, method: &str, url: &str, body: Option<Value>) -> Result<(u16, Value)> {
        let body = body.map(|v| ("application/json", serde_json::to_vec(&v).expect("json")));
        let (status, bytes) = self.send(method, url, body)?;
        let v = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Ok((status, v))
    }

    /// Turns an unexpected status into a message the admin can act on
    fn fail(&self, what: &str, status: u16, v: &Value) -> Error {
        let detail = v["message"].as_str().unwrap_or("");
        let hint = match status {
            401 => "토큰이 만료됐거나 틀렸어요. 계정에서 다시 연결하세요.",
            403 => "권한이 없어요. 토큰(또는 앱)에 이 저장소의 Contents 읽기·쓰기 권한이 있는지 확인하세요.",
            404 => "저장소를 찾지 못했거나 접근 권한이 없어요.",
            409 => "저장소가 비어 있거나 다른 변경과 겹쳤어요. 다시 시도하세요.",
            422 => "GitHub가 요청을 받아들이지 않았어요.",
            _ => "GitHub 요청이 실패했어요.",
        };
        Error::Invalid(format!("{what}: {hint} ({status} {detail})"))
    }

    fn api(&self, path: &str) -> String {
        format!("{}{path}", self.endpoints.api)
    }

    /// Signed-in account name
    pub fn user(&self) -> Result<String> {
        let (s, v) = self.json("GET", &self.api("/user"), None)?;
        if s != 200 {
            return Err(self.fail("계정 확인", s, &v));
        }
        v["login"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::Network("GitHub: no login".into()))
    }

    pub fn repo(&self, owner: &str, repo: &str) -> Result<RepoInfo> {
        check_name(owner, "owner")?;
        check_name(repo, "repository")?;
        let (s, v) = self.json("GET", &self.api(&format!("/repos/{owner}/{repo}")), None)?;
        if s != 200 {
            return Err(self.fail("저장소 확인", s, &v));
        }
        Ok(RepoInfo {
            full_name: v["full_name"].as_str().unwrap_or_default().to_owned(),
            default_branch: v["default_branch"].as_str().unwrap_or("main").to_owned(),
            private: v["private"].as_bool().unwrap_or(false),
            can_push: v["permissions"]["push"].as_bool().unwrap_or(false),
            html_url: v["html_url"].as_str().unwrap_or_default().to_owned(),
        })
    }

    /// Repositories the account can write to, most recently updated first (up to 300)
    pub fn repos(&self) -> Result<Vec<RepoSummary>> {
        let mut out = Vec::new();
        for page in 1..=3 {
            let (s, v) = self.json(
                "GET",
                &self.api(&format!("/user/repos?per_page=100&sort=updated&affiliation=owner,collaborator,organization_member&page={page}")),
                None,
            )?;
            if s != 200 {
                return Err(self.fail("저장소 목록", s, &v));
            }
            let list = v.as_array().cloned().unwrap_or_default();
            for r in &list {
                let can_push = r["permissions"]["push"].as_bool().unwrap_or(false);
                if !can_push {
                    continue;
                }
                let description = r["description"].as_str().unwrap_or_default().to_owned();
                out.push(RepoSummary {
                    owner: r["owner"]["login"].as_str().unwrap_or_default().to_owned(),
                    name: r["name"].as_str().unwrap_or_default().to_owned(),
                    full_name: r["full_name"].as_str().unwrap_or_default().to_owned(),
                    dot: description.contains(REPO_MARKER) || description.contains(WORK_MARKER),
                    work: description.contains(WORK_MARKER),
                    description,
                    private: r["private"].as_bool().unwrap_or(false),
                    can_push,
                    default_branch: r["default_branch"].as_str().unwrap_or("main").to_owned(),
                    has_pages: r["has_pages"].as_bool().unwrap_or(false),
                });
            }
            if list.len() < 100 {
                break;
            }
        }
        // Dot Publisher's own first
        out.sort_by_key(|r| !r.dot);
        Ok(out)
    }

    /// A new repository with a first commit: public for publishing (so Pages can start), private
    /// for keeping the work (crate::work)
    pub fn create_repo(&self, name: &str, private: bool) -> Result<RepoInfo> {
        check_name(name, "repository")?;
        let description = if private {
            format!("{WORK_MARKER} — projects and files kept between PCs (private)")
        } else {
            format!("{REPO_MARKER} — server list and files for Dot Launcher and Dot Server Engine")
        };
        let body = json!({
            "name": name,
            "description": description,
            "private": private,
            "auto_init": true,
            "has_issues": false,
            "has_wiki": false,
            "has_projects": false,
        });
        let (s, v) = self.json("POST", &self.api("/user/repos"), Some(body))?;
        match s {
            201 => {}
            422 => {
                return Err(invalid(format!(
                    "{name}: 이미 같은 이름의 저장소가 있어요. 목록에서 고르거나 다른 이름을 쓰세요."
                )));
            }
            403 | 404 => {
                return Err(invalid(
                    "저장소를 만들 권한이 없어요. 토큰의 저장소 범위를 '모든 저장소'로, Administration을 읽기·쓰기로 하거나, GitHub에서 직접 만든 뒤 목록에서 고르세요.",
                ));
            }
            _ => return Err(self.fail("저장소 만들기", s, &v)),
        }
        Ok(RepoInfo {
            full_name: v["full_name"].as_str().unwrap_or_default().to_owned(),
            default_branch: v["default_branch"].as_str().unwrap_or("main").to_owned(),
            private,
            can_push: true,
            html_url: v["html_url"].as_str().unwrap_or_default().to_owned(),
        })
    }

    /// Names in a folder of the branch (`None` when the folder is missing)
    pub fn list_dir(&self, owner: &str, repo: &str, branch: &str, path: &str) -> Result<Option<Vec<(String, bool)>>> {
        check_ref_name(branch)?;
        crate::check::check_path(path).map_err(invalid)?;
        let (s, v) = self.json(
            "GET",
            &self.api(&format!("/repos/{owner}/{repo}/contents/{}?ref={branch}", in_url(path))),
            None,
        )?;
        match s {
            200 => Ok(Some(
                v.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| Some((e["name"].as_str()?.to_owned(), e["type"] == "dir")))
                    .collect(),
            )),
            404 => Ok(None),
            _ => Err(self.fail("폴더 읽기", s, &v)),
        }
    }

    /// The branch's newest commit (`None`: nothing committed yet)
    pub fn head(&self, owner: &str, repo: &str, branch: &str) -> Result<Option<String>> {
        check_ref_name(branch)?;
        let (s, v) = self.json(
            "GET",
            &self.api(&format!("/repos/{owner}/{repo}/git/ref/heads/{branch}")),
            None,
        )?;
        match s {
            200 => Ok(v["object"]["sha"].as_str().map(str::to_owned)),
            404 | 409 => Ok(None),
            _ => Err(self.fail("브랜치 확인", s, &v)),
        }
    }

    /// A file on the branch, `None` when missing
    pub fn file(&self, owner: &str, repo: &str, branch: &str, path: &str) -> Result<Option<Vec<u8>>> {
        check_ref_name(branch)?;
        crate::check::check_path(path).map_err(invalid)?;
        let (s, v) = self.json(
            "GET",
            &self.api(&format!("/repos/{owner}/{repo}/contents/{}?ref={branch}", in_url(path))),
            None,
        )?;
        match s {
            // over 1 MB GitHub leaves `content` empty and says so; the blob has it
            200 if v["encoding"] == "none" => {
                let sha = v["sha"].as_str().ok_or_else(|| Error::Network("GitHub: file without sha".into()))?;
                self.blob(owner, repo, sha).map(Some)
            }
            200 => decode(&v).map(Some),
            404 => Ok(None),
            _ => Err(self.fail("파일 읽기", s, &v)),
        }
    }

    /// Newest commits that changed a file (up to 30): commit, time
    pub fn commits(&self, owner: &str, repo: &str, branch: &str, path: &str) -> Result<Vec<(String, String)>> {
        check_ref_name(branch)?;
        let url = format!("/repos/{owner}/{repo}/commits?sha={branch}&per_page=30&path={}", in_url(path));
        let (s, v) = self.json("GET", &self.api(&url), None)?;
        if s != 200 {
            return Err(self.fail("기록 읽기", s, &v));
        }
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| Some((c["sha"].as_str()?.to_owned(), c["commit"]["committer"]["date"].as_str()?.to_owned())))
            .collect())
    }

    /// Content of a blob (up to 100 MB on GitHub)
    pub fn blob(&self, owner: &str, repo: &str, sha: &str) -> Result<Vec<u8>> {
        check_name(sha, "blob")?;
        let (s, v) = self.json("GET", &self.api(&format!("/repos/{owner}/{repo}/git/blobs/{sha}")), None)?;
        if s != 200 {
            return Err(self.fail("파일 읽기", s, &v));
        }
        decode(&v)
    }

    /// Every file of a commit
    pub fn tree(&self, owner: &str, repo: &str, commit: &str) -> Result<Vec<TreeFile>> {
        check_ref_name(commit)?;
        let (s, v) = self.json("GET", &self.api(&format!("/repos/{owner}/{repo}/git/trees/{commit}?recursive=1")), None)?;
        if s != 200 {
            return Err(self.fail("파일 목록 읽기", s, &v));
        }
        if v["truncated"] == true {
            return Err(invalid(format!("{owner}/{repo}: 저장소에 파일이 너무 많아 목록을 다 읽지 못했어요")));
        }
        Ok(v["tree"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["type"] == "blob")
            .filter_map(|e| Some(TreeFile { path: e["path"].as_str()?.to_owned(), sha: e["sha"].as_str()?.to_owned() }))
            .collect())
    }

    /// An empty repository has no branch yet: the Contents API can make the first commit
    fn first_commit(&self, owner: &str, repo: &str, branch: &str) -> Result<()> {
        let readme = "# Dot Publisher 저장소\n\n도트 퍼블리셔가 관리해요. 공개 저장소의 `distribution.json`은 도트 런처와 도트 서버 엔진이 읽어요.\n";
        let body = json!({ "message": "chore: start the publish repository", "content": B64.encode(readme), "branch": branch });
        let (s, v) = self.json(
            "PUT",
            &self.api(&format!("/repos/{owner}/{repo}/contents/README.md")),
            Some(body),
        )?;
        if s == 201 || s == 200 {
            Ok(())
        } else {
            Err(self.fail("첫 커밋", s, &v))
        }
    }

    /// Writes `files` (path, bytes) to the branch as one commit; returns the commit sha
    pub fn commit_files(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        files: &[(String, Vec<u8>)],
        message: &str,
    ) -> Result<String> {
        self.commit_changes(owner, repo, branch, files, &[], message, None)
    }

    /// Like `commit_files`, also deleting `remove`. With `on`, only if the branch is still at that
    /// commit (another PC may have saved in between).
    #[allow(clippy::too_many_arguments)]
    pub fn commit_changes(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        files: &[(String, Vec<u8>)],
        remove: &[String],
        message: &str,
        on: Option<&str>,
    ) -> Result<String> {
        let head = self.head(owner, repo, branch)?;
        if on.is_some() && head.as_deref() != on {
            return Err(invalid("저장하는 사이에 다른 PC에서 저장했어요. 다시 시도하세요."));
        }
        let parent = match head {
            Some(sha) => sha,
            None => {
                self.first_commit(owner, repo, branch)?;
                self.head(owner, repo, branch)?
                    .ok_or_else(|| invalid(format!("branch {branch} was not created")))?
            }
        };
        let (s, v) = self.json(
            "GET",
            &self.api(&format!("/repos/{owner}/{repo}/git/commits/{parent}")),
            None,
        )?;
        if s != 200 {
            return Err(self.fail("커밋 읽기", s, &v));
        }
        let base_tree = v["tree"]["sha"].as_str().unwrap_or_default().to_owned();
        let mut tree = Vec::new();
        for (path, bytes) in files {
            crate::check::check_path(path).map_err(invalid)?;
            let (s, v) = self.json(
                "POST",
                &self.api(&format!("/repos/{owner}/{repo}/git/blobs")),
                Some(json!({ "content": B64.encode(bytes), "encoding": "base64" })),
            )?;
            if s != 201 {
                return Err(self.fail("파일 올리기", s, &v));
            }
            tree.push(json!({ "path": path, "mode": "100644", "type": "blob", "sha": v["sha"] }));
        }
        for path in remove {
            tree.push(json!({ "path": path, "mode": "100644", "type": "blob", "sha": null }));
        }
        let (s, v) = self.json(
            "POST",
            &self.api(&format!("/repos/{owner}/{repo}/git/trees")),
            Some(json!({ "base_tree": base_tree, "tree": tree })),
        )?;
        if s != 201 {
            return Err(self.fail("트리 만들기", s, &v));
        }
        let tree_sha = v["sha"].clone();
        let (s, v) = self.json(
            "POST",
            &self.api(&format!("/repos/{owner}/{repo}/git/commits")),
            Some(json!({ "message": message, "tree": tree_sha, "parents": [parent] })),
        )?;
        if s != 201 {
            return Err(self.fail("커밋 만들기", s, &v));
        }
        let commit = v["sha"].as_str().unwrap_or_default().to_owned();
        let (s, v) = self.json(
            "PATCH",
            &self.api(&format!("/repos/{owner}/{repo}/git/refs/heads/{branch}")),
            Some(json!({ "sha": commit })),
        )?;
        if s != 200 {
            return Err(self.fail("브랜치 옮기기", s, &v));
        }
        Ok(commit)
    }

    /// The release holding the admin's files, created when missing
    pub fn release(&self, owner: &str, repo: &str, tag: &str, branch: &str) -> Result<Release> {
        check_ref_name(tag)?;
        let (s, v) = self.json(
            "GET",
            &self.api(&format!("/repos/{owner}/{repo}/releases/tags/{tag}")),
            None,
        )?;
        let v = match s {
            200 => v,
            404 => {
                if self.head(owner, repo, branch)?.is_none() {
                    self.first_commit(owner, repo, branch)?;
                }
                let body = json!({
                    "tag_name": tag, "target_commitish": branch, "name": "Dot Publisher files",
                    "body": "도트 퍼블리셔가 올린 파일(설정·언어 팩 등)이에요. 파일 이름은 내용의 SHA-256이에요. 지우지 마세요.",
                });
                let (s, v) = self.json(
                    "POST",
                    &self.api(&format!("/repos/{owner}/{repo}/releases")),
                    Some(body),
                )?;
                if s != 201 {
                    return Err(self.fail("릴리스 만들기", s, &v));
                }
                v
            }
            _ => return Err(self.fail("릴리스 확인", s, &v)),
        };
        Ok(Release {
            id: v["id"]
                .as_u64()
                .ok_or_else(|| Error::Network("GitHub: release without id".into()))?,
            tag: tag.to_owned(),
            asset_count: v["assets"].as_array().map_or(0, Vec::len),
        })
    }

    /// name → size of the release's assets
    pub fn assets(&self, owner: &str, repo: &str, release: u64) -> Result<HashMap<String, u64>> {
        let mut out = HashMap::new();
        for page in 1..=20 {
            let (s, v) = self.json(
                "GET",
                &self.api(&format!(
                    "/repos/{owner}/{repo}/releases/{release}/assets?per_page=100&page={page}"
                )),
                None,
            )?;
            if s != 200 {
                return Err(self.fail("자산 목록", s, &v));
            }
            let list = v.as_array().cloned().unwrap_or_default();
            for a in &list {
                if let (Some(n), Some(size)) = (a["name"].as_str(), a["size"].as_u64()) {
                    out.insert(n.to_owned(), size);
                }
            }
            if list.len() < 100 {
                break;
            }
        }
        Ok(out)
    }

    /// name → (asset id, size) of the release's assets
    pub fn asset_ids(&self, owner: &str, repo: &str, release: u64) -> Result<HashMap<String, (u64, u64)>> {
        let mut out = HashMap::new();
        for page in 1..=20 {
            let (s, v) = self.json(
                "GET",
                &self.api(&format!("/repos/{owner}/{repo}/releases/{release}/assets?per_page=100&page={page}")),
                None,
            )?;
            if s != 200 {
                return Err(self.fail("자산 목록", s, &v));
            }
            let list = v.as_array().cloned().unwrap_or_default();
            for a in &list {
                if let (Some(n), Some(id), Some(size)) = (a["name"].as_str(), a["id"].as_u64(), a["size"].as_u64()) {
                    out.insert(n.to_owned(), (id, size));
                }
            }
            if list.len() < 100 {
                break;
            }
        }
        Ok(out)
    }

    /// Downloads a release asset (works for private repositories too), at most `limit` bytes
    pub fn download_asset(&self, owner: &str, repo: &str, id: u64, limit: u64) -> Result<Vec<u8>> {
        let net = |e: ureq::Error| Error::Network(format!("GitHub: {e}"));
        let mut r = self
            .agent
            .get(asset_api(&self.endpoints.api, owner, repo, id))
            .header("Accept", "application/octet-stream")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(t) = &self.token {
            // ureq does not send this on to the storage host GitHub redirects to
            r = r.header("Authorization", format!("Bearer {t}"));
        }
        let mut response = r.call().map_err(net)?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(self.fail("파일 받기", status, &Value::Null));
        }
        response.body_mut().with_config().limit(limit.max(1) + 1).read_to_vec().map_err(net)
    }

    /// Deletes one release asset (only when the admin asks to clean up old files)
    pub fn delete_asset(&self, owner: &str, repo: &str, id: u64) -> Result<()> {
        let (s, b) = self.send("DELETE", &self.api(&format!("/repos/{owner}/{repo}/releases/assets/{id}")), None)?;
        if s == 204 || s == 404 {
            return Ok(());
        }
        let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
        Err(self.fail("예전 파일 지우기", s, &v))
    }

    pub fn upload_asset(&self, owner: &str, repo: &str, release: u64, name: &str, bytes: Vec<u8>) -> Result<()> {
        check_name(name, "asset")?;
        if bytes.len() as u64 > MAX_ASSET {
            return Err(invalid(format!("{name}: GitHub 릴리스 파일은 2GiB보다 작아야 해요")));
        }
        let url = format!(
            "{}/repos/{owner}/{repo}/releases/{release}/assets?name={name}",
            self.endpoints.uploads
        );
        let (s, b) = self.send("POST", &url, Some(("application/octet-stream", bytes)))?;
        if s == 201 {
            return Ok(());
        }
        let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
        // 422 already_exists: another publish uploaded the same content first
        if s == 422 && v.to_string().contains("already_exists") {
            return Ok(());
        }
        Err(self.fail("파일 올리기", s, &v))
    }

    /// Download address of a release asset
    pub fn asset_url(&self, owner: &str, repo: &str, tag: &str, name: &str) -> String {
        format!("{}/{owner}/{repo}/releases/download/{tag}/{name}", self.endpoints.web)
    }

    /// GitHub Pages address, if the site is on
    pub fn pages(&self, owner: &str, repo: &str) -> Result<Option<String>> {
        let (s, v) = self.json("GET", &self.api(&format!("/repos/{owner}/{repo}/pages")), None)?;
        match s {
            200 => Ok(v["html_url"].as_str().map(str::to_owned)),
            404 => Ok(None),
            _ => Err(self.fail("Pages 확인", s, &v)),
        }
    }

    /// Turns Pages on for the branch root; `Ok(None)` when the token may not (the admin turns it on)
    pub fn enable_pages(&self, owner: &str, repo: &str, branch: &str) -> Result<Option<String>> {
        let body = json!({ "source": { "branch": branch, "path": "/" } });
        let (s, v) = self.json("POST", &self.api(&format!("/repos/{owner}/{repo}/pages")), Some(body))?;
        match s {
            201 | 200 => Ok(v["html_url"].as_str().map(str::to_owned)),
            403 | 404 => Ok(None),
            409 => self.pages(owner, repo),
            _ => Err(self.fail("Pages 켜기", s, &v)),
        }
    }

    // ---- device flow (needs a GitHub App client id with Device Flow enabled) ----

    pub fn device_start(&self, client_id: &str) -> Result<DeviceCode> {
        let url = format!("{}/login/device/code", self.endpoints.web);
        let body = format!("client_id={client_id}");
        let (s, b) = self.send(
            "POST",
            &url,
            Some(("application/x-www-form-urlencoded", body.into_bytes())),
        )?;
        if s != 200 {
            return Err(Error::Network(format!("GitHub device code: {s}")));
        }
        serde_json::from_slice(&b).map_err(|e| Error::Network(format!("GitHub device code: {e}")))
    }

    pub fn device_poll(&self, client_id: &str, device_code: &str) -> Result<DevicePoll> {
        let url = format!("{}/login/oauth/access_token", self.endpoints.web);
        let body = format!(
            "client_id={client_id}&device_code={device_code}&grant_type=urn:ietf:params:oauth:grant-type:device_code"
        );
        let (_, b) = self.send(
            "POST",
            &url,
            Some(("application/x-www-form-urlencoded", body.into_bytes())),
        )?;
        let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
        if let Some(t) = v["access_token"].as_str() {
            return Ok(DevicePoll::Token { token: t.to_owned() });
        }
        Ok(match v["error"].as_str() {
            Some("authorization_pending") => DevicePoll::Pending,
            Some("slow_down") => DevicePoll::SlowDown,
            Some("access_denied") => DevicePoll::Denied,
            Some("expired_token") => DevicePoll::Expired,
            _ => return Err(Error::Network(format!("GitHub sign-in: {v}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert!(super::check_name("Doteuu-Graphics", "o").is_ok());
        assert!(super::check_name("dot.dist_1", "r").is_ok());
        assert!(super::check_name("a/b", "r").is_err());
        assert!(super::check_name("..", "r").is_err());
        assert!(super::check_ref_name("main").is_ok());
        assert!(super::check_ref_name("../x").is_err());
    }
}
