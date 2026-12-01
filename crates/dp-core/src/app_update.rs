//! Dot Publisher's own updates, from GitHub releases (shared rules in `dot-update`, Doteuu_Core).
//!
//! - Which repository: `DP_UPDATE_REPO` at build time (`owner/name`), else the package's
//!   `repository` in Cargo.toml. A fork that builds from its own repository updates from it.
//! - A private repository needs a token that can read it: `DP_UPDATE_TOKEN` at build time, or
//!   one pasted in the update window (OS credential store, never shown again).
//! - Install (desktop app on Windows only): download, check the SHA-256 (GitHub's digest or
//!   SHA256SUMS.txt), hand over to the helper, then the UI quits the app; the helper installs
//!   silently or unpacks the portable copy and starts the new version.

use std::{io::Read, path::PathBuf, sync::Mutex, time::Duration};

use dot_update::{Package, Release, Source, Version};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{Error, Result, invalid};
use crate::secrets::SecretStore;
use crate::store::Store;

const TOKEN_KEY: &str = "update-github-token";
const PREFS_FILE: &str = "update.json";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Address prefix of this build's release pages (the desktop shell opens only these and Modrinth)
pub fn release_page_prefix() -> Option<String> {
    build_repo().map(|r| format!("https://github.com/{r}/"))
}

fn build_repo() -> Option<String> {
    dot_update::repo_for_build(option_env!("DP_UPDATE_REPO"), env!("CARGO_PKG_REPOSITORY"))
}

fn build_token() -> Option<String> {
    option_env!("DP_UPDATE_TOKEN").map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned)
}

fn user_agent() -> String {
    format!("Doteuu-Graphics/Dot-Publisher/{VERSION} (+https://doteuu.com)")
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .into()
}

/// Saved choices (`update.json` in the data folder)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    #[serde(default = "yes")]
    pub auto_check: bool,
    #[serde(default)]
    pub prerelease: bool,
}

fn yes() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Self {
        Self { auto_check: true, prerelease: false }
    }
}

/// What the running check or download is doing
#[derive(Debug, Default)]
pub struct UpdateState {
    latest: Option<Release>,
    checked_at: Option<String>,
    error: Option<String>,
    /// "download" | "verify" | "install"
    step: Option<&'static str>,
    done: u64,
    total: u64,
}

pub struct Updater {
    state: Mutex<UpdateState>,
    /// Only the desktop app can quit itself and be replaced
    pub self_install: bool,
}

impl Updater {
    pub fn new(self_install: bool) -> Self {
        Self { state: Mutex::new(UpdateState::default()), self_install }
    }

    fn prefs_path(store: &Store) -> PathBuf {
        store.root().join(PREFS_FILE)
    }

