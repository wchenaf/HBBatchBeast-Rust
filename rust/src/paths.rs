use chrono::{DateTime, Datelike, Local, Timelike};
use std::path::{Path, PathBuf};

/// All filesystem locations used by the application.
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub config_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub config_file: PathBuf,
    pub queue_start_stop: PathBuf,
    pub exe_dir: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Master,
    Conversion,
    Error,
    Command,
    Scans,
    Healthy,
    Replaced,
    Skipped,
    FailedArchive,
    History,
    WorkerConsole(u32),
    WorkerConsoleError(u32),
}

#[derive(Clone, Debug)]
pub struct Binaries {
    pub handbrake: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Paths {
    pub fn detect() -> Paths {
        let data = match std::env::var("HBB_DATA_DIR") {
            Ok(v) if !v.trim().is_empty() => PathBuf::from(v.trim()),
            _ => {
                // Legacy uses os.homedir()/Documents, NOT the Known Folder (which may be redirected to OneDrive).
                let home = std::env::var("USERPROFILE")
                    .map(PathBuf::from)
                    .ok()
                    .or_else(dirs::home_dir)
                    .unwrap_or_default();
                home.join("Documents").join("HBBatchBeast")
            }
        };
        let config_dir = data.join("Config");
        let logs_dir = data.join("Logs");
        let config_file = config_dir.join("Configuration.json");
        let queue_start_stop = config_dir.join("queueStartStop.txt");
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|x| x.to_path_buf()))
            .unwrap_or_default();
        Paths { data, config_dir, logs_dir, config_file, queue_start_stop, exe_dir }
    }

    /// Override the data directory (used by tests).
    pub fn with_data_dir(data: PathBuf) -> Paths {
        let config_dir = data.join("Config");
        let logs_dir = data.join("Logs");
        Paths {
            config_file: config_dir.join("Configuration.json"),
            queue_start_stop: config_dir.join("queueStartStop.txt"),
            data,
            config_dir,
            logs_dir,
            exe_dir: PathBuf::new(),
        }
    }

    /// Create the same folder tree and empty log files the legacy app creates at startup.
    pub fn ensure_layout(&self) {
        let dirs = [
            self.data.clone(),
            self.config_dir.clone(),
            self.config_dir.join("Processes"),
            self.config_dir.join("Processes").join("WorkerStatus"),
            self.config_dir.join("Processes").join("WorkerStatus").join("Console"),
            self.config_dir.join("Processes").join("WorkerStatus").join("ErrorLogs"),
            self.logs_dir.clone(),
        ];
        for d in dirs {
            let _ = std::fs::create_dir_all(d);
        }
        let files = ["MasterLog.txt", "healthyFileList.txt", "originalFileReplacedList.txt", "ErrorLog.txt", "fileConversionLog.txt", "Scans.txt", "conversionHistory.jsonl"];
        for f in files {
            let p = self.logs_dir.join(f);
            if !p.exists() {
                let _ = std::fs::write(&p, b"");
            }
        }
    }

    pub fn log(&self, kind: LogKind) -> PathBuf {
        let name = match kind {
            LogKind::Master => "MasterLog.txt".to_string(),
            LogKind::Conversion => "fileConversionLog.txt".to_string(),
            LogKind::Error => "ErrorLog.txt".to_string(),
            LogKind::Command => "CommandList.txt".to_string(),
            LogKind::Scans => "Scans.txt".to_string(),
            LogKind::Healthy => "healthyFileList.txt".to_string(),
            LogKind::Replaced => "originalFileReplacedList.txt".to_string(),
            LogKind::Skipped => "skippedFileList.txt".to_string(),
            LogKind::FailedArchive => "failedFiles.json".to_string(),
            LogKind::History => "conversionHistory.jsonl".to_string(),
            LogKind::WorkerConsole(n) => format!("Worker{}ConsoleOutput.txt", n),
            LogKind::WorkerConsoleError(n) => format!("Worker{}ConsoleOutputError.txt", n),
        };
        self.logs_dir.join(name)
    }

    /// Directory holding in-progress output markers used to clean up partial outputs after a crash.
    pub fn pending_outputs_dir(&self) -> PathBuf {
        self.logs_dir.join("pending_outputs")
    }
}

pub fn norm_path_key(s: &str) -> String {
    let mut t = s.replace('/', "\\").to_lowercase();
    while t.len() > 1 && t.ends_with('\\') {
        t.pop();
    }
    t
}

/// Remove empty directories starting at `dir` and walking upward, but never remove
/// any of the configured roots themselves.
pub fn prune_empty_dirs(dir: &Path, roots: &[String]) {
    let norm_roots: Vec<String> = roots.iter().map(|r| norm_path_key(r)).filter(|r| !r.is_empty()).collect();
    let mut cur = dir.to_path_buf();
    loop {
        let cur_norm = norm_path_key(&cur.to_string_lossy());
        if norm_roots.iter().any(|r| *r == cur_norm) {
            break;
        }
        let inside = norm_roots.iter().any(|r| cur_norm.starts_with(&format!("{}\\", r)));
        if !inside {
            break;
        }
        if std::fs::remove_dir(&cur).is_err() {
            break;
        }
        match cur.parent() {
            Some(p) => cur = p.to_path_buf(),
            None => break,
        }
    }
}

const BIN_NAMES: [&str; 3] = ["HandBrakeCLI.exe", "ffmpeg.exe", "ffprobe.exe"];

