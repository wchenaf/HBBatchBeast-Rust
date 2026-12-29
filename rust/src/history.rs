use crate::folder_key::folder_key_for;
use crate::hash::{fingerprint_file, FINGERPRINT_KIND};
use crate::logging::Logger;
use crate::manifests::{read_path_lines, ManifestStore};
use crate::paths::{LogKind, Paths};
use crate::probe::MediaFacts;
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn default_schema() -> u32 {
    2
}

/// Probed characteristics of the original source file (kept after replacement deletes it).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OriginalFacts {
    pub codec_name: Option<String>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub pix_fmt: Option<String>,
    pub field_order: Option<String>,
    pub is_interlaced: bool,
    pub color_space: Option<String>,
    pub is_hdr: bool,
    pub duration_secs: Option<f64>,
    pub bit_rate_bps: Option<u64>,
    pub frame_rate: f64,
    pub audio_codecs: Vec<String>,
}

impl OriginalFacts {
    pub fn from_media(facts: &MediaFacts) -> OriginalFacts {
        OriginalFacts {
            codec_name: facts.codec_name.clone(),
            width: facts.width,
            height: facts.height,
            pix_fmt: facts.pix_fmt.clone(),
            field_order: facts.field_order.clone(),
            is_interlaced: facts.is_interlaced,
            color_space: facts.color_space.clone(),
            is_hdr: facts.is_hdr,
            duration_secs: facts.duration_secs,
            bit_rate_bps: facts.bit_rate_bps,
            frame_rate: facts.fps,
            audio_codecs: facts.audio_codecs.clone(),
        }
    }
}

/// Encoder configuration and effective command used for a conversion.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ConversionConfig {
    pub engine: String,
    pub preset: String,
    pub command: String,
    pub auto_params: String,
    pub container: String,
    pub replace_original_smaller: bool,
    pub replace_original_always: bool,
    pub delete_source_files: bool,
    pub temp_toggle: bool,
    pub auto_hw_decoding: bool,
    pub auto_deinterlace: bool,
}

/// One conversion record (live or backfill), stored as one JSON line in
/// `Logs/conversionHistory.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ConversionRecord {
    pub schema: u32,
    pub record_kind: String,
    pub time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_mtime: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<u32>,
    pub result: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, alias = "bangou")]
    pub folder: String,
    #[serde(default, alias = "bangou_source")]
    pub folder_source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<OriginalFacts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_fingerprint_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_marked_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<ConversionConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_final: Option<String>,
    pub output_path: String,
    pub output_name: String,
    pub output_size_bytes: u64,
    pub output_fingerprint: Option<String>,
    pub fingerprint_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_fingerprint_error: Option<String>,
}