    fn prefs(store: &Store) -> Prefs {
        std::fs::read(Self::prefs_path(store))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn package(&self) -> Package {
        if !self.self_install {
            return Package::Manual;
        }
        std::env::current_exe().map(|e| dot_update::package_for(&e)).unwrap_or(Package::Manual)
    }

    fn source(&self, secrets: &dyn SecretStore) -> Option<Source> {
        let token = secrets.get(TOKEN_KEY).ok().flatten().or_else(build_token);
        Source::new(&build_repo()?, token)
    }

    /// What the update window shows
    pub fn view(&self, store: &Store, secrets: &dyn SecretStore) -> Value {
        let prefs = Self::prefs(store);
        let s = self.state.lock().expect("update lock");
        let package = self.package();
        let repo = build_repo();
        json!({
            "current": VERSION,
            "repo": repo,
            "pageUrl": repo.as_ref().map(|r| format!("https://github.com/{r}/releases")),
            "package": package,
            "canInstall": package != Package::Manual,
            "autoCheck": prefs.auto_check,
            "prerelease": prefs.prerelease,
            "tokenSet": secrets.get(TOKEN_KEY).ok().flatten().is_some(),
            "buildToken": build_token().is_some(),
            "checkedAt": s.checked_at,
            "latest": s.latest,
            "error": s.error,
            "progress": s.step.map(|step| json!({ "step": step, "done": s.done, "total": s.total })),
        })
    }

    pub fn set(&self, store: &Store, secrets: &dyn SecretStore, p: Value) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Q {
            auto_check: Option<bool>,
            prerelease: Option<bool>,
            token: Option<String>,
        }
        let q: Q = serde_json::from_value(p).map_err(|e| invalid(format!("bad request: {e}")))?;
        if let Some(token) = q.token {
            let token = token.trim();
            if token.is_empty() {
                secrets.delete(TOKEN_KEY)?;
            } else if token.len() > 400 || !token.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(invalid("토큰 형식이 아니에요."));
            } else {
                secrets.set(TOKEN_KEY, token)?;
            }
        }
        let mut prefs = Self::prefs(store);
        if let Some(v) = q.auto_check {
            prefs.auto_check = v;
        }
        if let Some(v) = q.prerelease {
            prefs.prerelease = v;
        }
        let path = Self::prefs_path(store);
        let bytes = serde_json::to_vec_pretty(&prefs).map_err(|e| invalid(e.to_string()))?;
        std::fs::write(&path, bytes).map_err(|e| Error::Io { what: "write", path: path.display().to_string(), source: e })?;
        Ok(self.view(store, secrets))
    }

    /// Ask GitHub now (blocking)
    pub fn check(&self, store: &Store, secrets: &dyn SecretStore) -> Value {
        let result = self.find_newest(store, secrets);
        {
            let mut s = self.state.lock().expect("update lock");
            s.checked_at = Some(crate::time::now_rfc3339());
            match result {
                Ok(latest) => {
                    s.latest = latest;
                    s.error = None;
                }
                Err(e) => s.error = Some(e),
            }
        }
        self.view(store, secrets)
    }

    fn find_newest(&self, store: &Store, secrets: &dyn SecretStore) -> std::result::Result<Option<Release>, String> {
        let source = self.source(secrets).ok_or("이 빌드에는 업데이트를 확인할 저장소가 정해져 있지 않아요.")?;
        let mut req = agent().get(&source.releases_url());
        for (k, v) in source.headers(&user_agent()) {
            req = req.header(k, v);
        }
        let mut resp = req.call().map_err(|_| "GitHub에 연결하지 못했어요. 인터넷 연결을 확인해 주세요.".to_owned())?;
        let status = resp.status().as_u16();
        if !resp.status().is_success() {
            return Err(dot_update::problem_text(dot_update::problem_for(status), source.token.is_some()).to_owned());
        }
        let body = resp.body_mut().read_to_string().map_err(|_| "GitHub 응답을 읽지 못했어요.".to_owned())?;
        let releases = dot_update::parse_releases(&body).map_err(|_| "GitHub 응답을 읽지 못했어요.".to_owned())?;
        let current = Version::parse(VERSION).unwrap_or(Version { major: 0, minor: 0, patch: 0, pre: Vec::new() });
        Ok(dot_update::newest(&releases, &current, Self::prefs(store).prerelease).cloned())
    }

    /// Download, check and hand over to the helper (blocking). The UI then quits the app.
    pub fn install(&self, secrets: &dyn SecretStore) -> Result<Value> {
        let package = self.package();
        if package == Package::Manual {
            return Err(invalid("이 실행 방식은 릴리스 페이지에서 직접 받아 바꿔 주세요."));
        }
        let (release, source) = {
            let s = self.state.lock().expect("update lock");
            if s.step.is_some() {
                return Err(invalid("이미 받는 중이에요."));
            }
            let release = s.latest.clone().ok_or_else(|| invalid("먼저 업데이트를 확인해 주세요."))?;
            (release, self.source(secrets).ok_or_else(|| invalid("이 빌드에는 저장소가 정해져 있지 않아요."))?)
        };
        let result = self.download(&source, &release, package);
        let mut s = self.state.lock().expect("update lock");
        s.step = None;
        drop(s);
        result?;
        Ok(json!({ "version": release.version, "quit": true }))
    }

    fn set_step(&self, step: &'static str, done: u64, total: u64) {
        let mut s = self.state.lock().expect("update lock");
        s.step = Some(step);
        s.done = done;
        s.total = total;
    }

    fn download(&self, source: &Source, release: &Release, package: Package) -> Result<()> {
        let asset = dot_update::pick(release, package)
            .ok_or_else(|| invalid(format!("{} 릴리스에 이 설치 방식의 파일이 없어요.", release.tag)))?;
        self.set_step("download", 0, asset.size);
        let ua = user_agent();
        let net = |e: ureq::Error| Error::Network(e.to_string());
        let get = |a: &dot_update::Asset| -> Result<ureq::http::Response<ureq::Body>> {
            let (url, headers) = source.download(a, &ua);
            let mut req = agent().get(&url);
            for (k, v) in headers {
                req = req.header(k, v);
            }
            let resp = req.call().map_err(net)?;
            if !resp.status().is_success() {
                return Err(Error::Network(format!("download failed: HTTP {}", resp.status())));
            }
            Ok(resp)
        };
        let sums = match (asset.digest.is_some(), dot_update::sums_asset(release)) {
            (false, Some(s)) => Some(get(s)?.body_mut().read_to_string().map_err(|e| Error::Network(e.to_string()))?),
            _ => None,
        };
        let expected = dot_update::expected_sha256(asset, sums.as_deref())
            .ok_or_else(|| invalid("이 릴리스에는 이 파일의 해시가 없어 설치하지 않아요."))?;

        let dir = dot_update::download_dir("publisher");
        let io = |what: &'static str, path: &std::path::Path| {
            let path = path.display().to_string();
            move |source| Error::Io { what, path, source }
        };
        std::fs::create_dir_all(&dir).map_err(io("create", &dir))?;
        let file = dir.join(dot_update::file_name(asset));
        let part = file.with_extension("part");
        {
            let mut resp = get(asset)?;
            let mut reader = resp.body_mut().with_config().limit(asset.size.saturating_add(1024)).reader();
            let mut out = std::fs::File::create(&part).map_err(io("create", &part))?;
            let mut buf = vec![0u8; 256 * 1024];
            let mut done = 0u64;
            loop {
                let n = reader.read(&mut buf).map_err(|e| Error::Network(e.to_string()))?;
                if n == 0 {
                    break;
                }
                std::io::Write::write_all(&mut out, &buf[..n]).map_err(io("write", &part))?;
                done += n as u64;
                self.set_step("download", done, asset.size);
            }
        }
        self.set_step("verify", asset.size, asset.size);
        let actual = dot_update::sha256_file(&part).map_err(io("read", &part))?;
        if actual != expected {
            let _ = std::fs::remove_file(&part);
            return Err(invalid("받은 파일이 릴리스의 해시와 달라 설치하지 않아요."));
        }
        std::fs::rename(&part, &file).map_err(io("rename", &file))?;
        self.set_step("install", asset.size, asset.size);
        let exe = std::env::current_exe().map_err(io("find", std::path::Path::new("current exe")))?;
        dot_update::start_install(package, &file, &exe, &dir.join("update.log"))
            .map_err(|e| invalid(format!("설치 도우미를 띄우지 못했어요: {e}")))?;
        Ok(())
    }
}
