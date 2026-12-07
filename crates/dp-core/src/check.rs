//! Manifest rules the Publisher must never break (MANIFEST_V1 §2.4, §5.3, §5.5, §6.3).
//!
//! Readers (launcher, engine) refuse the whole manifest when a rule is broken, so a mistake here
//! would only show up on players' PCs. The rules come from Doteuu_Core `dot-manifest`, the same
//! code the Server Engine and the Launcher check with; this file words them for the Publisher's
//! screens.

use dot_manifest::{PathProblem, Reserved};

use crate::project::SoftwareName;

pub use dot_manifest::{overlap, pattern_matches};

/// §2.4 (a file path: no `*`)
pub fn check_path(path: &str) -> Result<(), String> {
    dot_manifest::check_path(path, false).map_err(|e| match e.problem {
        PathProblem::Length => format!("경로 길이가 맞지 않아요: {path:?}"),
        PathProblem::Form => format!("경로에 \\ 나 : 를 쓰거나 / 로 시작할 수 없어요: {path:?}"),
        PathProblem::Segment => format!("경로 조각이 잘못됐어요: {path:?}"),
        PathProblem::Ending => format!("경로 조각이 공백이나 . 으로 끝나요: {path:?}"),
        PathProblem::Character => format!("경로에 쓸 수 없는 글자가 있어요: {path:?}"),
        PathProblem::ReservedName => format!("Windows 예약 이름이에요: {path:?}"),
    })
}

/// Why a server manifest may not write `path` (§5.3 and the Server Engine's own), if it may not
pub fn server_reserved(path: &str, software: SoftwareName) -> Option<&'static str> {
    Some(match dot_manifest::server_reserved(path, software == SoftwareName::Velocity)? {
        Reserved::Secret => {
            "비밀 파일(키·인증서·.env·forwarding.secret)은 명세로 나르지 않아요. 서버 엔진이 만들어 보관해요."
        }
        Reserved::ServerProperties => "server.properties는 서버 엔진이 관리해요.",
        Reserved::Eula => "EULA는 서버 관리자가 직접 동의해야 해요.",
        Reserved::ServerProgram => "서버 프로그램은 서버 엔진이 공식 출처에서 받아요.",
        Reserved::Managed => "서버 엔진이나 서버가 직접 관리하는 파일이에요(dse-*, cache, .fabric 등).",
        Reserved::StartFiles => "서버 시작 파일(run.bat·run.sh·user_jvm_args.txt)은 서버 엔진이 관리해요.",
        Reserved::ProxySettings => "프록시 설정은 서버 엔진이 관리해요.",
        Reserved::WorldsAndPermissions => "월드·권한 파일은 사람이 관리해요.",
        Reserved::ProxySecret => "paper-global.yml에는 프록시 비밀값이 있어 서버 엔진이 관리해요.",
    })
}

/// §6.3 paths the launcher always protects, plus secret names
pub fn client_reserved(path: &str) -> Option<&'static str> {
    if dot_manifest::is_secret(path) {
        return Some("비밀 파일은 명세로 나르지 않아요.");
    }
    if dot_manifest::client_protected(path) {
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
