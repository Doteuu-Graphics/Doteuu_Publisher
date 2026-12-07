//! Manifest rules the Publisher must never break (MANIFEST_V1 §2.4, §5.3, §5.5, §6.3).
//!
//! Readers (launcher, engine) check the same rules and refuse the whole manifest, so a mistake
//! here would only show up on players' PCs. To move into Core's `dot-manifest` crate once Core is
//! public (PUBLISHER_PLAN §7).

use crate::project::SoftwareName;

const WINDOWS_RESERVED: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// §2.4
pub fn check_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > 1024 {
        return Err(format!("경로 길이가 맞지 않아요: {path:?}"));
    }
    if path.contains('\\') || path.contains(':') || path.starts_with('/') {
        return Err(format!("경로에 \\ 나 : 를 쓰거나 / 로 시작할 수 없어요: {path:?}"));
    }
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.len() > 255 {
            return Err(format!("경로 조각이 잘못됐어요: {path:?}"));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!("경로 조각이 공백이나 . 으로 끝나요: {path:?}"));
        }
        if seg.chars().any(|c| c.is_control() || "*?\"<>|".contains(c)) {
            return Err(format!("경로에 쓸 수 없는 글자가 있어요: {path:?}"));
        }
        let stem = seg.split('.').next().unwrap_or("").to_ascii_lowercase();
        if WINDOWS_RESERVED.contains(&stem.as_str()) {
            return Err(format!("Windows 예약 이름이에요: {path:?}"));
        }
    }
    Ok(())
}

/// §2.5: `*` within a segment, `**` across segments, a plain folder covers everything under it
pub fn pattern_matches(pattern: &str, path: &str) -> bool {
    fn segs(p: &[&str], s: &[&str]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(&"**"), _) => segs(&p[1..], s) || (!s.is_empty() && segs(p, &s[1..])),
            (Some(pp), Some(ss)) => glob(pp, ss) && segs(&p[1..], &s[1..]),
            _ => false,
        }
    }
    fn glob(p: &str, s: &str) -> bool {
        match p.split_once('*') {
            None => p == s,
            Some((head, tail)) => {
                s.starts_with(head) && (head.len()..=s.len()).any(|i| s.is_char_boundary(i) && glob(tail, &s[i..]))
            }
        }
    }
    let pattern = pattern.to_lowercase();
    let path = path.to_lowercase();
    let p: Vec<&str> = pattern.split('/').collect();
    let s: Vec<&str> = path.split('/').collect();
    segs(&p, &s) || (!pattern.contains('*') && path.starts_with(&format!("{pattern}/")))
}

/// §5.3 secret file names (both manifests): never carried by a manifest (§5.5, C-3)
const SECRET_NAMES: &[&str] = &[
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.jks",
    ".env",
    ".env.*",
    "forwarding.secret",
];

fn secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    SECRET_NAMES.iter().any(|p| pattern_matches(p, name))
}

/// Why a server manifest may not write `path` (§5.3), if it may not
pub fn server_reserved(path: &str, software: SoftwareName) -> Option<&'static str> {
    if secret(path) {
        return Some(
            "비밀 파일(키·인증서·.env·forwarding.secret)은 명세로 나르지 않아요. 서버 엔진이 만들어 보관해요.",
        );
    }
    let top = !path.contains('/');
    if path.eq_ignore_ascii_case("server.properties") {
        return Some("server.properties는 서버 엔진이 관리해요.");
    }
    if path.eq_ignore_ascii_case("eula.txt") {
        return Some("EULA는 서버 관리자가 직접 동의해야 해요.");
    }
    if (top && pattern_matches("*.jar", path)) || ["libraries", "versions"].iter().any(|d| pattern_matches(d, path)) {
        return Some("서버 프로그램은 서버 엔진이 공식 출처에서 받아요.");
    }
    match software {
        SoftwareName::Velocity => {
            if ["velocity.toml"].iter().any(|d| pattern_matches(d, path)) {
                return Some("프록시 설정은 서버 엔진이 관리해요.");
            }
        }
        _ => {
            const WORLD: &[&str] = &[
                "world",
                "world_nether",
                "world_the_end",
                "ops.json",
                "whitelist.json",
                "banned-players.json",
                "banned-ips.json",
                "usercache.json",
            ];
            if WORLD.iter().any(|d| pattern_matches(d, path)) {
                return Some("월드·권한 파일은 사람이 관리해요.");
            }
            if software.takes_paper_plugins() && pattern_matches("config/paper-global.yml", path) {
                return Some("paper-global.yml에는 프록시 비밀값이 있어 서버 엔진이 관리해요.");
            }
            // files the mod loaders' installers make; the engine starts the server with its own settings
            if software.takes_mods()
                && [".fabric", "run.bat", "run.sh", "user_jvm_args.txt"].iter().any(|d| pattern_matches(d, path))
            {
                return Some("모드 로더의 설치·실행 파일은 서버 엔진이 관리해요.");
            }
        }
    }
    None
}

