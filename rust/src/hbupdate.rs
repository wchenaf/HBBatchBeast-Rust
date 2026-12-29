//! Safe HandBrakeCLI updater: check official GitHub release, download and verify,
//! test-encode with the active preset, then back up and replace the binary.

use crate::config::FormState;
use crate::hash;
use crate::paths::{self, Binaries};
use crate::probe::CREATE_NO_WINDOW;
use chrono::Local;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const RELEASE_API_URL: &str = "https://api.github.com/repos/HandBrake/HandBrake/releases/latest";
const OFFICIAL_DOWNLOAD_PREFIX: &str = "https://github.com/HandBrake/HandBrake/releases/download/";

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandBrakeUpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub asset_name: String,
    pub asset_size: u64,
    pub sha256: String,
    pub release_url: String,
    pub published_at: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandBrakeUpdateResult {
    pub old_version: String,
    pub version: String,
    pub backup_path: String,
    pub installed_path: String,
}

#[derive(Clone, Debug)]
struct ReleaseAsset {
    version: String,
    name: String,
    url: String,
    size: u64,
    sha256: String,
    release_url: String,
    published_at: String,
}

#[derive(Deserialize)]
struct GhAsset {
    name: Option<String>,
    browser_download_url: Option<String>,
    size: Option<u64>,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: Option<String>,
    draft: Option<bool>,
    prerelease: Option<bool>,
    html_url: Option<String>,
    published_at: Option<String>,
    assets: Option<Vec<GhAsset>>,
}

/// Extract the first `major.minor.patch` version from text like `HandBrake 1.12.0`.
pub fn parse_version(text: &str) -> Option<String> {
    let strict = Regex::new(r"(?i)HandBrake\s+v?(\d+)\.(\d+)\.(\d+)").unwrap();
    if let Some(c) = strict.captures(text) {
        return Some(format!("{}.{}.{}", &c[1], &c[2], &c[3]));
    }
    let loose = Regex::new(r"(\d+)\.(\d+)\.(\d+)").unwrap();
    loose.captures(text).map(|c| format!("{}.{}.{}", &c[1], &c[2], &c[3]))
}

/// Parse a numeric version into a comparable tuple. Trailing suffixes are ignored.
pub fn version_tuple(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.trim().trim_start_matches(['v', 'V']).split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch_raw = parts.next()?;
    let patch_digits: String = patch_raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = patch_digits.parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// True when `latest` is strictly newer than `current`; None if either is unparseable.
pub fn is_newer_version(latest: &str, current: &str) -> Option<bool> {
    Some(version_tuple(latest)? > version_tuple(current)?)
}

pub(crate) fn system_tool(name: &str) -> PathBuf {
    if let Ok(root) = std::env::var("SystemRoot") {
        let p = Path::new(&root).join("System32").join(name);
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from(name)
}

pub(crate) fn run_command(program: &Path, args: &[String]) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output().map_err(|e| format!("failed to run {}: {}", program.display(), e))
}

pub(crate) fn combined_output(out: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

pub(crate) fn tail_text(text: &str, max_chars: usize) -> String {
    let t = text.trim();
    let count = t.chars().count();
    if count <= max_chars {
        t.to_string()
    } else {
        t.chars().skip(count - max_chars).collect()
    }
}

/// Run `HandBrakeCLI --version` and return the normalized version string.
pub fn query_local_version(hb: &Path) -> Result<String, String> {
    if !hb.is_file() {
        return Err(format!("HandBrakeCLI not found at {}", hb.display()));
    }
    let out = run_command(hb, &["--version".to_string()])?;
    let text = combined_output(&out);
    if !out.status.success() {
        return Err(format!(
            "HandBrakeCLI --version failed: {}",
            tail_text(&text, 400)
        ));
    }
    parse_version(&text).ok_or_else(|| {
        format!(
            "Could not parse HandBrakeCLI version from output: {}",
            tail_text(&text, 300)
        )
    })
}

/// Parse the GitHub release JSON and select the official Windows x86_64 CLI zip.
pub fn parse_release_json(json: &str) -> Result<ReleaseAsset, String> {
    let rel: GhRelease =
        serde_json::from_str(json).map_err(|e| format!("invalid GitHub release response: {}", e))?;
    if rel.draft.unwrap_or(false) {
        return Err("latest release is a draft".into());
    }
    if rel.prerelease.unwrap_or(false) {
        return Err("latest release is a prerelease".into());
    }
    let tag = rel
        .tag_name
        .unwrap_or_default()
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let version = parse_version(&format!("HandBrake {}", tag))
        .ok_or_else(|| format!("invalid release tag: {}", tag))?;
    if version_tuple(&version).is_none() {
        return Err(format!("invalid release version: {}", tag));
    }
    let expected_name = format!("HandBrakeCLI-{}-win-x86_64.zip", tag);
    let asset = rel
        .assets
        .unwrap_or_default()
        .into_iter()
        .find(|a| {
            a.name
                .as_deref()
                .map(|n| n.eq_ignore_ascii_case(&expected_name))
                .unwrap_or(false)
        })
        .ok_or_else(|| format!("release {} does not contain {}", tag, expected_name))?;
    let url = asset.browser_download_url.unwrap_or_default();
    if !url.starts_with(OFFICIAL_DOWNLOAD_PREFIX) || !url.ends_with(&format!("/{}", expected_name)) {
        return Err(format!("unexpected download URL for {}: {}", expected_name, url));
    }
    let digest = asset.digest.unwrap_or_default();
    let sha = digest
        .strip_prefix("sha256:")
        .unwrap_or("")
        .to_ascii_lowercase();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("release {} has no SHA-256 digest for {}", tag, expected_name));
    }
    let release_url = rel
        .html_url
        .unwrap_or_else(|| format!("https://github.com/HandBrake/HandBrake/releases/tag/{}", tag));
    Ok(ReleaseAsset {
        version,
        name: expected_name,
        url,
        size: asset.size.unwrap_or(0),
        sha256: sha,
        release_url,
        published_at: rel.published_at.unwrap_or_default(),
    })
}