/// Resolve the three external binaries.
/// Search order: HBB_BIN_DIR env var -> exe dir -> exe dir/bin -> CARGO_MANIFEST_DIR/bin.
pub fn resolve_binaries(exe_dir: &Path) -> Result<Binaries, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(v) = std::env::var("HBB_BIN_DIR") {
        if !v.trim().is_empty() {
            candidates.push(PathBuf::from(v));
        }
    }
    if !exe_dir.as_os_str().is_empty() {
        candidates.push(exe_dir.to_path_buf());
        candidates.push(exe_dir.join("bin"));
    }
    candidates.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("bin"));
    resolve_in_candidates(&candidates)
}

fn resolve_in_candidates(candidates: &[PathBuf]) -> Result<Binaries, String> {
    let mut missing_lines: Vec<String> = Vec::new();
    for dir in candidates {
        let hb = dir.join(BIN_NAMES[0]);
        let ff = dir.join(BIN_NAMES[1]);
        let fp = dir.join(BIN_NAMES[2]);
        if hb.is_file() && ff.is_file() && fp.is_file() {
            return Ok(Binaries { handbrake: hb, ffmpeg: ff, ffprobe: fp });
        }
        let missing: Vec<&str> = BIN_NAMES.iter().copied().filter(|n| !dir.join(n).is_file()).collect();
        missing_lines.push(format!("missing {} in {}", missing.join(", "), dir.display()));
    }
    Err(format!(
        "HandBrakeCLI.exe / ffmpeg.exe / ffprobe.exe not found. {}",
        missing_lines.join(" | ")
    ))
}

/// Directory where missing helper binaries should be installed: the first candidate directory
/// (same order as `resolve_binaries`) that already contains at least one of the three binaries;
/// when none does, the directory of the running executable.
pub fn install_target_dir(paths: &Paths) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(v) = std::env::var("HBB_BIN_DIR") {
        if !v.trim().is_empty() {
            candidates.push(PathBuf::from(v.trim()));
        }
    }
    if !paths.exe_dir.as_os_str().is_empty() {
        candidates.push(paths.exe_dir.clone());
        candidates.push(paths.exe_dir.join("bin"));
    }
    select_existing_bin_dir(&candidates).unwrap_or_else(|| paths.exe_dir.clone())
}

/// First candidate directory that already holds at least one of the three binaries.
fn select_existing_bin_dir(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|dir| BIN_NAMES.iter().any(|n| dir.join(n).is_file()))
        .cloned()
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

/// Legacy `getDateNow()` format: `dd-MonthName-yyyy` (e.g. `28-December-2026`).
pub fn date_legacy(now: &DateTime<Local>) -> String {
    let m = MONTHS[(now.month() as usize).saturating_sub(1).min(11)];
    format!("{:02}-{}-{}", now.day(), m, now.year())
}

/// Legacy `getTimeNow()` format: `HH:MM:SS`.
pub fn time_legacy(now: &DateTime<Local>) -> String {
    format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn date_and_time_formats_match_legacy() {
        let t = Local.with_ymd_and_hms(2026, 12, 28, 9, 5, 7).unwrap();
        assert_eq!(date_legacy(&t), "28-December-2026");
        assert_eq!(time_legacy(&t), "09:05:07");
    }

    #[test]
    fn js_reference_month_day() {
        // unpadded month name list sanity: March is index 2
        let t = Local.with_ymd_and_hms(2026, 3, 1, 0, 0, 0).unwrap();
        assert_eq!(date_legacy(&t), "01-March-2026");
    }

    #[test]
    fn log_kind_paths_are_under_logs_dir() {
        let p = Paths::with_data_dir(PathBuf::from(r"C:\tmp\hbb"));
        assert_eq!(p.log(LogKind::Master), Path::new(r"C:\tmp\hbb\Logs\MasterLog.txt"));
        assert_eq!(p.log(LogKind::WorkerConsole(3)), Path::new(r"C:\tmp\hbb\Logs\Worker3ConsoleOutput.txt"));
        assert_eq!(p.log(LogKind::Skipped), Path::new(r"C:\tmp\hbb\Logs\skippedFileList.txt"));
        assert_eq!(p.log(LogKind::FailedArchive), Path::new(r"C:\tmp\hbb\Logs\failedFiles.json"));
    }

    #[test]
    fn resolve_binaries_error_names_the_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path().join("app");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::write(exe_dir.join("HandBrakeCLI.exe"), b"x").unwrap();
        let err = resolve_in_candidates(&[exe_dir.clone()]).unwrap_err();
        assert!(err.contains("missing ffmpeg.exe, ffprobe.exe in"), "unexpected error: {}", err);
        assert!(!err.contains("missing HandBrakeCLI.exe"), "unexpected error: {}", err);
    }

    #[test]
    fn install_target_dir_prefers_directory_with_existing_binary() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path().join("app");
        let sub = exe_dir.join("bin");
        std::fs::create_dir_all(&sub).unwrap();
        let cands = vec![exe_dir.clone(), sub.clone()];
        assert_eq!(select_existing_bin_dir(&cands), None);
        // partial binaries in exe_dir\bin -> install there so all three end up together
        std::fs::write(sub.join("ffmpeg.exe"), b"x").unwrap();
        assert_eq!(select_existing_bin_dir(&cands), Some(sub.clone()));
        // earlier candidate in the search order wins
        std::fs::write(exe_dir.join("HandBrakeCLI.exe"), b"x").unwrap();
        assert_eq!(select_existing_bin_dir(&cands), Some(exe_dir));
    }
}