impl Default for ConversionRecord {
    fn default() -> Self {
        ConversionRecord {
            schema: default_schema(),
            record_kind: "conversion".into(),
            time: String::new(),
            file_mtime: None,
            worker: None,
            result: String::new(),
            reason: None,
            error: None,
            folder: String::new(),
            folder_source: String::new(),
            original_path: None,
            original_name: None,
            original_size_bytes: None,
            original: None,
            original_fingerprint: None,
            original_fingerprint_error: None,
            original_marked_path: None,
            config: None,
            destination_path: None,
            destination_final: None,
            output_path: String::new(),
            output_name: String::new(),
            output_size_bytes: 0,
            output_fingerprint: None,
            fingerprint_kind: FINGERPRINT_KIND.to_string(),
            output_fingerprint_error: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackfillSummary {
    pub total: usize,
    pub recorded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CleanupSummary {
    pub renamed: usize,
    pub conflicts: usize,
    pub failed: usize,
    pub cleared_skipped: usize,
}

/// Append one record as a compact JSON line (creates the file if missing).
pub fn append_record(paths: &Paths, record: &ConversionRecord) -> Result<(), String> {
    let path = paths.log(LogKind::History);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut line = serde_json::to_string(record).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut file = OpenOptions::new().create(true).append(true).open(&path).map_err(|e| e.to_string())?;
    file.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// Load all valid records; malformed lines are ignored so one bad line never breaks scans.
pub fn load_records(paths: &Paths) -> Vec<ConversionRecord> {
    let path = paths.log(LogKind::History);
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    let reader = BufReader::new(file);
    let mut out = Vec::new();
    for line in reader.lines().flatten() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(rec) = serde_json::from_str::<ConversionRecord>(trimmed) {
            out.push(rec);
        }
    }
    out
}

/// Lookup table for recognizing previously recorded conversion outputs during a scan.
/// Name+folder identity matching applies only to outputs moved into source trees
/// (`original_replaced` / `backfilled`).
#[derive(Clone, Debug, Default)]
pub struct HistoryIndex {
    exact_paths: HashSet<String>,
    name_sizes: HashMap<String, HashSet<u64>>,
    folder_sizes: HashMap<String, HashSet<u64>>,
}

impl HistoryIndex {
    pub fn from_records(records: &[ConversionRecord]) -> HistoryIndex {
        let mut idx = HistoryIndex::default();
        for rec in records {
            if !matches!(rec.result.as_str(), "original_replaced" | "original_not_replaced" | "success" | "backfilled") {
                continue;
            }
            if rec.output_path.is_empty() {
                continue;
            }
            idx.exact_paths.insert(rec.output_path.to_lowercase());
            let moved_to_source = matches!(rec.result.as_str(), "original_replaced" | "backfilled");
            if moved_to_source && !rec.output_name.is_empty() {
                idx.name_sizes
                    .entry(rec.output_name.to_lowercase())
                    .or_default()
                    .insert(rec.output_size_bytes);
            }
            if moved_to_source && !rec.folder.is_empty() {
                idx.folder_sizes
                    .entry(rec.folder.to_lowercase())
                    .or_default()
                    .insert(rec.output_size_bytes);
            }
        }
        idx
    }

    pub fn load(paths: &Paths) -> HistoryIndex {
        HistoryIndex::from_records(&load_records(paths))
    }

    /// True when a scanned file is a recorded conversion output: exact path first,
    /// then (name,size), then (folder,size) for outputs moved back into source trees.
    pub fn matches_scanned_output(&self, full_path: &str, file_name: &str, folder: &str) -> bool {
        if self.exact_paths.contains(&full_path.to_lowercase()) {
            return true;
        }
        let name_key = file_name.to_lowercase();
        let folder_key = folder.to_lowercase();
        let has_name = self.name_sizes.contains_key(&name_key);
        let has_folder = !folder_key.is_empty() && self.folder_sizes.contains_key(&folder_key);
        if !has_name && !has_folder {
            return false;
        }
        let size = match std::fs::metadata(Path::new(full_path)) {
            Ok(md) => md.len(),
            Err(_) => return false,
        };
        if has_name && self.name_sizes.get(&name_key).map(|s| s.contains(&size)).unwrap_or(false) {
            return true;
        }
        if has_folder && self.folder_sizes.get(&folder_key).map(|s| s.contains(&size)).unwrap_or(false) {
            return true;
        }
        false
    }
}

// ---------- shared history roots / walker ----------

fn root_of_path(p: &str) -> Option<String> {
    let norm = p.trim().replace('/', "\\");
    let bytes = norm.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return None;
    }
    let rest = &norm[3..];
    let end = rest.find('\\').unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let root = format!("{}\\{}", &norm[..2], &rest[..end]);
    let lower = root.to_lowercase();
    // Never walk system/user profile root folders derived from arbitrary replaced-list paths.
    if lower == "c:\\users" || lower == "c:\\windows" {
        return None;
    }
    Some(root)
}

/// Distinct history roots: configured source folders + top-level folders seen in
/// `originalFileReplacedList.txt` (e.g. `D:\Converted`, `E:\Archive`).
pub fn discover_history_roots(paths: &Paths, config_sources: &[String]) -> Vec<String> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for s in config_sources {
        let r = s.trim().trim_end_matches(['\\', '/']);
        if !r.is_empty() {
            map.entry(r.to_lowercase()).or_insert_with(|| r.to_string());
        }
    }
    for line in read_path_lines(&paths.log(LogKind::Replaced)) {
        if let Some(root) = root_of_path(&line) {
            map.entry(root.to_lowercase()).or_insert(root);
        }
    }
    map.into_values().collect()
}

fn walk_dir(dir: &Path, visited: &mut HashSet<String>, out: &mut Vec<PathBuf>) {
    let key = dir.to_string_lossy().to_lowercase();
    if !visited.insert(key) {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let ft = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk_dir(&p, visited, out);
        } else if ft.is_file() {
            out.push(p);
        }
    }
}

fn collect_files_under(roots: &[String]) -> Vec<PathBuf> {
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    for r in roots {
        walk_dir(Path::new(r), &mut visited, &mut out);
    }
    out
}

fn stem_lower(file_name: &str) -> String {
    let pos = file_name.rfind('.');
    let stem = match pos {
        Some(i) => &file_name[..i],
        None => file_name,
    };
    stem.to_lowercase()
}

fn ext_lower(file_name: &str) -> String {
    match file_name.rfind('.') {
        Some(i) => file_name[i + 1..].to_lowercase(),
        None => String::new(),
    }
}

fn is_video_ext(file_name: &str) -> bool {
    matches!(
        ext_lower(file_name).as_str(),
        "mp4" | "mkv" | "mov" | "m4v" | "mpg" | "mpeg" | "avi" | "flv" | "webm" | "wmv" | "vob" | "evo" | "mts" | "m2ts" | "ts" | "iso"
    )
}

pub(crate) fn mtime_rfc3339(path: &Path) -> Option<String> {
    let md = std::fs::metadata(path).ok()?;
    let st = md.modified().ok()?;
    Some(DateTime::<Utc>::from(st).with_timezone(&Local).to_rfc3339())
}

fn build_backfill_record(path: &Path, roots: &[String]) -> Result<ConversionRecord, String> {
    let md = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !md.is_file() {
        return Err("not a file".to_string());
    }
    let output_path = path.to_string_lossy().to_string();
    let output_name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| output_path.clone());
    let fingerprint = fingerprint_file(path).map_err(|e| e.to_string())?;
    let (folder, folder_source) = folder_key_for(&output_path, roots);
    let mut rec = ConversionRecord::default();
    rec.schema = default_schema();
    rec.record_kind = "backfill".into();
    rec.time = Local::now().to_rfc3339();
    rec.file_mtime = mtime_rfc3339(path);
    rec.result = "backfilled".into();
    rec.folder = folder;
    rec.folder_source = folder_source.to_string();
    rec.output_path = output_path;
    rec.output_name = output_name;
    rec.output_size_bytes = md.len();
    rec.output_fingerprint = Some(fingerprint);
    rec.fingerprint_kind = FINGERPRINT_KIND.to_string();
    Ok(rec)
}