/// §6.3 paths the launcher always protects, plus secret names
pub fn client_reserved(path: &str) -> Option<&'static str> {
    if secret(path) {
        return Some("비밀 파일은 명세로 나르지 않아요.");
    }
    const PROTECTED: &[&str] = &["saves", "screenshots", "logs", "crash-reports", "servers.dat"];
    if PROTECTED.iter().any(|d| pattern_matches(d, path)) {
        return Some("플레이어의 월드·스크린샷·로그·서버 목록은 런처가 지켜요.");
    }
    None
}

/// What a server address is, for the publish safety check
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HostKind {
    /// A domain name: the address in the published files stays the name
    Name,
    /// A public IP (for example a home router's): readable by anyone in the public files and kept
    /// in git history; allowed only after the admin confirms
    PublicIp,
    /// localhost, private, link-local, CGNAT or documentation addresses: players outside cannot reach it
    Unreachable,
}

pub fn host_kind(host: &str) -> HostKind {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if h.eq_ignore_ascii_case("localhost") || h.to_ascii_lowercase().ends_with(".localhost") {
        return HostKind::Unreachable;
    }
    match h.parse::<std::net::IpAddr>() {
        Err(_) => HostKind::Name,
        Ok(std::net::IpAddr::V4(ip)) => {
            let o = ip.octets();
            let cgnat = o[0] == 100 && (64..128).contains(&o[1]);
            let documentation = matches!((o[0], o[1], o[2]), (192, 0, 2) | (198, 51, 100) | (203, 0, 113));
            if ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || cgnat
                || documentation
            {
                HostKind::Unreachable
            } else {
                HostKind::PublicIp
            }
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            let s = ip.segments();
            let unique_local = (s[0] & 0xfe00) == 0xfc00;
            let link_local = (s[0] & 0xffc0) == 0xfe80;
            let documentation = s[0] == 0x2001 && s[1] == 0x0db8;
            if ip.is_loopback() || ip.is_unspecified() || unique_local || link_local || documentation {
                HostKind::Unreachable
            } else {
                HostKind::PublicIp
            }
        }
    }
}

/// §2.4: no path twice (ignoring case), no path inside another
pub fn overlap(paths: &[&str]) -> Option<(String, String)> {
    let mut lower: Vec<(String, &str)> = paths.iter().map(|p| (p.to_lowercase(), *p)).collect();
    lower.sort();
    for w in lower.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if a.0 == b.0 || b.0.starts_with(&format!("{}/", a.0)) {
            return Some((a.1.to_owned(), b.1.to_owned()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_follow_the_spec() {
        for bad in [
            "/a", "a\\b", "C:/x", "a//b", "a/./b", "../a", "a/b.", "a /b", "nul.txt", "mods/CON", "a*b", "",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
        for good in [
            "mods/sodium-0.6.0+mc1.21.1.jar",
            "config/dot/a.json",
            "options.txt",
            "resourcepacks/팩.zip",
        ] {
            assert!(check_path(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn reserved_and_protected() {
        assert!(server_reserved("paper.jar", SoftwareName::Paper).is_some());
        assert!(server_reserved("plugins/a.jar", SoftwareName::Paper).is_none());
        assert!(server_reserved("world/level.dat", SoftwareName::Paper).is_some());
        assert!(server_reserved("config/paper-global.yml", SoftwareName::Paper).is_some());
        assert!(server_reserved("plugins/floodgate/key.pem", SoftwareName::Velocity).is_some());
        assert!(server_reserved("velocity.toml", SoftwareName::Velocity).is_some());
        assert!(server_reserved("Eula.txt", SoftwareName::Fabric).is_some());
        assert!(client_reserved("saves/w/level.dat").is_some());
        assert!(client_reserved("servers.dat").is_some());
        assert!(client_reserved("options.txt").is_none());
        assert!(client_reserved("config/.env").is_some());
    }

    #[test]
    fn classifies_hosts() {
        assert_eq!(host_kind("play.example.com"), HostKind::Name);
        assert_eq!(host_kind("8.8.8.8"), HostKind::PublicIp);
        assert_eq!(host_kind("[2606:4700::1111]"), HostKind::PublicIp);
        for bad in [
            "192.168.0.10",
            "10.1.2.3",
            "172.16.0.1",
            "127.0.0.1",
            "localhost",
            "100.64.0.1",
            "192.0.2.10",
            "::1",
            "fd00::1",
            "fe80::1",
        ] {
            assert_eq!(host_kind(bad), HostKind::Unreachable, "{bad}");
        }
    }

    #[test]
    fn finds_overlaps() {
        assert!(overlap(&["mods/a.jar", "mods/A.jar"]).is_some());
        assert!(overlap(&["config/dot", "config/dot/a.json"]).is_some());
        assert!(overlap(&["config/dot", "config/dotx.json"]).is_none());
        assert!(pattern_matches("*.jar", "a.jar") && !pattern_matches("*.jar", "mods/a.jar"));
    }
}