/// Fetch the latest official HandBrake release metadata from GitHub.
pub fn fetch_latest_release() -> Result<ReleaseAsset, String> {
    let curl = system_tool("curl.exe");
    let args: Vec<String> = vec![
        "-4".into(),
        "-L".into(),
        "--fail".into(),
        "--silent".into(),
        "--show-error".into(),
        "--max-time".into(),
        "30".into(),
        "--proto".into(),
        "=https".into(),
        "--proto-redir".into(),
        "=https".into(),
        "-H".into(),
        "User-Agent: HBBatchBeast-HandBrake-Updater".into(),
        "-H".into(),
        "Accept: application/vnd.github+json".into(),
        "-H".into(),
        "X-GitHub-Api-Version: 2022-11-28".into(),
        RELEASE_API_URL.into(),
    ];
    let out = run_command(&curl, &args).map_err(|e| format!("GitHub release check failed: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "GitHub release check failed: {}",
            if err.is_empty() {
                format!("curl exited with {:?}", out.status.code())
            } else {
                err
            }
        ));
    }
    parse_release_json(&String::from_utf8_lossy(&out.stdout))
}

/// Check the local binary version against the latest official release (network).
pub fn check_for_update(hb: &Path) -> Result<HandBrakeUpdateInfo, String> {
    let current = query_local_version(hb)?;
    let release = fetch_latest_release()?;
    let newer = is_newer_version(&release.version, &current)
        .ok_or_else(|| format!("could not compare versions {} and {}", release.version, current))?;
    Ok(HandBrakeUpdateInfo {
        current_version: current,
        latest_version: release.version,
        update_available: newer,
        asset_name: release.name,
        asset_size: release.size,
        sha256: release.sha256,
        release_url: release.release_url,
        published_at: release.published_at,
    })
}

