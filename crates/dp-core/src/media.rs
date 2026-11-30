//! Moving server icons and banners (Core E-017). Launchers play GIF and animated WebP only, so
//! a video (MP4, WebM, MOV) or a big GIF is turned into an animated WebP here, with FFmpeg.
//!
//! FFmpeg is not bundled. It is found on `PATH` or in the Publisher's data folder (`tools/`).
//! On Windows the admin may let the Publisher fetch the LGPL build that ffmpeg.org's download
//! page links to (BtbN/FFmpeg-Builds on GitHub); the archive is checked against the checksum
//! file published next to it, and only `ffmpeg.exe` is kept.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{Error, Result, invalid, io};

/// Largest moving image a launcher is asked to play (Core E-017 recommends 8MB)
pub const MAX_ANIMATED_BYTES: u64 = 8 * 1024 * 1024;
/// Longest part of a video that is kept
pub const MAX_SECONDS: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Png,
    Jpeg,
    Webp,
    Gif,
}

/// What an image file really is, from its first bytes
pub fn image_kind(bytes: &[u8]) -> Option<ImageKind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageKind::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageKind::Jpeg)
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageKind::Webp)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ImageKind::Gif)
    } else {
        None
    }
}

/// A video the Publisher can turn into a moving image (by name)
pub fn is_video(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".mp4", ".webm", ".mov", ".m4v", ".mkv"].iter().any(|e| lower.ends_with(e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    /// Square, 256 px
    Icon,
    /// 1280 px wide
    Banner,
}

const EXE: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

/// FFmpeg in the data folder's `tools/`, else on `PATH`
pub fn find_ffmpeg(data_root: &Path) -> Option<PathBuf> {
    let own = data_root.join("tools").join(EXE);
    if own.is_file() {
        return Some(own);
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join(EXE))
        .find(|p| p.is_file())
}

fn command(exe: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // no console window flashing up from the desktop app
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Turns `input` (a video, GIF or WebP) into an animated WebP at `output`, lowering the quality
/// until it fits in [`MAX_ANIMATED_BYTES`]. Returns the size.
pub fn to_animated_webp(ffmpeg: &Path, input: &Path, output: &Path, usage: Use) -> Result<u64> {
    let filter = match usage {
        Use::Icon => "fps=20,scale=256:256:force_original_aspect_ratio=increase:flags=lanczos,crop=256:256",
        Use::Banner => "fps=24,scale='min(1280,iw)':-2:flags=lanczos",
    };
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(io("create folder", parent))?;
    }
    let tmp = output.with_extension("part.webp");
    for quality in [75, 60, 45, 32, 20] {
        let out = command(ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(input)
            .args(["-t", &MAX_SECONDS.to_string(), "-an", "-vf", filter, "-loop", "0"])
            .args(["-c:v", "libwebp_anim", "-quality", &quality.to_string(), "-compression_level", "4"])
            .arg(&tmp)
            .output()
            .map_err(|e| Error::Network(format!("FFmpeg를 실행하지 못했어요 ({e})")))?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&tmp);
            let msg = String::from_utf8_lossy(&out.stderr);
            return Err(invalid(format!("바꾸지 못했어요: {}", msg.lines().last().unwrap_or("FFmpeg 오류"))));
        }
        let size = std::fs::metadata(&tmp).map_err(io("read", &tmp))?.len();
        if size <= MAX_ANIMATED_BYTES {
            std::fs::rename(&tmp, output).map_err(io("write", output))?;
            return Ok(size);
        }
    }
    let _ = std::fs::remove_file(&tmp);
    Err(invalid("8MB 안에 맞추지 못했어요. 더 짧거나 작은 영상을 써 주세요."))
}

/// Where the Windows build comes from (linked from ffmpeg.org's download page)
pub const FFMPEG_ZIP: &str = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-lgpl.zip";
const FFMPEG_SUMS: &str = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/checksums.sha256";
const MAX_ZIP: u64 = 400 * 1024 * 1024;

fn download(url: &str, limit: u64) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .into();
    let mut r = agent.get(url).call().map_err(|e| Error::Network(format!("{url}: {e}")))?;
    r.body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| Error::Network(format!("{url}: {e}")))
}

/// Fetches FFmpeg into `<data>/tools` (Windows only), checked against its published checksum
pub fn install_ffmpeg(data_root: &Path) -> Result<PathBuf> {
    if !cfg!(windows) {
        return Err(invalid("이 운영체제에서는 패키지 관리자로 FFmpeg를 설치해 주세요."));
    }
    let name = FFMPEG_ZIP.rsplit('/').next().expect("file name");
    let sums = String::from_utf8_lossy(&download(FFMPEG_SUMS, 1024 * 1024)?).into_owned();
    let want = sums
        .lines()
        .find(|l| l.trim_end().ends_with(name))
        .and_then(|l| l.split_whitespace().next())
        .ok_or_else(|| invalid("FFmpeg 확인값을 찾지 못했어요"))?
        .to_ascii_lowercase();
    let zip = download(FFMPEG_ZIP, MAX_ZIP)?;
    if hex::encode(Sha256::digest(&zip)) != want {
        return Err(invalid("받은 FFmpeg가 공개된 확인값과 달라요. 쓰지 않았어요."));
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| invalid(e.to_string()))?;
    let index = (0..archive.len())
        .find(|i| archive.by_index(*i).is_ok_and(|e| e.name().is_ok_and(|n| n.ends_with("/bin/ffmpeg.exe"))))
        .ok_or_else(|| invalid("받은 파일 안에 ffmpeg.exe가 없어요"))?;
    let tools = data_root.join("tools");
    std::fs::create_dir_all(&tools).map_err(io("create folder", &tools))?;
    let target = tools.join(EXE);
    let tmp = tools.join("ffmpeg.part");
    {
        let mut entry = archive.by_index(index).map_err(|e| invalid(e.to_string()))?;
        let mut file = std::fs::File::create(&tmp).map_err(io("write", &tmp))?;
        std::io::copy(&mut entry, &mut file).map_err(io("write", &tmp))?;
    }
    std::fs::rename(&tmp, &target).map_err(io("write", &target))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_images_by_content() {
        assert_eq!(image_kind(b"\x89PNG\r\n\x1a\n...."), Some(ImageKind::Png));
        assert_eq!(image_kind(b"GIF89a...."), Some(ImageKind::Gif));
        assert_eq!(image_kind(b"RIFF\x10\0\0\0WEBPVP8X"), Some(ImageKind::Webp));
        assert_eq!(image_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(ImageKind::Jpeg));
        assert_eq!(image_kind(b"<html>not an image"), None);
        assert!(is_video("clips/Intro.MP4") && !is_video("a.webp"));
    }

    /// Needs FFmpeg on PATH; skipped when it is not there
    #[test]
    fn turns_a_short_video_into_a_moving_webp() {
        let Some(ffmpeg) = find_ffmpeg(Path::new("/nonexistent")) else { return };
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("clip.mp4");
        let made = command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=24:duration=2"])
            .args(["-pix_fmt", "yuv420p"])
            .arg(&video)
            .status()
            .is_ok_and(|s| s.success());
        if !made {
            return;
        }
        let out = dir.path().join("banner.webp");
        let size = to_animated_webp(&ffmpeg, &video, &out, Use::Banner).unwrap();
        assert!(size > 0 && size <= MAX_ANIMATED_BYTES);
        assert_eq!(image_kind(&std::fs::read(&out).unwrap()), Some(ImageKind::Webp));
    }
}
