//! Fallback downloader for FFmpeg/FFprobe (gyan.dev essentials release build) when the
//! helper tools are missing. HandBrakeCLI downloads live in `hbupdate`.

use crate::hbupdate;
use std::fs;
use std::path::{Path, PathBuf};

pub const FFMPEG_ZIP_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
pub const FFMPEG_SHA256_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip.sha256";

/// Parse a sha256 text response: first whitespace-separated token must be 64 hex chars.
pub fn parse_sha256_text(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?;
    let hex = first.trim().trim_start_matches('*');
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// Reject absolute paths, drive prefixes and parent-directory traversal in archive members.
pub fn is_safe_member(member: &str) -> bool {
    !member.is_empty()
        && !member.starts_with('/')
        && !member.starts_with('\\')
        && !member.contains(':')
        && !member.split(['/', '\\']).any(|p| p == "..")
}

/// Find the `.../bin/ffmpeg.exe` and `.../bin/ffprobe.exe` members in a gyan.dev zip listing.
pub fn find_ffmpeg_members(members: &[String]) -> Option<(String, String)> {
    let mut ff = None;
    let mut fp = None;
    for m in members {
        if !is_safe_member(m) {
            continue;
        }
        let lower = m.to_ascii_lowercase();
        if ff.is_none() && lower.ends_with("/bin/ffmpeg.exe") {
            ff = Some(m.clone());
        }
        if fp.is_none() && lower.ends_with("/bin/ffprobe.exe") {
            fp = Some(m.clone());
        }
    }
    match (ff, fp) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    }
}

fn check_version(exe: &Path, label: &str) -> Result<(), String> {
    let out = hbupdate::run_command(exe, &["-version".to_string()])?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} -version failed: {}",
            label,
            hbupdate::tail_text(&hbupdate::combined_output(&out), 300)
        ))
    }
}

/// Download, verify and install ffmpeg.exe + ffprobe.exe into `dest_dir`.
pub fn install_ffmpeg_missing(dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(dest_dir).map_err(|e| format!("could not create {}: {}", dest_dir.display(), e))?;
    let workdir = hbupdate::make_workdir("hbbatchbeast-ffmpeg-install");
    let result = (|| -> Result<Vec<PathBuf>, String> {
        let sha_text = hbupdate::fetch_url_text(FFMPEG_SHA256_URL)?;
        let expected = parse_sha256_text(&sha_text)
            .ok_or_else(|| format!("unexpected sha256 response: {}", hbupdate::tail_text(&sha_text, 200)))?;
        let zip = workdir.join("ffmpeg-essentials.zip");
        hbupdate::download_url(FFMPEG_ZIP_URL, &zip, Some("HBBatchBeast-Tools-Downloader"))?;
        hbupdate::verify_sha256_file(&zip, &expected)?;
        let members = hbupdate::list_zip_members(&zip)?;
        let (ff_member, fp_member) = find_ffmpeg_members(&members)
            .ok_or_else(|| "ffmpeg.exe / ffprobe.exe not found in archive".to_string())?;
        let extract_dir = workdir.join("extract");
        let ff_exe = hbupdate::extract_member(&zip, &extract_dir, &ff_member)?;
        let fp_exe = hbupdate::extract_member(&zip, &extract_dir, &fp_member)?;
        check_version(&ff_exe, "ffmpeg")?;
        check_version(&fp_exe, "ffprobe")?;
        let mut installed = Vec::new();
        for (src, name) in [(&ff_exe, "ffmpeg.exe"), (&fp_exe, "ffprobe.exe")] {
            let target = dest_dir.join(name);
            let staged = dest_dir.join(format!("{}.new", name));
            let _ = fs::remove_file(&staged);
            fs::copy(src, &staged).map_err(|e| format!("could not stage {}: {}", name, e))?;
            if let Err(e) = hbupdate::replace_binary(&staged, &target) {
                let _ = fs::remove_file(&staged);
                return Err(e);
            }
            installed.push(target);
        }
        Ok(installed)
    })();
    let _ = fs::remove_dir_all(&workdir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_text_parses_single_hex_line() {
        let hex = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";
        assert_eq!(parse_sha256_text(&format!("{}\n", hex)).as_deref(), Some(hex));
        assert_eq!(parse_sha256_text(&format!("{}  ffmpeg.zip\n", hex)).as_deref(), Some(hex));
        assert_eq!(parse_sha256_text("<html>303</html>"), None);
        assert_eq!(parse_sha256_text(""), None);
    }

    #[test]
    fn member_lookup_finds_nested_bin_and_rejects_unsafe_paths() {
        let members: Vec<String> = [
            "ffmpeg-9.1-essentials_build/",
            "ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
            "ffmpeg-9.1-essentials_build/bin/ffprobe.exe",
            "ffmpeg-9.1-essentials_build/README.txt",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (ff, fp) = find_ffmpeg_members(&members).unwrap();
        assert_eq!(ff, "ffmpeg-9.1-essentials_build/bin/ffmpeg.exe");
        assert_eq!(fp, "ffmpeg-9.1-essentials_build/bin/ffprobe.exe");
        assert!(!is_safe_member("../bin/ffmpeg.exe"));
        assert!(!is_safe_member("C:/bin/ffmpeg.exe"));
        assert!(!is_safe_member("/bin/ffmpeg.exe"));
        assert!(is_safe_member("a/b/bin/ffmpeg.exe"));
        let evil: Vec<String> = vec!["../bin/ffmpeg.exe".into(), "../bin/ffprobe.exe".into()];
        assert!(find_ffmpeg_members(&evil).is_none());
    }

    #[test]
    fn urls_are_https_gyan_dev() {
        assert!(FFMPEG_ZIP_URL.starts_with("https://www.gyan.dev/ffmpeg/builds/"));
        assert!(FFMPEG_SHA256_URL.starts_with("https://www.gyan.dev/ffmpeg/builds/"));
        assert!(FFMPEG_SHA256_URL.ends_with(".sha256"));
    }

    #[test]
    #[ignore = "network: downloads FFmpeg essentials from gyan.dev (~100 MB)"]
    fn install_ffmpeg_download_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let installed = install_ffmpeg_missing(dir.path()).unwrap();
        assert_eq!(installed.len(), 2);
        for name in ["ffmpeg.exe", "ffprobe.exe"] {
            let out = std::process::Command::new(dir.path().join(name)).arg("-version").output().unwrap();
            assert!(out.status.success(), "{} -version failed", name);
        }
    }
}