/// Download an https URL with curl.exe (follows redirects, retries, 600s timeout).
pub(crate) fn download_url(url: &str, dest: &Path, user_agent: Option<&str>) -> Result<(), String> {
    let curl = system_tool("curl.exe");
    let mut args: Vec<String> = vec![
        "-4".into(),
        "-L".into(),
        "--fail".into(),
        "--silent".into(),
        "--show-error".into(),
        "--retry".into(),
        "3".into(),
        "--retry-delay".into(),
        "2".into(),
        "--max-time".into(),
        "600".into(),
        "--proto".into(),
        "=https".into(),
        "--proto-redir".into(),
        "=https".into(),
    ];
    if let Some(ua) = user_agent {
        args.push("-A".into());
        args.push(ua.to_string());
    }
    args.push("-o".into());
    args.push(dest.to_string_lossy().to_string());
    args.push(url.to_string());
    let out = run_command(&curl, &args).map_err(|e| format!("download failed: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "download failed: {}",
            if err.is_empty() {
                format!("curl exited with {:?}", out.status.code())
            } else {
                err
            }
        ));
    }
    if !dest.is_file() {
        return Err(format!("download produced no file at {}", dest.display()));
    }
    Ok(())
}

/// Fetch a small text resource over https with curl.exe (follows redirects).
pub(crate) fn fetch_url_text(url: &str) -> Result<String, String> {
    let curl = system_tool("curl.exe");
    let args: Vec<String> = vec![
        "-4".into(),
        "-L".into(),
        "--fail".into(),
        "--silent".into(),
        "--show-error".into(),
        "--max-time".into(),
        "60".into(),
        "--proto".into(),
        "=https".into(),
        "--proto-redir".into(),
        "=https".into(),
        url.to_string(),
    ];
    let out = run_command(&curl, &args).map_err(|e| format!("request failed: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "request failed: {}",
            if err.is_empty() {
                format!("curl exited with {:?}", out.status.code())
            } else {
                err
            }
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Download the release zip from the verified official URL.
fn download_release(asset: &ReleaseAsset, dest: &Path) -> Result<(), String> {
    download_url(&asset.url, dest, None)
}

/// Verify the SHA-256 digest of a file against the release metadata.
pub fn verify_sha256_file(path: &Path, expected: &str) -> Result<(), String> {
    let actual = hash::sha256_file(path)
        .map_err(|e| format!("could not hash {}: {}", path.display(), e))?;
    if !actual.eq_ignore_ascii_case(expected.trim()) {
        return Err(format!(
            "SHA-256 mismatch: expected {}, got {}",
            expected.trim(),
            actual
        ));
    }
    Ok(())
}

/// List all member paths of a zip archive with Windows bsdtar.
pub(crate) fn list_zip_members(zip: &Path) -> Result<Vec<String>, String> {
    let tar = system_tool("tar.exe");
    let args: Vec<String> = vec!["-tf".into(), zip.to_string_lossy().to_string()];
    let out = run_command(&tar, &args).map_err(|e| format!("list failed: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "failed to list archive: {}",
            tail_text(&String::from_utf8_lossy(&out.stderr), 400)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().trim_start_matches("./").to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Extract one exact member path from a zip archive using Windows' bsdtar.
pub(crate) fn extract_member(zip: &Path, dest_dir: &Path, member: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("could not create {}: {}", dest_dir.display(), e))?;
    let tar = system_tool("tar.exe");
    let args: Vec<String> = vec![
        "-xf".into(),
        zip.to_string_lossy().to_string(),
        "-C".into(),
        dest_dir.to_string_lossy().to_string(),
        member.to_string(),
    ];
    let out = run_command(&tar, &args).map_err(|e| format!("extract failed: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "failed to extract {}: {}",
            member,
            tail_text(&String::from_utf8_lossy(&out.stderr), 400)
        ));
    }
    let exe = dest_dir.join(member);
    if !exe.is_file() {
        return Err(format!("archive did not contain {}", member));
    }
    Ok(exe)
}

/// Extract only HandBrakeCLI.exe from the official zip using Windows' bsdtar.
pub fn extract_cli(zip: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    extract_member(zip, dest_dir, "HandBrakeCLI.exe")
}

/// Download and install the latest official HandBrakeCLI.exe into `dest_dir` (for a missing tool).
pub fn install_handbrake_missing(dest_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("could not create {}: {}", dest_dir.display(), e))?;
    let release = fetch_latest_release()?;
    let workdir = make_workdir("hbbatchbeast-hb-install");
    let _guard = DirGuard(workdir.clone());
    let zip = workdir.join(&release.name);
    download_release(&release, &zip)?;
    if release.size > 0 {
        let actual = fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
        if actual != release.size {
            return Err(format!("downloaded size mismatch: expected {}, got {}", release.size, actual));
        }
    }
    verify_sha256_file(&zip, &release.sha256)?;
    let new_exe = extract_cli(&zip, &workdir.join("extract"))?;
    let version = query_local_version(&new_exe).map_err(|e| format!("downloaded HandBrakeCLI did not run: {}", e))?;
    if version != release.version {
        return Err(format!("archive contains HandBrakeCLI {}, expected {}", version, release.version));
    }
    let target = dest_dir.join("HandBrakeCLI.exe");
    let staged = dest_dir.join("HandBrakeCLI.exe.new");
    let _ = fs::remove_file(&staged);
    fs::copy(&new_exe, &staged).map_err(|e| format!("could not stage new HandBrakeCLI: {}", e))?;
    if let Err(e) = replace_binary(&staged, &target) {
        let _ = fs::remove_file(&staged);
        return Err(e);
    }
    Ok(target)
}

/// Choose the command-line preset used for the pre-install test encode.
/// Preference: explicit UI override -> active custom preset -> active standard preset -> safe default.
pub fn preset_for_test(form: &FormState, override_preset: Option<&str>) -> String {
    if let Some(p) = override_preset.map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(line) = p.lines().map(str::trim).find(|l| !l.is_empty()) {
            return line.to_string();
        }
    }
    if form.handbrake_mode && form.custom_preset_toggle {
        if let Some(line) = form
            .custom_preset_string
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
        {
            return line.to_string();
        }
    }
    if form.handbrake_mode && !form.preset_option_text.trim().is_empty() {
        return format!("-Z \"{}\"", form.preset_option_text.trim());
    }
    "-Z \"Very Fast 1080p30\"".to_string()
}

fn generate_sample(ffmpeg: &Path, out: &Path) -> Result<(), String> {
    if !ffmpeg.is_file() {
        return Err(format!("ffmpeg not found at {}", ffmpeg.display()));
    }
    let args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "testsrc2=size=320x180:rate=15:duration=2".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "sine=frequency=440:duration=2".into(),
        "-c:v".into(),
        "mpeg4".into(),
        "-q:v".into(),
        "2".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:a".into(),
        "aac".into(),
        "-shortest".into(),
        out.to_string_lossy().to_string(),
    ];
    let res = run_command(ffmpeg, &args).map_err(|e| format!("sample generation failed: {}", e))?;
    if !res.status.success() || !out.is_file() {
        return Err(format!(
            "sample generation failed: {}",
            tail_text(&combined_output(&res), 400)
        ));
    }
    Ok(())
}

/// Encode a short synthetic clip with the new binary and the selected preset.
pub fn test_encode(
    new_hb: &Path,
    ffmpeg: &Path,
    ffprobe: &Path,
    preset: &str,
    container: &str,
    workdir: &Path,
) -> Result<(), String> {
    let sample = workdir.join("sample.mp4");
    generate_sample(ffmpeg, &sample)?;
    let trimmed = container.trim();
    let ext = if trimmed.is_empty() {
        ".mkv".to_string()
    } else if trimmed.starts_with('.') {
        trimmed.to_string()
    } else {
        format!(".{}", trimmed)
    };
    let out = workdir.join(format!("sample_test{}", ext));
    let spec = crate::command::handbrake(new_hb, &sample, &out, preset, &[]);
    let res = run_command(&spec.program, &spec.args).map_err(|e| format!("test encode failed: {}", e))?;
    if !res.status.success() {
        return Err(format!(
            "test encode with the current preset failed (exit {:?}): {}",
            res.status.code(),
            tail_text(&combined_output(&res), 600)
        ));
    }
    let meta = fs::metadata(&out).map_err(|_| "test encode produced no output file".to_string())?;
    if meta.len() == 0 {
        return Err("test encode produced an empty output file".into());
    }
    if ffprobe.is_file() {
        let args: Vec<String> = vec![
            "-v".into(),
            "error".into(),
            "-show_entries".into(),
            "format=duration".into(),
            "-of".into(),
            "default=nw=1:nk=1".into(),
            out.to_string_lossy().to_string(),
        ];
        let probe = run_command(ffprobe, &args)
            .map_err(|e| format!("test encode output probe failed: {}", e))?;
        let dur_text = String::from_utf8_lossy(&probe.stdout).trim().to_string();
        let dur = dur_text.parse::<f64>().unwrap_or(0.0);
        if !probe.status.success() || dur <= 0.0 {
            return Err(format!(
                "test encode output is not readable by ffprobe: {}",
                tail_text(&combined_output(&probe), 300)
            ));
        }
    }
    Ok(())
}

fn backup_path_for(target: &Path, current_version: &str, date: &str) -> PathBuf {
    let exe_dir = target.parent().unwrap_or_else(|| Path::new("."));
    let root = exe_dir
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| exe_dir.to_path_buf());
    root.join("backup")
        .join(date)
        .join(format!("HandBrakeCLI-{}.exe", current_version))
}