// ---------- one-time backfill ----------

/// Backfill records for all existing converted outputs across history roots.
/// Resumable/idempotent: existing output_path entries with a fingerprint are skipped;
/// read/fingerprint failures are not written and will be retried on the next run.
pub fn backfill_history<F>(logger: &Logger, config_sources: &[String], progress: F) -> BackfillSummary
where
    F: Fn(usize, usize) + Sync,
{
    let start = Instant::now();
    let paths = &logger.paths;
    let roots = discover_history_roots(paths, config_sources);
    let mut candidates: BTreeMap<String, PathBuf> = BTreeMap::new();
    // 1) existing files referenced by the legacy replaced list
    for line in read_path_lines(&paths.log(LogKind::Replaced)) {
        let p = PathBuf::from(&line);
        if !p.is_file() {
            continue;
        }
        if let Some(name) = p.file_name().and_then(|f| f.to_str()) {
            if !is_video_ext(name) || stem_lower(name).ends_with("_av1x") {
                continue;
            }
        }
        candidates.entry(line.to_lowercase()).or_insert(p);
    }
    // 2) walk history roots for `*_av1.<video ext>` outputs
    for p in collect_files_under(&roots) {
        let name = match p.file_name().and_then(|f| f.to_str()) {
            Some(n) => n,
            None => continue,
        };
        if !is_video_ext(name) {
            continue;
        }
        let stem = stem_lower(name);
        if stem.ends_with("_av1x") || !stem.ends_with("_av1") {
            continue;
        }
        let s = p.to_string_lossy().to_string();
        candidates.entry(s.to_lowercase()).or_insert(p);
    }
    let candidates: Vec<PathBuf> = candidates.into_values().collect();
    let total = candidates.len();

    let existing: HashSet<String> = load_records(paths)
        .into_iter()
        .filter(|r| r.output_fingerprint.as_deref().map(|s| !s.is_empty()).unwrap_or(false))
        .map(|r| r.output_path.to_lowercase())
        .collect();
    let skipped = candidates.iter().filter(|p| existing.contains(&p.to_string_lossy().to_lowercase())).count();
    let to_process: Vec<&PathBuf> = candidates
        .iter()
        .filter(|p| !existing.contains(&p.to_string_lossy().to_lowercase()))
        .collect();

    if to_process.is_empty() {
        if total > 0 {
            progress(total, total);
        }
        return BackfillSummary { total, recorded: 0, skipped, failed: 0, elapsed_ms: start.elapsed().as_millis() as u64 };
    }

    let history_path = paths.log(LogKind::History);
    if let Some(parent) = history_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = match OpenOptions::new().create(true).append(true).open(&history_path) {
        Ok(f) => f,
        Err(e) => {
            logger.console(&format!("Backfill failed: cannot open conversionHistory.jsonl: {}", e));
            return BackfillSummary { total, recorded: 0, skipped, failed: to_process.len(), elapsed_ms: start.elapsed().as_millis() as u64 };
        }
    };
    let writer = Mutex::new(file);
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let recorded = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let last_emit = Mutex::new(Instant::now());
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8).max(1);
    let process_total = to_process.len();

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= process_total {
                    break;
                }
                let path = to_process[i];
                match build_backfill_record(path, &roots) {
                    Ok(rec) => match serde_json::to_string(&rec) {
                        Ok(mut line) => {
                            line.push('\n');
                            match writer.lock().unwrap().write_all(line.as_bytes()) {
                                Ok(_) => {
                                    recorded.fetch_add(1, Ordering::SeqCst);
                                }
                                Err(e) => {
                                    failed.fetch_add(1, Ordering::SeqCst);
                                    let mut errs = errors.lock().unwrap();
                                    if errs.len() < 50 {
                                        errs.push(format!("{} write failed: {}", path.display(), e));
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            failed.fetch_add(1, Ordering::SeqCst);
                            let mut errs = errors.lock().unwrap();
                            if errs.len() < 50 {
                                errs.push(format!("{} serialize failed: {}", path.display(), e));
                            }
                        }
                    },
                    Err(e) => {
                        failed.fetch_add(1, Ordering::SeqCst);
                        let mut errs = errors.lock().unwrap();
                        if errs.len() < 50 {
                            errs.push(format!("{}: {}", path.display(), e));
                        }
                    }
                }
                let d = done.fetch_add(1, Ordering::SeqCst) + 1;
                let should_emit = if d == process_total || d % 50 == 0 {
                    true
                } else {
                    let mut last = last_emit.lock().unwrap();
                    if last.elapsed() >= Duration::from_millis(500) {
                        *last = Instant::now();
                        true
                    } else {
                        false
                    }
                };
                if should_emit {
                    progress(skipped + d, total);
                }
            });
        }
    });

    let failed_n = failed.load(Ordering::SeqCst);
    let recorded_n = recorded.load(Ordering::SeqCst);
    {
        let errs = errors.lock().unwrap();
        for e in errs.iter() {
            logger.console(&format!("Backfill item failed: {}", e));
        }
    }
    if failed_n > 0 {
        logger.console(&format!("Backfill complete with failures: failed {}", failed_n));
    }
    BackfillSummary {
        total,
        recorded: recorded_n,
        skipped,
        failed: failed_n,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

// ---------- one-time `_av1x` cleanup ----------

/// Remove every `_av1x` suffix across history roots (conflict-safe, mapping backup
/// written before renames) and clear skippedFileList.txt.
pub fn cleanup_av1x(
    logger: &Logger,
    manifest: &ManifestStore,
    backup_file: Option<&Path>,
    config_sources: &[String],
) -> CleanupSummary {
    let paths = &logger.paths;
    let roots = discover_history_roots(paths, config_sources);
    let files = collect_files_under(&roots);
    let mut ops: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut conflicts = 0usize;
    for file in files {
        let name = match file.file_name().and_then(|f| f.to_str()) {
            Some(n) => n,
            None => continue,
        };
        let (stem, ext_part) = match name.rfind('.') {
            Some(pos) => (&name[..pos], &name[pos..]),
            None => (name, ""),
        };
        let lower = stem.to_lowercase();
        if !lower.ends_with("_av1x") || stem.len() <= 5 {
            continue;
        }
        let new_stem = &stem[..stem.len() - 5];
        let new_name = format!("{}{}", new_stem, ext_part);
        let new_path = file.parent().map(|p| p.join(&new_name)).unwrap_or_else(|| PathBuf::from(&new_name));
        if new_path.exists() {
            conflicts += 1;
            logger.console(&format!("_av1x cleanup conflict, kept {} (target exists: {})", file.display(), new_path.display()));
            continue;
        }
        ops.push((file, new_path));
    }
    if let Some(bp) = backup_file {
        if let Some(parent) = bp.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut text = String::new();
        for (old, new) in &ops {
            text.push_str(&format!("{}\t{}\n", old.display(), new.display()));
        }
        if let Err(e) = std::fs::write(bp, text) {
            logger.console(&format!("_av1x cleanup aborted: cannot write backup {}: {}", bp.display(), e));
            return CleanupSummary { renamed: 0, conflicts, failed: ops.len(), cleared_skipped: 0 };
        }
    }
    let mut renamed = 0usize;
    let mut failed = 0usize;
    for (old, new) in ops {
        match std::fs::rename(&old, &new) {
            Ok(_) => {
                renamed += 1;
                logger.console(&format!("Removed _av1x: {} -> {}", old.display(), new.display()));
            }
            Err(e) => {
                failed += 1;
                logger.console(&format!("_av1x cleanup rename failed: {} -> {} ({})", old.display(), new.display(), e));
            }
        }
    }
    let cleared_skipped = manifest.clear_skipped();
    if cleared_skipped > 0 {
        logger.console(&format!("Cleared skippedFileList entries: {}", cleared_skipped));
    }
    CleanupSummary { renamed, conflicts, failed, cleared_skipped }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Paths, Logger) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        paths.ensure_layout();
        let logger = Logger::new(paths.clone(), None);
        (dir, paths, logger)
    }

    fn sample_record(output_path: &str, output_name: &str, result: &str, size: u64) -> ConversionRecord {
        let mut rec = ConversionRecord::default();
        rec.schema = 2;
        rec.record_kind = "conversion".into();
        rec.time = "2026-12-28T20:00:00+08:00".into();
        rec.worker = Some(1);
        rec.result = result.into();
        rec.folder = "MovieA".into();
        rec.folder_source = "folder".into();
        rec.original_path = Some(r"G:\src\foo.mp4".into());
        rec.original_name = Some("foo.mp4".into());
        rec.original_size_bytes = Some(100);
        rec.original = Some(OriginalFacts::from_media(&MediaFacts::default()));
        rec.original_fingerprint = Some("a".repeat(16));
        rec.config = Some(ConversionConfig {
            engine: "HandBrakeCLI".into(),
            preset: "-Z \"AV1\"".into(),
            command: "\"HandBrakeCLI.exe\" -i foo.mp4".into(),
            auto_params: "nvdec=on; decomb=off:progressive".into(),
            container: ".mkv".into(),
            replace_original_smaller: true,
            replace_original_always: false,
            delete_source_files: false,
            temp_toggle: false,
            auto_hw_decoding: true,
            auto_deinterlace: true,
        });
        rec.destination_path = Some(r"C:\dst\foo_av1.mkv".into());
        rec.destination_final = Some(String::new());
        rec.output_path = output_path.into();
        rec.output_name = output_name.into();
        rec.output_size_bytes = size;
        rec.output_fingerprint = Some("0123456789abcdef".into());
        rec.fingerprint_kind = FINGERPRINT_KIND.into();
        rec
    }

    #[test]
    fn append_and_load_round_trip_ignores_bad_lines() {
        let (_d, p, _l) = fixture();
        let rec = sample_record(r"G:\src\foo_av1.mkv", "foo_av1.mkv", "original_replaced", 42);
        append_record(&p, &rec).unwrap();
        let backfill_path = r"C:\dst\bar_av1.mkv";
        let mut bf = ConversionRecord::default();
        bf.record_kind = "backfill".into();
        bf.result = "backfilled".into();
        bf.folder = String::new();
        bf.time = "2026-12-28T21:00:00+08:00".into();
        bf.output_path = backfill_path.into();
        bf.output_name = "bar_av1.mkv".into();
        bf.output_size_bytes = 7;
        bf.output_fingerprint = Some("fedcba9876543210".into());
        append_record(&p, &bf).unwrap();
        let f = p.log(LogKind::History);
        let mut text = std::fs::read_to_string(&f).unwrap();
        text.push_str("not json\n\n");
        std::fs::write(&f, text).unwrap();
        let loaded = load_records(&p);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0], rec);
        assert_eq!(loaded[1].record_kind, "backfill");
        assert!(loaded[1].original.is_none());
        let raw = std::fs::read_to_string(&f).unwrap();
        let first = raw.lines().next().unwrap();
        assert!(!first.contains('\n') && first.contains("\"folder\":\"MovieA\""));
        // backfill line omits optional null fields
        let second = raw.lines().nth(1).unwrap();
        assert!(second.contains("\"record_kind\":\"backfill\""));
        assert!(!second.contains("\"original\""));
    }

    #[test]
    fn legacy_bangou_records_still_load_as_folder() {
        let line = r#"{"schema":1,"record_kind":"backfill","result":"backfilled","bangou":"MIDA-200","bangou_source":"filename","output_path":"G:\\old\\x.mkv","output_name":"x.mkv","output_size_bytes":3}"#;
        let rec: ConversionRecord = serde_json::from_str(line).unwrap();
        assert_eq!(rec.folder, "MIDA-200");
        assert_eq!(rec.folder_source, "filename");
        // new records serialize folder/folder_source, not bangou
        let new_line = serde_json::to_string(&rec).unwrap();
        assert!(new_line.contains("\"folder\":\"MIDA-200\""));
        assert!(!new_line.contains("\"bangou\""));
    }

    #[test]
    fn history_index_matches_path_name_and_folder_only_for_moved_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let moved = dir.path().join("newfolder").join("foo_av1.mkv");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::write(&moved, b"0123456789").unwrap();
        let moved_s = moved.to_string_lossy().to_string();
        let rec_replaced = sample_record(r"G:\oldfolder\foo_av1.mkv", "foo_av1.mkv", "original_replaced", 10);
        let rec_backfill = sample_record(r"G:\other\foo_av1.mkv", "foo_av1.mkv", "backfilled", 10);
        let rec_success = sample_record(r"G:\other\bar_av1.mkv", "bar_av1.mkv", "success", 10);
        let rec_not_replaced = sample_record(r"G:\other\baz_av1.mkv", "baz_av1.mkv", "original_not_replaced", 10);
        let idx = HistoryIndex::from_records(&[rec_replaced, rec_backfill, rec_success, rec_not_replaced]);
        // exact path case-insensitive for any recorded output
        assert!(idx.matches_scanned_output(r"g:\OLDfolder\FOO_AV1.MKV", "foo_av1.mkv", ""));
        // name+size / folder+size match after folder rename for moved outputs
        assert!(idx.matches_scanned_output(&moved_s, "foo_av1.mkv", ""));
        assert!(idx.matches_scanned_output(&moved_s, "renamed.mkv", "MovieA"));
        // success / original_not_replaced outputs must not match by name/folder
        assert!(!idx.matches_scanned_output(&dir.path().join("bar_av1.mkv").to_string_lossy(), "bar_av1.mkv", "MovieA"));
        assert!(!idx.matches_scanned_output(&dir.path().join("baz_av1.mkv").to_string_lossy(), "baz_av1.mkv", "MovieA"));
        // different size does not match
        std::fs::write(&moved, b"different-size").unwrap();
        assert!(!idx.matches_scanned_output(&moved_s, "foo_av1.mkv", "MovieA"));
        // error records (even with a partial output path) must not mark a file as converted
        let mut err_rec = sample_record(&moved.to_string_lossy(), "foo_av1.mkv", "error", 15);
        err_rec.reason = Some("encoder_exit_nonzero".into());
        err_rec.error = Some("ffmpeg failed".into());
        let idx_err = HistoryIndex::from_records(&[err_rec]);
        assert!(!idx_err.matches_scanned_output(&moved_s, "foo_av1.mkv", ""));
    }

    #[test]
    fn discover_roots_merges_configured_sources_and_replaced_prefixes() {
        let (_d, p, _l) = fixture();
        let replaced = p.log(LogKind::Replaced);
        std::fs::write(&replaced, "D:\\Converted\\a\\b_av1.mkv\nE:\\Archive\\x_av1.mkv\nd:/Movies/y_av1.mkv\nnot-a-path\n").unwrap();
        let roots = discover_history_roots(&p, &["D:\\Movies".to_string(), "D:\\Extra\\".to_string()]);
        assert_eq!(roots.len(), 4);
        let lower: Vec<String> = roots.iter().map(|r| r.to_lowercase()).collect();
        assert!(lower.contains(&"d:\\converted".to_string()));
        assert!(lower.contains(&"e:\\archive".to_string()));
        assert!(lower.contains(&"d:\\movies".to_string()));
        assert!(lower.contains(&"d:\\extra".to_string()));
    }

    #[test]
    fn backfill_collects_candidates_and_is_idempotent() {
        let (dir, p, logger) = fixture();
        let src = dir.path().join("src");
        let other = dir.path().join("collected");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(src.join("MIDA-200_av1.mkv"), b"converted output one").unwrap();
        std::fs::write(src.join("sub").join("FC2-PPV-1234567_av1.mkv"), b"converted output two").unwrap();
        std::fs::write(src.join("MIDA-201_av1x.mkv"), b"marked original").unwrap();
        std::fs::write(src.join("MIDA-202_av1.srt"), b"subtitle").unwrap();
        std::fs::write(src.join("original.mp4"), b"plain original").unwrap();
        let listed = other.join("ABC-123_av1.mkv");
        std::fs::write(&listed, b"listed output").unwrap();
        std::fs::write(p.log(LogKind::Replaced), format!("{}\n{}\n", listed.display(), other.join("missing_av1.mkv").display())).unwrap();
        let cfg = vec![src.to_string_lossy().to_string(), other.to_string_lossy().to_string()];
        let calls = Mutex::new(Vec::new());
        let sum = backfill_history(&logger, &cfg, |d, t| calls.lock().unwrap().push((d, t)));
        assert_eq!(sum.total, 3, "summary {:?}", sum);
        assert_eq!(sum.recorded, 3);
        assert_eq!(sum.skipped, 0);
        assert_eq!(sum.failed, 0);
        assert!(!calls.lock().unwrap().is_empty());
        let recs = load_records(&p);
        assert_eq!(recs.len(), 3);
        for rec in &recs {
            assert_eq!(rec.record_kind, "backfill");
            assert_eq!(rec.result, "backfilled");
            assert!(rec.original.is_none() && rec.config.is_none());
            assert_eq!(rec.fingerprint_kind, FINGERPRINT_KIND);
            let fp = rec.output_fingerprint.clone().unwrap();
            assert_eq!(fp.len(), 16);
            assert_eq!(fp, fingerprint_file(Path::new(&rec.output_path)).unwrap());
        }
        let mida = recs.iter().find(|r| r.output_name == "MIDA-200_av1.mkv").unwrap();
        // directly under a configured root -> ungrouped
        assert_eq!(mida.folder, "");
        assert_eq!(mida.folder_source, "");
        let fc2 = recs.iter().find(|r| r.output_name == "FC2-PPV-1234567_av1.mkv").unwrap();
        assert_eq!(fc2.folder, "sub");
        assert_eq!(fc2.folder_source, "folder");
        let abc = recs.iter().find(|r| r.output_name == "ABC-123_av1.mkv").unwrap();
        assert_eq!(abc.folder, "");
        assert_eq!(abc.folder_source, "");

        // idempotent rerun
        let sum2 = backfill_history(&logger, &cfg, |_, _| {});
        assert_eq!(sum2.total, 3);
        assert_eq!(sum2.recorded, 0);
        assert_eq!(sum2.skipped, 3);
        assert_eq!(load_records(&p).len(), 3);
        assert!(build_backfill_record(&dir.path().join("nope.mkv"), &[]).is_err());
    }

    #[test]
    fn cleanup_renames_av1x_strips_backup_and_clears_skipped() {
        let (dir, p, logger) = fixture();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let a = src.join("foo_av1x.mp4");
        let b = src.join("bar_av1x.mkv");
        let c = src.join("ok.mp4");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        std::fs::write(&c, b"c").unwrap();
        // conflict: target exists
        let conflict_old = src.join("dup_av1x.mp4");
        let conflict_new = src.join("dup.mp4");
        std::fs::write(&conflict_old, b"old").unwrap();
        std::fs::write(&conflict_new, b"new").unwrap();
        let store = ManifestStore::load(&p);
        store.add_skipped(&c.to_string_lossy());
        store.add_skipped(&a.to_string_lossy());
        assert_eq!(store.skipped_list().len(), 2);
        let backup = dir.path().join("backup").join("av1x_cleanup.tsv");
        let cfg = vec![src.to_string_lossy().to_string()];
        let sum = cleanup_av1x(&logger, &store, Some(&backup), &cfg);
        assert_eq!(sum.renamed, 2);
        assert_eq!(sum.conflicts, 1);
        assert_eq!(sum.failed, 0);
        assert_eq!(sum.cleared_skipped, 2);
        assert!(src.join("foo.mp4").exists());
        assert!(!a.exists());
        assert!(src.join("bar.mkv").exists());
        assert!(!b.exists());
        assert!(!src.join("dup.mp4").exists() || std::fs::read(src.join("dup.mp4")).unwrap() == b"new");
        assert!(conflict_old.exists());
        assert!(c.exists());
        assert!(store.skipped_list().is_empty());
        assert_eq!(std::fs::read_to_string(p.log(LogKind::Skipped)).unwrap(), "");
        let map = std::fs::read_to_string(&backup).unwrap();
        assert_eq!(map.lines().count(), 2);
        assert!(map.contains("foo_av1x.mp4"));
        let log = std::fs::read_to_string(p.log(LogKind::Master)).unwrap();
        assert!(log.contains("Removed _av1x:"));
        assert!(log.contains("Cleared skippedFileList entries: 2"));
        // second run idempotent
        let sum2 = cleanup_av1x(&logger, &store, None, &cfg);
        assert_eq!(sum2.renamed, 0);
        assert_eq!(sum2.conflicts, 1);
        assert_eq!(sum2.cleared_skipped, 0);
    }
}