pub(crate) fn replace_binary(staged: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {}", parent.display(), e))?;
    }
    match fs::rename(staged, target) {
        Ok(_) => Ok(()),
        Err(first_err) => {
            let file_name = target
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("HandBrakeCLI.exe");
            let old_tmp = target.with_file_name(format!("{}.old", file_name));
            if !target.exists() {
                return Err(format!("could not install new binary: {}", first_err));
            }
            let _ = fs::remove_file(&old_tmp);
            fs::rename(target, &old_tmp).map_err(|e| {
                format!(
                    "could not move old binary aside: {} (replace attempt: {})",
                    e, first_err
                )
            })?;
            match fs::rename(staged, target) {
                Ok(_) => {
                    let _ = fs::remove_file(&old_tmp);
                    Ok(())
                }
                Err(e2) => {
                    let _ = fs::rename(&old_tmp, target);
                    Err(format!("could not install new binary: {}", e2))
                }
            }
        }
    }
}

/// Create a unique temporary working directory for download/probe/update flows.
pub(crate) fn make_workdir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "{}-{}-{}",
        prefix,
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

struct DirGuard(PathBuf);

impl Drop for DirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Full update flow: verify release, download, SHA-256, extract, test encode,
/// back up the current binary, swap, then verify the installed version and roll back on failure.
pub fn perform_update(
    bins: &Binaries,
    form: &FormState,
    preset_override: Option<&str>,
) -> Result<HandBrakeUpdateResult, String> {
    let target = &bins.handbrake;
    let current = query_local_version(target)?;
    let release = fetch_latest_release()?;
    let newer = is_newer_version(&release.version, &current)
        .ok_or_else(|| format!("could not compare versions {} and {}", release.version, current))?;
    if !newer {
        return Err(format!("HandBrakeCLI is already up to date ({})", current));
    }
    let workdir = make_workdir("hbbatchbeast-hbupdate");
    if !workdir.is_dir() {
        return Err(format!("could not create work dir {}", workdir.display()));
    }
    let _guard = DirGuard(workdir.clone());

    let zip = workdir.join(&release.name);
    download_release(&release, &zip)?;
    if release.size > 0 {
        let actual = fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
        if actual != release.size {
            return Err(format!(
                "downloaded size mismatch: expected {}, got {}",
                release.size, actual
            ));
        }
    }
    verify_sha256_file(&zip, &release.sha256)?;
    let extract_dir = workdir.join("extract");
    let new_exe = extract_cli(&zip, &extract_dir)?;
    let extracted_version = query_local_version(&new_exe)
        .map_err(|e| format!("new HandBrakeCLI did not run: {}", e))?;
    if extracted_version != release.version {
        return Err(format!(
            "archive contains HandBrakeCLI {}, expected {}",
            extracted_version, release.version
        ));
    }
    let preset = preset_for_test(form, preset_override);
    test_encode(&new_exe, &bins.ffmpeg, &bins.ffprobe, &preset, &form.container, &workdir)?;

    let backup = backup_path_for(target, &current, &paths::date_legacy(&Local::now()));
    if let Some(parent) = backup.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not create backup dir {}: {}", parent.display(), e))?;
    }
    fs::copy(target, &backup)
        .map_err(|e| format!("could not back up HandBrakeCLI to {}: {}", backup.display(), e))?;

    let target_dir = target
        .parent()
        .ok_or_else(|| "invalid HandBrakeCLI target path".to_string())?;
    let staged = target_dir.join("HandBrakeCLI.exe.new");
    let _ = fs::remove_file(&staged);
    fs::copy(&new_exe, &staged)
        .map_err(|e| format!("could not stage new HandBrakeCLI: {}", e))?;
    if let Err(e) = replace_binary(&staged, target) {
        let _ = fs::remove_file(&staged);
        return Err(e);
    }

    match query_local_version(target) {
        Ok(v) if v == release.version => {}
        other => {
            let restore = fs::copy(&backup, target);
            let detail = match other {
                Ok(v) => format!("expected {}, installed reported {}", release.version, v),
                Err(e) => format!("installed binary failed verification: {}", e),
            };
            return Err(match restore {
                Ok(_) => format!("{}; restored backup from {}", detail, backup.display()),
                Err(e) => format!(
                    "{}; also failed to restore backup {}: {}",
                    detail,
                    backup.display(),
                    e
                ),
            });
        }
    }

    Ok(HandBrakeUpdateResult {
        old_version: current,
        version: release.version,
        backup_path: backup.to_string_lossy().to_string(),
        installed_path: target.to_string_lossy().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_and_compare_versions() {
        assert_eq!(parse_version("HandBrake 1.12.0\n").as_deref(), Some("1.12.0"));
        assert_eq!(parse_version("HandBrake 1.9.2").as_deref(), Some("1.9.2"));
        assert_eq!(parse_version("no version here"), None);
        assert_eq!(is_newer_version("1.13.0", "1.12.0"), Some(true));
        assert_eq!(is_newer_version("1.12.10", "1.12.9"), Some(true));
        assert_eq!(is_newer_version("1.12.0", "1.12.0"), Some(false));
        assert_eq!(is_newer_version("1.11.9", "1.12.0"), Some(false));
        assert_eq!(is_newer_version("bad", "1.12.0"), None);
    }

    #[test]
    fn release_json_selects_cli_asset_and_requires_digest() {
        let json = r#"{
            "tag_name": "1.13.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/HandBrake/HandBrake/releases/tag/1.13.0",
            "published_at": "2027-01-01T00:00:00Z",
            "assets": [
                {"name":"HandBrake-1.13.0-x86_64-Win_GUI.exe","browser_download_url":"https://github.com/HandBrake/HandBrake/releases/download/1.13.0/HandBrake-1.13.0-x86_64-Win_GUI.exe","size":1,"digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                {"name":"HandBrakeCLI-1.13.0-win-x86_64.zip","browser_download_url":"https://github.com/HandBrake/HandBrake/releases/download/1.13.0/HandBrakeCLI-1.13.0-win-x86_64.zip","size":12345,"digest":"sha256:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"},
                {"name":"HandBrakeCLI-1.13.0-win-x86_64.zip.sig","browser_download_url":"https://github.com/HandBrake/HandBrake/releases/download/1.13.0/HandBrakeCLI-1.13.0-win-x86_64.zip.sig","size":566,"digest":"sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}
            ]
        }"#;
        let rel = parse_release_json(json).unwrap();
        assert_eq!(rel.version, "1.13.0");
        assert_eq!(rel.name, "HandBrakeCLI-1.13.0-win-x86_64.zip");
        assert_eq!(rel.size, 12345);
        assert_eq!(rel.sha256, "b".repeat(64));
        assert!(rel.url.ends_with("/HandBrakeCLI-1.13.0-win-x86_64.zip"));

        let no_digest = json.replace(
            "\"digest\":\"sha256:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB\"",
            "\"digest\":null",
        );
        assert!(parse_release_json(&no_digest).unwrap_err().contains("SHA-256"));
    }

    #[test]
    fn release_json_rejects_untrusted_url_and_prerelease() {
        let json = r#"{
            "tag_name": "1.13.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name":"HandBrakeCLI-1.13.0-win-x86_64.zip","browser_download_url":"https://evil.example/HandBrakeCLI-1.13.0-win-x86_64.zip","size":1,"digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
            ]
        }"#;
        assert!(parse_release_json(json).unwrap_err().contains("unexpected download URL"));
        let pre = json.replace("\"prerelease\": false", "\"prerelease\": true");
        assert!(parse_release_json(&pre).unwrap_err().contains("prerelease"));
    }

    #[test]
    fn preset_for_test_prefers_override_then_custom_then_standard() {
        let mut form = FormState::default();
        form.handbrake_mode = true;
        form.custom_preset_toggle = true;
        form.custom_preset_string = "--preset-import-file \"AV1.json\" -Z \"AV1\"\n--preset-import-file \"B.json\" -Z \"B\"".into();
        assert_eq!(
            preset_for_test(&form, Some("-Z \"Override\"")),
            "-Z \"Override\""
        );
        assert_eq!(
            preset_for_test(&form, None),
            "--preset-import-file \"AV1.json\" -Z \"AV1\""
        );
        form.custom_preset_toggle = false;
        form.preset_option_text = "Fast 1080p30".into();
        assert_eq!(preset_for_test(&form, None), "-Z \"Fast 1080p30\"");
        form.handbrake_mode = false;
        assert_eq!(preset_for_test(&form, None), "-Z \"Very Fast 1080p30\"");
    }

    #[test]
    fn sha256_file_verification_accepts_match_and_rejects_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("blob.bin");
        fs::write(&p, b"abc").unwrap();
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_sha256_file(&p, good).is_ok());
        assert!(verify_sha256_file(&p, good.to_uppercase().as_str()).is_ok());
        assert!(verify_sha256_file(&p, &"0".repeat(64)).is_err());
    }

    #[test]
    fn backup_path_sits_under_release_parent_backup_date() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path().join("hbbatchbeast-rs");
        let target = exe_dir.join("HandBrakeCLI.exe");
        let p = backup_path_for(&target, "1.12.0", "29-December-2026");
        assert_eq!(
            p,
            dir.path()
                .join("backup")
                .join("29-December-2026")
                .join("HandBrakeCLI-1.12.0.exe")
        );
    }

    #[test]
    fn replace_binary_swaps_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("HandBrakeCLI.exe");
        let staged = dir.path().join("HandBrakeCLI.exe.new");
        fs::write(&target, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        replace_binary(&staged, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(!staged.exists());
    }

    #[test]
    #[ignore]
    fn live_check_for_update_against_github() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        let hb = repo.join("bin").join("HandBrakeCLI.exe");
        if !hb.is_file() {
            eprintln!("bundled HandBrakeCLI.exe missing, skipping");
            return;
        }
        let info = check_for_update(&hb).expect("GitHub release check failed");
        assert!(!info.latest_version.is_empty());
        assert_eq!(
            info.asset_name,
            format!("HandBrakeCLI-{}-win-x86_64.zip", info.latest_version)
        );
        assert_eq!(info.sha256.len(), 64);
    }

    #[test]
    #[ignore]
    fn real_test_encode_with_bundled_binaries_and_current_preset() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        let hb = repo.join("bin").join("HandBrakeCLI.exe");
        let ffmpeg = repo.join("bin").join("ffmpeg.exe");
        let ffprobe = repo.join("bin").join("ffprobe.exe");
        let preset_path = repo.join("presets").join("AV1.json");
        if !hb.is_file() || !ffmpeg.is_file() || !ffprobe.is_file() || !preset_path.exists() {
            eprintln!("bundled binaries or AV1.json missing, skipping");
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let preset = format!("--preset-import-file \"{}\" -Z \"AV1\"", preset_path.display());
        test_encode(&hb, &ffmpeg, &ffprobe, &preset, ".mkv", work.path()).unwrap();
    }

    #[test]
    #[ignore = "network: downloads the latest HandBrakeCLI release from GitHub"]
    fn install_handbrake_missing_download_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let p = install_handbrake_missing(dir.path()).unwrap();
        assert!(p.is_file());
        let v = query_local_version(&p).unwrap();
        assert!(parse_version(&format!("HandBrake {}", v)).is_some(), "version: {}", v);
    }
}
