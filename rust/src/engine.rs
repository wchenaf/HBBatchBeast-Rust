use crate::autoparams::{self, AutoFlags, AutoPlan, EngineKind};
use crate::folder_key::folder_key_for;
use crate::command::{self, CommandSpec};
use crate::config::FormState;
use crate::hash::{self, FINGERPRINT_KIND};
use crate::history::{self, ConversionConfig, ConversionRecord, OriginalFacts};
use crate::logging::{conversion_line, emit, error_log_text, scans_line, Logger};
use crate::manifests::ManifestStore;
use crate::paths::{Binaries, LogKind, Paths};
use crate::probe::{self, js_to_string, ProbeResult};
use crate::queue::{self, QueueItem};
use crate::validate::{ModeKind, ValidatedJob};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Scanning,
    Scanned,
    Running,
    Paused,
    Finished,
}

impl Phase {
    pub fn as_str(&self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Scanning => "scanning",
            Phase::Scanned => "scanned",
            Phase::Running => "running",
            Phase::Paused => "paused",
            Phase::Finished => "finished",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuntimeSettings {
    pub auto_hw_decoding: bool,
    pub auto_deinterlace: bool,
    pub copy_filtered_files: bool,
    pub replace_smaller: bool,
    pub replace_always: bool,
    pub delete_source_files: bool,
    pub custom_bat_path: String,
    pub handbrake_mode: bool,
    pub ffmpeg_mode: bool,
    pub temp_toggle: bool,
    pub run_priority: bool,
    pub save_worker_logs: bool,
    pub repair_attempt: bool,
    pub crf_repair_value: String,
    pub move_corrupt: bool,
    pub corrupt_dir: String,
    pub min_size_on: bool,
    pub min_size_mb: f64,
    pub max_size_on: bool,
    pub max_size_mb: f64,
    pub include_filter: String,
    pub exclude_filter: String,
    pub include_any: bool,
    pub include_all: bool,
    pub exclude_any: bool,
    pub exclude_all: bool,
    pub copy_srt: bool,
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        RuntimeSettings {
            auto_hw_decoding: true,
            auto_deinterlace: true,
            copy_filtered_files: false,
            replace_smaller: false,
            replace_always: false,
            delete_source_files: false,
            custom_bat_path: String::new(),
            handbrake_mode: true,
            ffmpeg_mode: false,
            temp_toggle: false,
            run_priority: false,
            save_worker_logs: false,
            repair_attempt: false,
            crf_repair_value: "23".into(),
            move_corrupt: false,
            corrupt_dir: String::new(),
            min_size_on: false,
            min_size_mb: 0.0,
            max_size_on: false,
            max_size_mb: 0.0,
            include_filter: String::new(),
            exclude_filter: String::new(),
            include_any: false,
            include_all: false,
            exclude_any: false,
            exclude_all: false,
            copy_srt: false,
        }
    }
}

impl RuntimeSettings {
    pub fn from_form(form: &FormState) -> Self {
        RuntimeSettings {
            auto_hw_decoding: form.auto_hw_decoding_toggle,
            auto_deinterlace: form.auto_deinterlace_toggle,
            copy_filtered_files: form.copy_filtered_files_toggle,
            replace_smaller: form.replace_original_file_if_converted_is_smaller_toggle,
            replace_always: form.replace_original_file_always_toggle,
            delete_source_files: form.delete_source_files_toggle,
            custom_bat_path: form.custom_bat_path.clone(),
            handbrake_mode: form.handbrake_mode,
            ffmpeg_mode: form.ffmpeg_mode,
            temp_toggle: form.temp_toggle,
            run_priority: form.low_process_priority_toggle,
            save_worker_logs: form.save_worker_logs_toggle,
            repair_attempt: form.repair_attempt,
            crf_repair_value: form.crf_repair_value.clone(),
            move_corrupt: form.move_corrupt_files_toggle,
            corrupt_dir: form.corrupt_destination_path.clone(),
            min_size_on: form.min_file_size_filter_toggle,
            min_size_mb: form.min_file_size_filter.trim().parse::<f64>().unwrap_or(0.0),
            max_size_on: form.max_file_size_filter_toggle,
            max_size_mb: form.max_file_size_filter.trim().parse::<f64>().unwrap_or(0.0),
            include_filter: form.included_property_filter.clone(),
            exclude_filter: form.excluded_property_filter.clone(),
            include_any: form.included_property_filter_any_toggle,
            include_all: form.included_property_filter_all_toggle,
            exclude_any: form.excluded_property_filter_any_toggle,
            exclude_all: form.excluded_property_filter_all_toggle,
            copy_srt: form.copy_srt_files_toggle,
        }
    }

    pub fn from_job(job: &ValidatedJob) -> Self {
        RuntimeSettings {
            auto_hw_decoding: job.auto_hw_decoding,
            auto_deinterlace: job.auto_deinterlace,
            copy_filtered_files: job.copy_filtered_files,
            replace_smaller: job.replace_smaller,
            replace_always: job.replace_always,
            delete_source_files: job.delete_source_files,
            custom_bat_path: job.custom_bat_path.clone(),
            handbrake_mode: job.handbrake_mode,
            ffmpeg_mode: job.ffmpeg_mode,
            temp_toggle: job.temp_toggle,
            run_priority: job.run_priority,
            save_worker_logs: job.save_worker_logs,
            repair_attempt: job.repair_attempt,
            crf_repair_value: job.crf_repair_value.clone(),
            move_corrupt: job.move_corrupt,
            corrupt_dir: job.corrupt_dir.clone().unwrap_or_default(),
            min_size_on: job.min_size_on,
            min_size_mb: job.min_size_mb,
            max_size_on: job.max_size_on,
            max_size_mb: job.max_size_mb,
            include_filter: job.include_filter.clone(),
            exclude_filter: job.exclude_filter.clone(),
            include_any: job.include_any,
            include_all: job.include_all,
            exclude_any: job.exclude_any,
            exclude_all: job.exclude_all,
            copy_srt: job.copy_srt,
        }
    }
}

pub struct WorkerRuntime {
    pub child_pid: Option<u32>,
    pub cancel: Arc<AtomicBool>,
    pub last_progress_at: Instant,
    pub last_progress_text: String,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct RunCounters {
    pub success: u64,
    pub error: u64,
    pub cancel: u64,
    pub other: u64,
    pub dispatched: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ScanGoal {
    pub legacy_total_found: usize,
    pub un_converted_files: usize,
}

pub struct EngineState {
    pub phase: Mutex<Phase>,
    pub mode: Mutex<Option<ModeKind>>,
    pub queue: Mutex<Vec<QueueItem>>,
    pub next_index: AtomicUsize,
    pub pause: AtomicBool,
    pub paused_by_daily: AtomicBool,
    pub stop: AtomicBool,
    pub draining_stop: AtomicBool,
    pub workers: Mutex<HashMap<u32, WorkerRuntime>>,
    /// Per-worker cancellation intent that persists across probe/encode/verify stages.
    pub worker_cancels: Mutex<HashMap<u32, Arc<AtomicBool>>>,
    pub runtime: RwLock<RuntimeSettings>,
    pub counters: Mutex<RunCounters>,
    pub delete_queue: Mutex<Vec<String>>,
    pub last_job: Mutex<Option<ValidatedJob>>,
    pub scan_goal: Mutex<Option<ScanGoal>>,
    pub run_finished: AtomicBool,
    pub daily_armed: AtomicBool,
    pub periodic_remaining: AtomicU64,
    pub periodic_active: AtomicBool,
    pub rescan_emitted: AtomicBool,
    pub finished_at: Mutex<Option<Instant>>,
    pub confirm_close: AtomicBool,
    pub config_doc: Mutex<Option<serde_json::Value>>,
    pub app: Option<tauri::AppHandle>,
    pub logger: Logger,
    pub paths: Paths,
    pub bins: Mutex<Result<Binaries, String>>,
    /// Last detected default-preset encoder ("nvenc" | "cpu" | "" unknown).
    pub encoder_hint: Mutex<String>,
    pub manifests: Arc<ManifestStore>,
    pub pause_notify: tokio::sync::Notify,
}

impl EngineState {
    pub fn new(paths: Paths, logger: Logger, bins: Result<Binaries, String>, manifests: Arc<ManifestStore>, app: Option<tauri::AppHandle>) -> EngineState {
        EngineState {
            bins: Mutex::new(bins),
            encoder_hint: Mutex::new(String::new()),
            phase: Mutex::new(Phase::Idle),
            mode: Mutex::new(None),
            queue: Mutex::new(Vec::new()),
            next_index: AtomicUsize::new(0),
            pause: AtomicBool::new(false),
            paused_by_daily: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            draining_stop: AtomicBool::new(false),
            workers: Mutex::new(HashMap::new()),
            worker_cancels: Mutex::new(HashMap::new()),
            runtime: RwLock::new(RuntimeSettings::default()),
            counters: Mutex::new(RunCounters::default()),
            delete_queue: Mutex::new(Vec::new()),
            last_job: Mutex::new(None),
            scan_goal: Mutex::new(None),
            run_finished: AtomicBool::new(false),
            daily_armed: AtomicBool::new(false),
            periodic_remaining: AtomicU64::new(0),
            periodic_active: AtomicBool::new(false),
            rescan_emitted: AtomicBool::new(false),
            finished_at: Mutex::new(None),
            confirm_close: AtomicBool::new(false),
            config_doc: Mutex::new(None),
            app,
            logger,
            paths,
            manifests,
            pause_notify: tokio::sync::Notify::new(),
        }
    }

    /// Current helper binaries resolution (clone).
    pub fn bins(&self) -> Result<Binaries, String> {
        self.bins.lock().unwrap().clone()
    }

    /// Replace the helper binaries resolution (after an in-app download / refresh).
    pub fn set_bins(&self, bins: Result<Binaries, String>) {
        *self.bins.lock().unwrap() = bins;
    }

    pub fn encoder_hint(&self) -> String {
        self.encoder_hint.lock().unwrap().clone()
    }

    pub fn set_encoder_hint(&self, hint: &str) {
        *self.encoder_hint.lock().unwrap() = hint.to_string();
    }

    pub fn phase(&self) -> Phase {
        *self.phase.lock().unwrap()
    }
    pub fn set_phase(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
    }
    pub fn mode(&self) -> Option<ModeKind> {
        *self.mode.lock().unwrap()
    }
    pub fn emit(&self, payload: Value) {
        emit(&self.logger.app, payload);
    }
    pub fn emit_run_state(&self, phase: Phase, status_text: &str) {
        let mode = self.mode().map(|m| m.as_str().to_string()).unwrap_or_default();
        self.emit(json!({"kind":"run_state","phase":phase.as_str(),"mode":mode,"status_text":status_text}));
    }
    pub fn write_queue_gate(&self, val: &str) {
        let _ = std::fs::write(&self.paths.queue_start_stop, val);
    }
    pub fn bump(&self, f: impl FnOnce(&mut RunCounters)) {
        if let Ok(mut c) = self.counters.lock() {
            f(&mut c);
        }
    }
}

/// Persistent cancel flag for a worker across multiple child processes in one item.
fn worker_cancel_flag(state: &Arc<EngineState>, worker_no: u32) -> Arc<AtomicBool> {
    let mut map = state.worker_cancels.lock().unwrap();
    map.entry(worker_no)
        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

fn is_worker_cancelled(state: &Arc<EngineState>, worker_no: u32) -> bool {
    state
        .worker_cancels
        .lock()
        .unwrap()
        .get(&worker_no)
        .map(|f| f.load(Ordering::SeqCst))
        .unwrap_or(false)
}

fn reset_worker_cancel(state: &Arc<EngineState>, worker_no: u32) {
    state
        .worker_cancels
        .lock()
        .unwrap()
        .insert(worker_no, Arc::new(AtomicBool::new(false)));
}

fn emit_worker(state: &EngineState, worker: u32, event: &str, index: usize, extra: Value) {
    let mut map = serde_json::Map::new();
    map.insert("kind".into(), json!("worker"));
    map.insert("worker".into(), json!(worker));
    map.insert("event".into(), json!(event));
    map.insert("index".into(), json!(index));
    if let Value::Object(e) = extra {
        for (k, v) in e {
            map.insert(k, v);
        }
    }
    emit(&state.logger.app, Value::Object(map));
}

// ---------- pure helpers (unit tested) ----------

/// Legacy HandBrake percentage extraction: first '%' with a digit 6 chars earlier,
/// returning the 6-char window ending at '%'.
pub fn parse_handbrake_percent(chunk: &str) -> Option<String> {
    let chars: Vec<char> = chunk.chars().collect();
    let n = chars.iter().position(|c| *c == '%')?;
    if n < 6 || !chars[n - 5].is_ascii_digit() {
        return None;
    }
    Some(chars[n - 6..=n].iter().collect())
}

/// Legacy FFmpeg percentage extraction: `frame=<n>` up to `fps`, scaled by frame count.
pub fn parse_ffmpeg_percent(chunk: &str, frame_count_raw: Option<&str>) -> Option<String> {
    if !chunk.contains("frame=") {
        return None;
    }
    let chars: Vec<char> = chunk.chars().collect();
    let s: String = chars.iter().collect();
    let n = s.find("fps")?;
    // convert byte index to char index
    let n_chars = s[..n].chars().count();
    if n_chars < 6 {
        return None;
    }
    let output_raw: String = chars[6..n_chars].iter().collect();
    let frames: f64 = output_raw.trim().parse().unwrap_or(f64::NAN);
    let total: f64 = frame_count_raw.and_then(|v| v.trim().parse().ok()).unwrap_or(f64::NAN);
    let pct = (frames / total) * 100.0;
    if pct.is_finite() {
        Some(format!("{:.2}%", pct))
    } else {
        Some("NaN%".to_string())
    }
}

/// JS parseInt semantics (leading whitespace, optional sign, digits; stops at first non-digit).
pub fn js_parse_int(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let mut chars = t.chars().peekable();
    let mut sign = 1i64;
    if let Some(&c) = chars.peek() {
        if c == '-' {
            sign = -1;
            chars.next();
        } else if c == '+' {
            chars.next();
        }
    }
    let mut num = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            num.push(c);
            chars.next();
        } else {
            break;
        }
    }
    if num.is_empty() {
        return None;
    }
    num.parse::<i64>().ok().map(|v| v * sign)
}

fn minmax_reason(reason: &mut String, rt: &RuntimeSettings, source_size_bytes: u64) -> bool {
    if !(rt.min_size_on || rt.max_size_on) {
        return true;
    }
    let file_size_mb = source_size_bytes as f64 / 1_000_000.0;
    let mut ok = true;
    if rt.min_size_on && file_size_mb < rt.min_size_mb {
        reason.push_str("File below minimum MB size ");
        ok = false;
    }
    if rt.max_size_on && file_size_mb > rt.max_size_mb {
        reason.push_str("File above maximum MB size ");
        ok = false;
    }
    ok
}

/// Legacy worker1 property filter (include/exclude any/all) plus min/max size.
/// Returns `(process_file, filter_reason)`.
pub fn apply_property_filters(raw: &Value, rt: &RuntimeSettings, source_size_bytes: u64) -> (bool, String) {
    let mut process = true;
    let mut reason = String::new();
    let streams: Vec<&Value> = raw.get("streams").and_then(|s| s.as_array()).map(|a| a.iter().collect()).unwrap_or_default();

    if rt.include_any || rt.include_all {
        process = false;
        reason = "Excluded, does not meet 'Include' conditions".to_string();
        let filters: Vec<&str> = rt.include_filter.split(',').collect();
        let mut validate_count = 0usize;
        for stream in &streams {
            if let Some(obj) = stream.as_object() {
                for (key, val) in obj {
                    let kv = format!("{}: '{}'", key, js_to_string(val));
                    for f in &filters {
                        if f.contains(&kv) {
                            process = true;
                            reason = format!("Include: {} ", kv);
                            validate_count += 1;
                        }
                    }
                }
            }
        }
        if rt.include_all {
            process = validate_count + 1 == filters.len();
        }
        if !minmax_reason(&mut reason, rt, source_size_bytes) {
            process = false;
        }
    } else if rt.exclude_any || rt.exclude_all {
        process = true;
        let filters: Vec<&str> = rt.exclude_filter.split(',').collect();
        let mut validate_count = 0usize;
        for stream in &streams {
            if let Some(obj) = stream.as_object() {
                for (key, val) in obj {
                    let kv = format!("{}: '{}'", key, js_to_string(val));
                    for f in &filters {
                        if f.contains(&kv) {
                            process = false;
                            reason.push_str(&format!("Exclude: {} ", kv));
                            validate_count += 1;
                        }
                    }
                }
            }
        }
        if rt.exclude_all {
            process = validate_count + 1 != filters.len();
        }
        if !minmax_reason(&mut reason, rt, source_size_bytes) {
            process = false;
        }
    } else {
        process = true;
        if !minmax_reason(&mut reason, rt, source_size_bytes) {
            process = false;
        }
    }
    (process, reason)
}

/// Build the encoder command for one conversion item (HandBrake or FFmpeg + autoparams).
pub fn build_job_command(job: &ValidatedJob, rt: &RuntimeSettings, item: &QueueItem, probe: &ProbeResult, bins: &Binaries) -> (CommandSpec, AutoPlan) {
    let _ = job;
    let src = Path::new(&item.source);
    let dst = Path::new(&item.destination);
    if rt.handbrake_mode {
        let plan = autoparams::evaluate(
            &probe.facts,
            EngineKind::HandBrake,
            &AutoFlags { hw_decode: rt.auto_hw_decoding, deinterlace: rt.auto_deinterlace },
        );
        let spec = command::handbrake(&bins.handbrake, src, dst, &item.preset, &plan.extra_args);
        (spec, plan)
    } else {
        let plan = autoparams::evaluate(
            &probe.facts,
            EngineKind::Ffmpeg,
            &AutoFlags { hw_decode: rt.auto_hw_decoding, deinterlace: rt.auto_deinterlace },
        );
        let spec = command::ffmpeg(&bins.ffmpeg, src, dst, &item.preset);
        (spec, plan)
    }
}

pub fn repaired_path(src: &str) -> String {
    match src.rfind('.') {
        Some(pos) => format!("{}_repaired_file{}", &src[..pos], &src[pos..]),
        None => format!("{}_repaired_file", src),
    }
}

fn move_overwrite(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if to.exists() {
        let _ = std::fs::remove_file(to);
    }
    match std::fs::rename(from, to) {
        Ok(_) => Ok(()),
        Err(_) => {
            std::fs::copy(from, to)?;
            let _ = std::fs::remove_file(from);
            Ok(())
        }
    }
}

/// Prune empty destination/staging subdirectories after a file was moved away.
fn prune_destination_dirs(item: &QueueItem, job: &ValidatedJob) {
    let roots: Vec<String> = job.dests.iter().chain(job.temp_finals.iter()).cloned().collect();
    if let Some(parent) = Path::new(&item.destination).parent() {
        crate::paths::prune_empty_dirs(parent, &roots);
    }
    if !item.destination_final.is_empty() {
        if let Some(parent) = Path::new(&item.destination_final).parent() {
            crate::paths::prune_empty_dirs(parent, &roots);
        }
    }
}

struct PendingOutputGuard {
    marker: PathBuf,
}

impl Drop for PendingOutputGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.marker);
    }
}

/// Record output path(s) of an in-progress encode. If the app crashes or is force-killed
/// before the item completes, the next scan deletes the partial outputs and their empty dirs.
fn register_pending_files(paths: &Paths, files: &[String]) -> Result<PendingOutputGuard, String> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let dir = paths.pending_outputs_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut hasher = DefaultHasher::new();
    for f in files {
        f.hash(&mut hasher);
    }
    let marker = dir.join(format!("{:016x}.txt", hasher.finish()));
    let mut content = String::new();
    for f in files {
        if !f.is_empty() {
            content.push_str(f);
            content.push('\n');
        }
    }
    std::fs::write(&marker, content).map_err(|e| e.to_string())?;
    Ok(PendingOutputGuard { marker })
}

fn register_pending_output(paths: &Paths, item: &QueueItem) -> Result<PendingOutputGuard, String> {
    register_pending_files(paths, &[item.destination.clone(), item.destination_final.clone()])
}

/// Shared cancel finish path: delete incomplete output, emit cancelled and bump counter.
fn handle_cancelled_item(
    state: &EngineState,
    worker_no: u32,
    item: &QueueItem,
    job: &ValidatedJob,
    save_logs: bool,
    error_log: String,
) {
    remove_partial_output(state, item, job, save_logs);
    emit_worker(state, worker_no, "cancelled", item.index, json!({"preset": item.preset, "status_text": "Cancelled", "error": error_log}));
    state.logger.console_worker(&format!("Item cancelled:{}", item.source), save_logs);
    state.bump(|c| c.cancel += 1);
}

/// Delete an incomplete output file (cancel / non-zero exit) and prune its directories.
fn remove_partial_output(state: &EngineState, item: &QueueItem, job: &ValidatedJob, save_logs: bool) {
    let dest = Path::new(&item.destination);
    if dest.is_file() {
        match std::fs::remove_file(dest) {
            Ok(_) => state.logger.console_worker(&format!("Removed incomplete output:{}", item.destination), save_logs),
            Err(e) => state.logger.console_worker(&format!("Failed to remove incomplete output:{}: {}", item.destination, e), save_logs),
        }
    }
    prune_destination_dirs(item, job);
}

#[derive(Clone, Debug, PartialEq)]
struct IsoTitle {
    index: u32,
    seconds: f64,
}

fn is_iso_source(src: &str) -> bool {
    Path::new(src).extension().map(|e| e.eq_ignore_ascii_case("iso")).unwrap_or(false)
}

fn iso_part_path(dest: &str, index: u32) -> String {
    let p = Path::new(dest);
    let file = p.file_name().and_then(|s| s.to_str()).unwrap_or("output.mkv");
    let (stem, ext) = match file.rfind('.') {
        Some(i) => (&file[..i], &file[i..]),
        None => (file, ""),
    };
    p.with_file_name(format!("{}.part{}{}", stem, index, ext)).to_string_lossy().to_string()
}

fn iso_concat_list_path(dest: &str) -> String {
    let p = Path::new(dest);
    let file = p.file_name().and_then(|s| s.to_str()).unwrap_or("output.mkv");
    p.with_file_name(format!("{}.concat.txt", file)).to_string_lossy().to_string()
}

fn concat_escape(path: &str) -> String {
    path.replace('\\', "/").replace('\'', "'\\''")
}

/// Parse the `JSON Title Set: {...}` block from `HandBrakeCLI --scan --json`.
/// Keeps valid titles (>= 10s); if any have audio tracks, titles without audio
/// (menus/logos) are skipped.
fn parse_iso_title_set(text: &str) -> Result<Vec<IsoTitle>, String> {
    let marker = "JSON Title Set: ";
    let start = text.rfind(marker).map(|i| i + marker.len()).ok_or_else(|| "HandBrake scan did not return JSON Title Set".to_string())?;
    let rest = text[start..].trim_start();
    let end = rest.rfind('}').map(|i| i + 1).ok_or_else(|| "JSON Title Set incomplete".to_string())?;
    let value: Value = serde_json::from_str(&rest[..end]).map_err(|e| format!("parse ISO Title Set: {}", e))?;
    let list = value.get("TitleList").and_then(|v| v.as_array()).ok_or_else(|| "TitleList missing".to_string())?;
    let mut all = Vec::new();
    let mut with_audio = Vec::new();
    for t in list {
        let index = match t.get("Index").and_then(|v| v.as_u64()) {
            Some(i) if i > 0 => i as u32,
            _ => continue,
        };
        let ticks = t.get("Duration").and_then(|d| d.get("Ticks")).and_then(|v| v.as_u64()).unwrap_or(0);
        let seconds = ticks as f64 / 90_000.0;
        if seconds < 10.0 {
            continue;
        }
        let has_audio = t.get("AudioList").and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
        let item = IsoTitle { index, seconds };
        all.push(item.clone());
        if has_audio {
            with_audio.push(item);
        }
    }
    let chosen = if !with_audio.is_empty() { with_audio } else { all };
    if chosen.is_empty() {
        return Err("no encodable titles found in ISO".to_string());
    }
    Ok(chosen)
}

fn scan_iso_titles(hb: &Path, src: &str) -> Result<Vec<IsoTitle>, String> {
    let mut cmd = std::process::Command::new(hb);
    cmd.args(["--scan", "-i", src, "-t", "0", "--json"]);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(probe::CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| format!("failed to launch HandBrakeCLI scan: {}", e))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let combined = format!("{}\n{}", stdout, stderr);
    parse_iso_title_set(&combined)
}

fn map_progress_output(output: &str, map: Option<(f64, f64)>) -> String {
    match map {
        None => output.to_string(),
        Some((base, span)) => {
            let trimmed = output.trim().trim_end_matches('%').trim();
            match trimmed.parse::<f64>() {
                Ok(p) if p.is_finite() => format!("{:.2}%", (base + p * span / 100.0).clamp(0.0, 100.0)),
                _ => output.to_string(),
            }
        }
    }
}

/// Verify a generated output before replacing/deleting the source:
/// 1) ffprobe can read it and (when known) duration matches the source/expected duration;
/// 2) sampled ffmpeg decode (head 5s, optional middle 5s, optional tail 5s) succeeds with no errors.
async fn verify_generated_output(ffmpeg: &Path, ffprobe: &Path, output_path: &str, expected_duration: Option<f64>) -> Result<(), String> {
    let meta = std::fs::metadata(output_path).map_err(|e| format!("output missing/unreadable: {}", e))?;
    if meta.len() == 0 {
        return Err("output file is empty".to_string());
    }
    let p = probe::probe(ffprobe, Path::new(output_path)).await;
    if !p.facts.probe_ok {
        return Err("ffprobe failed to read generated output".to_string());
    }
    if let Some(exp) = expected_duration {
        let actual = match p.facts.duration_secs {
            Some(d) => d,
            None => return Err("generated output has no duration".to_string()),
        };
        let tol = (exp * 0.02).max(2.0);
        if actual <= 0.0 || (actual - exp).abs() > tol {
            return Err(format!("duration mismatch: expected {:.1}s, got {:.1}s", exp, actual));
        }
    }
    let duration = p.facts.duration_secs.or(expected_duration).unwrap_or(0.0);
    let mut segments: Vec<(&str, Vec<String>)> = Vec::new();
    // head 5s: container + decoder can start cleanly
    segments.push(("head", vec!["-t".into(), "5".into(), "-i".into(), output_path.to_string()]));
    if duration > 30.0 {
        let mid = (duration / 2.0).max(0.0);
        segments.push((
            "middle",
            vec!["-ss".into(), format!("{:.1}", mid), "-i".into(), output_path.to_string(), "-t".into(), "5".into()],
        ));
    }
    if duration > 15.0 {
        segments.push((
            "tail",
            vec!["-sseof".into(), "-5".into(), "-i".into(), output_path.to_string(), "-t".into(), "5".into()],
        ));
    }
    for (name, input_args) in segments {
        let mut args: Vec<String> = vec!["-hide_banner".into(), "-v".into(), "error".into(), "-xerror".into(), "-nostdin".into()];
        args.extend(input_args);
        args.extend(["-f".to_string(), "null".to_string(), "-".to_string()]);
        let mut cmd = tokio::process::Command::new(ffmpeg);
        cmd.args(&args);
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(probe::CREATE_NO_WINDOW);
        }
        let out = cmd.output().await.map_err(|e| format!("ffmpeg {} decode check failed to launch: {}", name, e))?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        let meaningful: Vec<&str> = stderr
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty() && !l.contains("non monotonically increasing dts"))
            .collect();
        if !out.status.success() || !meaningful.is_empty() {
            return Err(format!("{} decode check failed: {}", name, truncate_detail(&meaningful.join(" | "))));
        }
    }
    Ok(())
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(probe::CREATE_NO_WINDOW)
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).output();
    }
}

fn set_child_below_normal_priority(child: &tokio::process::Child) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS};
        if let Some(handle) = child.raw_handle() {
            unsafe {
                let _ = SetPriorityClass(handle, BELOW_NORMAL_PRIORITY_CLASS);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = child;
}

// ---------- process runner ----------

struct ProcessOutcome {
    exit_code: Option<i32>,
    cancelled: bool,
    error_log: String,
}

async fn run_process(
    state: &Arc<EngineState>,
    worker_no: u32,
    index: usize,
    rt: &RuntimeSettings,
    spec: &CommandSpec,
    frame_count_raw: Option<&str>,
    progress_event: &str,
    ffmpeg_progress: bool,
    progress_map: Option<(f64, f64)>,
) -> ProcessOutcome {
    let cancel = worker_cancel_flag(state, worker_no);
    if cancel.load(Ordering::SeqCst) {
        return ProcessOutcome { exit_code: None, cancelled: true, error_log: String::new() };
    }
    {
        let mut w = state.workers.lock().unwrap();
        w.insert(
            worker_no,
            WorkerRuntime { child_pid: None, cancel: cancel.clone(), last_progress_at: Instant::now(), last_progress_text: String::new() },
        );
    }

    let mut cmd = spec.to_command();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            state.workers.lock().unwrap().remove(&worker_no);
            return ProcessOutcome { exit_code: None, cancelled: false, error_log: format!("Failed to launch process: {}\n", e) };
        }
    };
    if rt.run_priority {
        set_child_below_normal_priority(&child);
    }
    let pid = child.id();
    if let Some(p) = pid {
        if let Some(w) = state.workers.lock().unwrap().get_mut(&worker_no) {
            w.child_pid = Some(p);
        }
    }

    let error_log = Arc::new(Mutex::new(String::new()));
    let mut tasks = Vec::new();
    let save_worker_logs = rt.save_worker_logs;

    if let Some(mut stdout) = child.stdout.take() {
        let st = state.clone();
        let cancel2 = cancel.clone();
        let eval = frame_count_raw.map(|s| s.to_string());
        let pe = progress_event.to_string();
        let pmap = progress_map;
        tasks.push(tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            loop {
                match stdout.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&buf[..n]).to_string();
                        if save_worker_logs {
                            st.logger.append(LogKind::WorkerConsole(worker_no), &text);
                        }
                        let parsed = if ffmpeg_progress { parse_ffmpeg_percent(&text, eval.as_deref()) } else { parse_handbrake_percent(&text) };
                        if let Some(output) = parsed {
                            let mapped = map_progress_output(&output, pmap);
                            if let Some(w) = st.workers.lock().unwrap().get_mut(&worker_no) {
                                w.last_progress_at = Instant::now();
                                w.last_progress_text = mapped.clone();
                            }
                            emit_worker(&st, worker_no, &pe, index, json!({"output": mapped}));
                        }
                        let _ = &cancel2;
                    }
                }
            }
        }));
    }
    if let Some(mut stderr) = child.stderr.take() {
        let st = state.clone();
        let errlog = error_log.clone();
        let eval = frame_count_raw.map(|s| s.to_string());
        let pe = progress_event.to_string();
        let pmap = progress_map;
        tasks.push(tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            loop {
                match stderr.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&buf[..n]).to_string();
                        if save_worker_logs {
                            st.logger.append(LogKind::WorkerConsoleError(worker_no), &text);
                        }
                        if let Ok(mut g) = errlog.lock() {
                            g.push_str(&text);
                        }
                        let parsed = if ffmpeg_progress { parse_ffmpeg_percent(&text, eval.as_deref()) } else { parse_handbrake_percent(&text) };
                        if let Some(output) = parsed {
                            let mapped = map_progress_output(&output, pmap);
                            if let Some(w) = st.workers.lock().unwrap().get_mut(&worker_no) {
                                w.last_progress_at = Instant::now();
                                w.last_progress_text = mapped.clone();
                            }
                            emit_worker(&st, worker_no, &pe, index, json!({"output": mapped}));
                        }
                    }
                }
            }
        }));
    }

    let mut killed = false;
    let status = loop {
        tokio::select! {
            r = child.wait() => break r,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                if cancel.load(Ordering::SeqCst) && !killed {
                    if let Some(p) = pid {
                        kill_tree(p);
                    }
                    killed = true;
                }
            }
        }
    };
    for t in tasks {
        let _ = t.await;
    }
    let cancelled = cancel.load(Ordering::SeqCst);
    state.workers.lock().unwrap().remove(&worker_no);
    let error_log = error_log.lock().map(|g| g.clone()).unwrap_or_default();
    ProcessOutcome { exit_code: status.ok().and_then(|s| s.code()), cancelled, error_log }
}

/// ISO/DVD input: scan all titles, encode each content title to a temp part, then
/// losslessly concatenate them into the final output with ffmpeg. Returns the merged
/// outcome plus the expected total duration (sum of encoded titles) for verification.
async fn process_iso_titles(
    state: &Arc<EngineState>,
    worker_no: u32,
    index: usize,
    rt: &RuntimeSettings,
    bins: &Binaries,
    item: &QueueItem,
    plan: &AutoPlan,
    save_logs: bool,
) -> (ProcessOutcome, Option<f64>) {
    let src = item.source.clone();
    let hb = bins.handbrake.clone();
    let src_scan = src.clone();
    let titles = match tokio::task::spawn_blocking(move || scan_iso_titles(&hb, &src_scan)).await {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => {
            return (ProcessOutcome { exit_code: Some(1), cancelled: false, error_log: format!("ISO title scan failed: {}\n", e) }, None);
        }
        Err(e) => {
            return (ProcessOutcome { exit_code: Some(1), cancelled: false, error_log: format!("ISO title scan task failed: {}\n", e) }, None);
        }
    };
    let total_secs: f64 = titles.iter().map(|t| t.seconds).sum();
    let idxs: Vec<String> = titles.iter().map(|t| t.index.to_string()).collect();
    state.logger.console(&format!(
        "ISO {}: merging title(s) {} (total {:.1}s)",
        file_name_of(&src),
        idxs.join(","),
        total_secs
    ));
    let parts: Vec<String> = titles.iter().map(|t| iso_part_path(&item.destination, t.index)).collect();
    let list_path = iso_concat_list_path(&item.destination);
    let mut pending_files = vec![item.destination.clone()];
    if !item.destination_final.is_empty() {
        pending_files.push(item.destination_final.clone());
    }
    pending_files.extend(parts.iter().cloned());
    pending_files.push(list_path.clone());
    let _pending_iso = register_pending_files(&state.paths, &pending_files).ok();
    let cleanup = || {
        for p in &parts {
            let _ = std::fs::remove_file(p);
        }
        let _ = std::fs::remove_file(&list_path);
    };
    let n = titles.len();
    for (i, title) in titles.iter().enumerate() {
        if state.stop.load(Ordering::SeqCst) || is_worker_cancelled(state, worker_no) {
            cleanup();
            return (ProcessOutcome { exit_code: None, cancelled: true, error_log: "ISO conversion stopped\n".into() }, None);
        }
        let spec = command::handbrake_title(
            &bins.handbrake,
            Path::new(&src),
            Path::new(&parts[i]),
            &item.preset,
            &plan.extra_args,
            title.index,
        );
        state.logger.append(LogKind::Command, &format!("{}\n", spec.display()));
        state.logger.console_worker(&format!("ISO title {}/{} (title {}): {}", i + 1, n, title.index, spec.display()), save_logs);
        let base = (i as f64 / n as f64) * 100.0;
        let span = 100.0 / n as f64;
        let outcome = run_process(state, worker_no, index, rt, &spec, None, "percentage", false, Some((base, span))).await;
        if outcome.cancelled {
            cleanup();
            return (outcome, None);
        }
        if outcome.exit_code != Some(0) || !Path::new(&parts[i]).is_file() {
            cleanup();
            let msg = format!("ISO title {} failed: {}\n", title.index, outcome.error_log);
            return (ProcessOutcome { exit_code: outcome.exit_code.or(Some(1)), cancelled: false, error_log: msg }, None);
        }
    }
    let mut list_content = String::new();
    for p in &parts {
        list_content.push_str(&format!("file '{}'\n", concat_escape(p)));
    }
    if let Err(e) = std::fs::write(&list_path, list_content) {
        cleanup();
        return (ProcessOutcome { exit_code: Some(1), cancelled: false, error_log: format!("ISO concat list write failed: {}\n", e) }, None);
    }
    let concat_spec = CommandSpec {
        program: bins.ffmpeg.clone(),
        args: vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-y".into(),
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            list_path.clone(),
            "-c".into(),
            "copy".into(),
            item.destination.clone(),
        ],
    };
    let concat_outcome = run_process(state, worker_no, index, rt, &concat_spec, None, "percentage", false, None).await;
    if concat_outcome.cancelled {
        cleanup();
        if Path::new(&item.destination).is_file() {
            let _ = std::fs::remove_file(&item.destination);
        }
        return (concat_outcome, None);
    }
    if concat_outcome.exit_code != Some(0) || !Path::new(&item.destination).is_file() {
        cleanup();
        if Path::new(&item.destination).is_file() {
            let _ = std::fs::remove_file(&item.destination);
        }
        return (
            ProcessOutcome {
                exit_code: concat_outcome.exit_code.or(Some(1)),
                cancelled: false,
                error_log: format!("ISO concat failed: {}\n", concat_outcome.error_log),
            },
            None,
        );
    }
    cleanup();
    (
        ProcessOutcome {
            exit_code: Some(0),
            cancelled: false,
            error_log: format!("ISO merged titles [{}] total {:.1}s\n", idxs.join(","), total_secs),
        },
        Some(total_secs),
    )
}

// ---------- public API (called by Tauri commands) ----------

/// Reset state and run the scanner + auto-launch when appropriate. Spawn via tauri::async_runtime::spawn.
pub async fn start_scan(state: Arc<EngineState>, job: ValidatedJob) {
    {
        *state.phase.lock().unwrap() = Phase::Scanning;
        *state.mode.lock().unwrap() = Some(job.mode);
        state.queue.lock().unwrap().clear();
        state.next_index.store(0, Ordering::SeqCst);
        state.pause.store(false, Ordering::SeqCst);
        state.paused_by_daily.store(false, Ordering::SeqCst);
        state.stop.store(false, Ordering::SeqCst);
        state.draining_stop.store(false, Ordering::SeqCst);
        *state.counters.lock().unwrap() = RunCounters::default();
        state.delete_queue.lock().unwrap().clear();
        state.run_finished.store(false, Ordering::SeqCst);
        state.daily_armed.store(false, Ordering::SeqCst);
        state.periodic_active.store(false, Ordering::SeqCst);
        state.periodic_remaining.store(job.scan_interval_secs, Ordering::SeqCst);
        state.rescan_emitted.store(false, Ordering::SeqCst);
        *state.finished_at.lock().unwrap() = None;
        *state.last_job.lock().unwrap() = Some(job.clone());
        *state.runtime.write().unwrap() = RuntimeSettings::from_job(&job);
        *state.scan_goal.lock().unwrap() = None;
    }
    state.write_queue_gate("1");

    match job.mode {
        ModeKind::ScanAndConvert => state.logger.console("Commencing scan and convert"),
        ModeKind::ScanOnly => state.logger.console("Commencing scan only"),
        ModeKind::HealthCheck => state.logger.console("Commencing health check"),
    }
    state.emit_run_state(Phase::Scanning, "Searching for files");

    let ffprobe = state.bins().ok().map(|b| b.ffprobe);
    let result = queue::scan(&job, &state.manifests, &state.logger, ffprobe.as_deref()).await;

    state.logger.console("Configuring pre-launch");
    {
        *state.queue.lock().unwrap() = result.queue.clone();
        *state.scan_goal.lock().unwrap() = Some(ScanGoal {
            legacy_total_found: result.legacy_total_found,
            un_converted_files: result.un_converted_files,
        });
    }
    state.next_index.store(0, Ordering::SeqCst);
    state.set_phase(Phase::Scanned);
    state.emit(json!({
        "kind": "scan_complete",
        "legacyTotalFound": result.legacy_total_found,
        "unConvertedFiles": result.un_converted_files,
        "scannedTotal": result.scanned_total,
        "queue": result.queue,
        "buckets": result.buckets,
        "summary": result.summary
    }));
    state.emit_run_state(Phase::Scanned, "Finished searching for files");

    if matches!(job.mode, ModeKind::ScanAndConvert | ModeKind::HealthCheck) {
        launch_workers(state).await;
    }
}

/// Launch the worker pool for the current scanned queue.
pub async fn launch_workers(state: Arc<EngineState>) {
    if state.phase() != Phase::Scanned {
        return;
    }
    let job = match state.last_job.lock().unwrap().clone() {
        Some(j) => j,
        None => return,
    };
    let mut mode = state.mode().unwrap_or(job.mode);
    if mode == ModeKind::ScanOnly {
        mode = ModeKind::ScanAndConvert;
        *state.mode.lock().unwrap() = Some(mode);
    }
    if let Err(e) = state.bins() {
        state.logger.console(&format!("Binaries error: {}", e));
    }
    state.set_phase(Phase::Running);
    state.write_queue_gate("1");
    state.emit_run_state(Phase::Running, "Running");
    state.logger.console("Launching worker modules");

    let n = job.worker_count.max(1);
    for i in 1..=n {
        state.logger.console(&format!("Worker {} launched", i));
    }
    let mut handles = Vec::new();
    for w in 1..=(n as u32) {
        let st = state.clone();
        handles.push(tokio::spawn(async move { worker_loop(st, w).await }));
    }
    let st = state.clone();
    tokio::spawn(async move {
        for h in handles {
            let _ = h.await;
        }
        if !st.stop.load(Ordering::SeqCst) {
            finish_run(&st);
            if st.draining_stop.load(Ordering::SeqCst) {
                st.logger.console("Current items finished; exiting.");
                if let Some(app) = st.app.as_ref() {
                    app.exit(0);
                }
            }
        }
    });
}

async fn worker_loop(state: Arc<EngineState>, worker_no: u32) {
    reset_worker_cancel(&state, worker_no);
    loop {
        if state.stop.load(Ordering::SeqCst) || state.draining_stop.load(Ordering::SeqCst) {
            break;
        }
        if state.pause.load(Ordering::SeqCst) {
            tokio::select! {
                _ = state.pause_notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(150)) => {}
            }
            continue;
        }
        let idx = state.next_index.fetch_add(1, Ordering::SeqCst);
        let item = {
            let q = state.queue.lock().unwrap();
            q.get(idx).cloned()
        };
        let item = match item {
            Some(i) => i,
            None => break,
        };
        state.bump(|c| c.dispatched += 1);
        let rt = state.runtime.read().unwrap().clone();
        process_item(&state, worker_no, &item, &rt).await;

        while state.pause.load(Ordering::SeqCst) && !state.stop.load(Ordering::SeqCst) {
            tokio::select! {
                _ = state.pause_notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(150)) => {}
            }
        }
    }
    state.worker_cancels.lock().unwrap().remove(&worker_no);
}

async fn process_item(state: &Arc<EngineState>, worker_no: u32, item: &QueueItem, rt: &RuntimeSettings) {
    let index = item.index;
    let src = item.source.clone();
    let save_logs = rt.save_worker_logs;
    let mode = state.mode().unwrap_or(ModeKind::ScanAndConvert);

    emit_worker(state, worker_no, "processing", index, json!({"preset": item.preset, "status_text": "Running", "source": src}));
    if let Some(w) = state.workers.lock().unwrap().get_mut(&worker_no) {
        w.last_progress_at = Instant::now();
    }
    state.logger.console_worker(&format!("Received item:{}", src), save_logs);

    if !item.checked {
        emit_worker(state, worker_no, "skipped", index, json!({"preset": "Skip", "status_text": "Skipped: Not selected", "error": ""}));
        state.logger.console_worker(&format!("Skipped: Not selected - {}", src), save_logs);
        state.bump(|c| c.other += 1);
        return;
    }

    // Copy tasks (title-filtered copies and srt)
    if item.copy_kind.is_some() {
        let target = if rt.temp_toggle && !item.destination_final.is_empty() { item.destination_final.clone() } else { item.destination.clone() };
        if let Some(parent) = Path::new(&target).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        state.logger.console_worker(&format!("Copying file:{} to {}", src, target), save_logs);
        match std::fs::copy(&src, &target) {
            Ok(_) => {
                emit_worker(state, worker_no, "copied", index, json!({"preset": "Copy", "status_text": "Copy", "error": ""}));
                state.logger.console_worker(&format!("Copy successful:{} to {}", src, target), save_logs);
                state.bump(|c| c.success += 1);
                if rt.delete_source_files {
                    state.delete_queue.lock().unwrap().push(src.clone());
                    emit_worker(state, worker_no, "deleteThisFile", index, json!({}));
                    state.logger.console_worker(&format!("File queued for deletion:{}", src), save_logs);
                }
            }
            Err(_) => {
                emit_worker(state, worker_no, "copiedFail", index, json!({"preset": "Copy", "status_text": "Copy", "error": ""}));
                state.logger.console_worker(&format!("Copy failed:{} to {}", src, target), save_logs);
                state.bump(|c| c.error += 1);
            }
        }
        return;
    }

    state.logger.console_worker(&format!("Launching FFprobe:{}", src), save_logs);
    let ffprobe = match state.bins() {
        Ok(b) => b.ffprobe,
        Err(_) => PathBuf::new(),
    };
    let probe = probe::probe(&ffprobe, Path::new(&src)).await;
    emit_worker(
        state,
        worker_no,
        "ffprobe",
        index,
        json!({
            "ok": probe.facts.probe_ok,
            "source": src,
            "width": probe.facts.width,
            "height": probe.facts.height,
            "duration": probe.facts.duration_secs
        }),
    );
    state.logger.console_worker(&format!("FFprobe response received:{}", src), save_logs);

    if is_worker_cancelled(state, worker_no) || state.stop.load(Ordering::SeqCst) {
        emit_worker(state, worker_no, "cancelled", index, json!({"preset": item.preset, "status_text": "Cancelled", "error": ""}));
        state.logger.console_worker(&format!("Item cancelled:{}", src), save_logs);
        state.bump(|c| c.cancel += 1);
        return;
    }

    if mode == ModeKind::HealthCheck {
        process_health_item(state, worker_no, item, rt, &probe).await;
        return;
    }

    // property + size filters
    let src_size_bytes = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    let (process_ok, filter_reason) = apply_property_filters(&probe.raw, rt, src_size_bytes);
    if !process_ok {
        if rt.copy_filtered_files {
            let copy_target = copy_fallback_target(item, &src, rt);
            if let Some(parent) = Path::new(&copy_target).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::copy(&src, &copy_target) {
                Ok(_) => {
                    emit_worker(state, worker_no, "copied", index, json!({"preset": "Copy", "status_text": "Copy", "error": ""}));
                    state.bump(|c| c.success += 1);
                    if rt.delete_source_files {
                        state.delete_queue.lock().unwrap().push(src.clone());
                        emit_worker(state, worker_no, "deleteThisFile", index, json!({}));
                    }
                }
                Err(_) => {
                    emit_worker(state, worker_no, "copiedFail", index, json!({"preset": "Copy", "status_text": "Copy", "error": ""}));
                    state.bump(|c| c.error += 1);
                }
            }
        } else {
            emit_worker(
                state,
                worker_no,
                "skipped",
                index,
                json!({"preset": "Skip", "status_text": format!("Skipped: File property filter:{}", filter_reason), "error": ""}),
            );
            state.bump(|c| c.other += 1);
        }
        return;
    }

    let job = match state.last_job.lock().unwrap().clone() {
        Some(j) => j,
        None => return,
    };
    // Build encoder command
    let bins = match state.bins() {
        Ok(b) => b,
        Err(e) => {
            let msg = format!("Binaries not available: {}\n", e);
            emit_worker(state, worker_no, "error", index, json!({"preset": item.preset, "status_text": "Error", "error": msg}));
            state.manifests.record_failure(&src, &item.preset, &msg);
            state.bump(|c| c.error += 1);
            let (orig_fp, orig_fp_err) = original_fingerprint_for(&src).await;
            let rec = build_conversion_record(
                worker_no, item, rt, &job, &probe, None, None, "error", &src, src_size_bytes,
                &orig_fp, &orig_fp_err, "", &None, &None, None,
                Some("binaries_unavailable".into()), Some(truncate_detail(&msg)),
            );
            append_history(state, &rec);
            return;
        }
    };
    let (spec, plan) = build_job_command(&job, rt, item, &probe, &bins);
    let file_name = Path::new(&src).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| src.clone());
    state.logger.console(&format!("AutoParams {}: {}", file_name, plan.log_summary()));

    let frame_raw = probe.frame_count_raw.clone();
    // Create the output subdirectory lazily, only when this file is actually encoded.
    if let Some(parent) = Path::new(&item.destination).parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            state.logger.console(&format!("Failed to create output folder {}: {}", parent.display(), e));
        }
    }
    let _pending_guard = match register_pending_output(&state.paths, item) {
        Ok(g) => Some(g),
        Err(e) => {
            state.logger.console(&format!("Failed to register pending output {}: {}", item.destination, e));
            None
        }
    };
    let mut expected_output_duration = probe.facts.duration_secs;
    let outcome = if is_iso_source(&src) && rt.handbrake_mode {
        let (iso_outcome, iso_expected) = process_iso_titles(state, worker_no, index, rt, &bins, item, &plan, save_logs).await;
        expected_output_duration = iso_expected;
        iso_outcome
    } else {
        state.logger.append(LogKind::Command, &format!("{}\n", spec.display()));
        state.logger.console_worker(&format!("Sending command to sub-worker:{}", spec.display()), save_logs);
        run_process(state, worker_no, index, rt, &spec, frame_raw.as_deref(), "percentage", !rt.handbrake_mode, None).await
    };

    if outcome.cancelled {
        handle_cancelled_item(state, worker_no, item, &job, save_logs, outcome.error_log);
        return;
    }

    if !Path::new(&item.destination).exists() {
        let msg = format!("{}\n HBBatchBeast ALERT: NO OUTPUT FILE PRODUCED", outcome.error_log);
        emit_worker(state, worker_no, "error", index, json!({"preset": item.preset, "status_text": "Error", "error": msg}));
        let (orig_fp, orig_fp_err) = original_fingerprint_for(&src).await;
        let failed_path = mark_failed_source(state, &src);
        let marked = if failed_path != src { Some(failed_path.clone()) } else { None };
        state.manifests.record_failure(&failed_path, &item.preset, &msg);
        state.logger.console_worker(&format!("HBBatchBeast ALERT: NO OUTPUT FILE PRODUCED{}", item.destination), save_logs);
        state.bump(|c| c.error += 1);
        prune_destination_dirs(item, &job);
        let rec = build_conversion_record(
            worker_no, item, rt, &job, &probe, Some(&spec), Some(&plan), "error", &src, src_size_bytes,
            &orig_fp, &orig_fp_err, "", &None, &None, marked,
            Some("no_output_file_produced".into()), Some(truncate_detail(&msg)),
        );
        append_history(state, &rec);
        return;
    }

    if outcome.exit_code != Some(0) {
        emit_worker(state, worker_no, "error", index, json!({"preset": item.preset, "status_text": "Error", "error": outcome.error_log}));
        state.logger.console_worker(&format!("Sub worker error when processing:{}", src), save_logs);
        let dst_for_log = log_destination(item, rt);
        state.logger.append(LogKind::Conversion, &conversion_line(false, &src, &dst_for_log, &item.preset, &Local::now()));
        let (orig_fp, orig_fp_err) = original_fingerprint_for(&src).await;
        let failed_path = mark_failed_source(state, &src);
        let marked = if failed_path != src { Some(failed_path.clone()) } else { None };
        state.manifests.record_failure(&failed_path, &item.preset, &outcome.error_log);
        state.bump(|c| c.error += 1);
        let partial_output = if Path::new(&item.destination).exists() { item.destination.clone() } else { String::new() };
        // Never leave a truncated output behind: a later scan would treat the source as converted.
        remove_partial_output(state, item, &job, save_logs);
        let rec = build_conversion_record(
            worker_no, item, rt, &job, &probe, Some(&spec), Some(&plan), "error", &src, src_size_bytes,
            &orig_fp, &orig_fp_err, &partial_output, &None, &None, marked,
            Some(format!("encoder_exit_nonzero: code={}", outcome.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".into()))),
            Some(truncate_detail(&outcome.error_log)),
        );
        append_history(state, &rec);
        return;
    }

    // ---- success flow ----
    let src_gb = std::fs::metadata(&src).map(|m| m.len() as f64 / 1_000_000_000.0).unwrap_or(0.0);
    let dst_gb = std::fs::metadata(&item.destination).map(|m| m.len() as f64 / 1_000_000_000.0).unwrap_or(0.0);
    emit_worker(state, worker_no, "fileSizes", index, json!({"preset": item.preset, "source_size_gb": src_gb, "dest_size_gb": dst_gb}));

    if !rt.custom_bat_path.is_empty() {
        let quoted = format!("\"{}\"", rt.custom_bat_path);
        state.logger.console_worker(&format!("Launching bat file:{}", quoted), save_logs);
        #[cfg(windows)]
        let res = {
            use std::os::windows::process::CommandExt;
            std::process::Command::new("cmd")
                .args(["/C", &quoted])
                .creation_flags(probe::CREATE_NO_WINDOW)
                .output()
        };
        #[cfg(not(windows))]
        let res = std::process::Command::new("sh").args(["-c", &quoted]).output();
        match res {
            Ok(_) => state.logger.console_worker(&format!("Bat file launched succcesfully:{}", quoted), save_logs),
            Err(_) => state.logger.console_worker(&format!("Launching bat file failed:{}", quoted), save_logs),
        }
    }

    let actual_path: String;
    if rt.temp_toggle && !item.destination_final.is_empty() {
        state.logger.console_worker(&format!("Moving file:{} to {}", item.destination, item.destination_final), save_logs);
        match move_overwrite(Path::new(&item.destination), Path::new(&item.destination_final)) {
            Ok(_) => state.logger.console_worker(&format!("File moved successfully:{} to {}", item.destination, item.destination_final), save_logs),
            Err(_) => state.logger.console_worker(&format!("Moving file failed:{} to {}", item.destination, item.destination_final), save_logs),
        }
        prune_destination_dirs(item, &job);
        actual_path = item.destination_final.clone();
    } else {
        actual_path = item.destination.clone();
    }

    state.logger.append(LogKind::Conversion, &conversion_line(true, &src, &actual_path, &item.preset, &Local::now()));

    // Characteristic values for original and output (<=64 KiB read each), before replacement deletes the source.
    let src_fp_path = PathBuf::from(&src);
    let out_fp_path = PathBuf::from(&actual_path);
    let (orig_fp_res, out_fp_res) = tokio::join!(
        tokio::task::spawn_blocking(move || hash::fingerprint_file(&src_fp_path)),
        tokio::task::spawn_blocking(move || hash::fingerprint_file(&out_fp_path)),
    );
    let (original_fingerprint, original_fingerprint_error) = split_fingerprint_result(orig_fp_res);
    let (output_fingerprint, output_fingerprint_error) = split_fingerprint_result(out_fp_res);

    let original_size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    let new_size = std::fs::metadata(&actual_path).map(|m| m.len()).unwrap_or(0);
    let will_replace = (rt.replace_smaller || rt.replace_always) && (new_size < original_size || rt.replace_always);

    if is_worker_cancelled(state, worker_no) || state.stop.load(Ordering::SeqCst) {
        handle_cancelled_item(state, worker_no, item, &job, save_logs, String::new());
        return;
    }

    // Verify the generated output (readable, duration matches, full decode succeeds)
    // before any destructive source action (replace or delete).
    if will_replace || rt.delete_source_files {
        if let Err(err) = verify_generated_output(&bins.ffmpeg, &bins.ffprobe, &actual_path, expected_output_duration).await {
            state.logger.append(LogKind::Conversion, &conversion_line(false, &src, &actual_path, &item.preset, &Local::now()));
            if Path::new(&actual_path).is_file() {
                let _ = std::fs::remove_file(&actual_path);
            }
            prune_destination_dirs(item, &job);
            let msg = format!("{}\n HBBatchBeast ALERT: Output verification failed: {}", outcome.error_log, err);
            state.logger.console(&format!("Output verification failed: {}: {}", src, err));
            let (orig_fp, orig_fp_err) = original_fingerprint_for(&src).await;
            let failed_path = mark_failed_source(state, &src);
            let marked = if failed_path != src { Some(failed_path.clone()) } else { None };
            emit_worker(state, worker_no, "error", index, json!({"preset": item.preset, "status_text": "Error", "error": msg}));
            state.manifests.record_failure(&failed_path, &item.preset, &msg);
            state.bump(|c| c.error += 1);
            let rec = build_conversion_record(
                worker_no, item, rt, &job, &probe, Some(&spec), Some(&plan), "error", &src,
                src_size_bytes, &orig_fp, &orig_fp_err, "", &None, &None, marked,
                Some("output_verification_failed".into()), Some(truncate_detail(&msg)),
            );
            append_history(state, &rec);
            return;
        }
    }

    if is_worker_cancelled(state, worker_no) || state.stop.load(Ordering::SeqCst) {
        handle_cancelled_item(state, worker_no, item, &job, save_logs, String::new());
        return;
    }

    if rt.delete_source_files {
        // Without replace, merged duplicate sources are deleted alongside the converted source
        // (only after verification passed). With replace enabled they are handled above.
        let merge_delete_dups = !(rt.replace_smaller || rt.replace_always);
        {
            let mut q = state.delete_queue.lock().unwrap();
            q.push(src.clone());
            if merge_delete_dups {
                for dup in &item.duplicate_sources {
                    if Path::new(dup).is_file() {
                        q.push(dup.clone());
                    }
                }
            }
        }
        if merge_delete_dups {
            for dup in &item.duplicate_sources {
                if Path::new(dup).is_file() {
                    state.logger.console_worker(&format!("Duplicate source queued for deletion:{}", dup), save_logs);
                }
            }
        }
        emit_worker(state, worker_no, "deleteThisFile", index, json!({}));
        state.logger.console_worker(&format!("File queued for deletion:{}", src), save_logs);
    }

    if rt.replace_smaller || rt.replace_always {
        if will_replace {
            match replace_original(&src, &actual_path) {
                Ok(new_path) => {
                    let err_text = format!(
                        "{}\n Deleting original file: {}\n Moving new file to original folder: {} to {}",
                        outcome.error_log, src, actual_path, new_path
                    );
                    emit_worker(state, worker_no, "originalReplaced", index, json!({"preset": item.preset, "status_text": "Original replaced", "error": err_text}));
                    state.logger.append(LogKind::Replaced, &format!("{}\n", new_path));
                    // Same-duration duplicate sources are only removed after the winning source
                    // was verified and actually replaced.
                    for dup in &item.duplicate_sources {
                        if !Path::new(dup).is_file() {
                            continue;
                        }
                        match std::fs::remove_file(dup) {
                            Ok(_) => {
                                state.manifests.clear_failure(dup);
                                state.logger.console(&format!(
                                    "Duplicate source replaced:{} (merged with {} -> {})",
                                    dup, src, new_path
                                ));
                            }
                            Err(e) => {
                                state.logger.console(&format!("Failed to delete duplicate source:{}: {}", dup, e));
                            }
                        }
                    }
                    prune_destination_dirs(item, &job);
                    state.manifests.clear_failure(&src);
                    state.logger.console_worker(&format!("Original file replaced:{} to {}", src, new_path), save_logs);
                    state.bump(|c| c.success += 1);
                    let rec = build_conversion_record(
                        worker_no, item, rt, &job, &probe, Some(&spec), Some(&plan), "original_replaced", &src,
                        src_size_bytes, &original_fingerprint, &original_fingerprint_error, &new_path,
                        &output_fingerprint, &output_fingerprint_error, None, None, None,
                    );
                    append_history(state, &rec);
                }
                Err(e) => {
                    let msg = format!("{}\n HBBatchBeast ALERT: Error replacing original file\n{}", outcome.error_log, e);
                    emit_worker(state, worker_no, "error", index, json!({"preset": item.preset, "status_text": "Error", "error": msg}));
                    state.manifests.record_failure(&src, &item.preset, &msg);
                    state.bump(|c| c.error += 1);
                    let rec = build_conversion_record(
                        worker_no, item, rt, &job, &probe, Some(&spec), Some(&plan), "error", &src,
                        src_size_bytes, &original_fingerprint, &original_fingerprint_error, &actual_path,
                        &output_fingerprint, &output_fingerprint_error, None,
                        Some("replace_original_failed".into()), Some(truncate_detail(&msg)),
                    );
                    append_history(state, &rec);
                }
            }
        } else {
            emit_worker(
                state,
                worker_no,
                "originalNotReplaced",
                index,
                json!({"preset": item.preset, "status_text": "Original not replaced: New file is larger", "error": outcome.error_log}),
            );
            let marked_path = if Path::new(&src).exists() {
                match mark_av1x(state, &src) {
                    Ok(p) => p,
                    Err(e) => {
                        state.logger.console(&format!("Mark _av1x failed: {}: {}", src, e));
                        src.clone()
                    }
                }
            } else {
                src.clone()
            };
            let original_marked_path = if marked_path != src { Some(marked_path.clone()) } else { None };
            state.manifests.clear_failure(&src);
            if marked_path != src {
                state.manifests.clear_failure(&marked_path);
            }
            state.logger.console_worker(&format!("Original not replaced: New file is larger:{}", src), save_logs);
            // The converted output is larger than the source: delete it so it does not
            // linger in the staging/temp folder, and prune any empty subdirectories.
            let mut output_deleted = false;
            if Path::new(&actual_path).is_file() {
                match std::fs::remove_file(&actual_path) {
                    Ok(_) => {
                        output_deleted = true;
                        state.logger.console(&format!("Deleted larger output:{}", actual_path));
                    }
                    Err(e) => state.logger.console(&format!("Failed to delete larger output:{}: {}", actual_path, e)),
                }
            }
            prune_destination_dirs(item, &job);
            state.bump(|c| c.success += 1);
            let reason = format!(
                "output_not_smaller: original={} bytes, output={} bytes{}",
                original_size,
                new_size,
                if output_deleted { "; output_deleted" } else { "" }
            );
            let rec = build_conversion_record(
                worker_no, item, rt, &job, &probe, Some(&spec), Some(&plan), "original_not_replaced", &src,
                src_size_bytes, &original_fingerprint, &original_fingerprint_error, &actual_path,
                &output_fingerprint, &output_fingerprint_error, original_marked_path,
                Some(reason),
                None,
            );
            append_history(state, &rec);
        }
        return;
    }

    emit_worker(state, worker_no, "success", index, json!({"preset": item.preset, "status_text": "Success", "error": outcome.error_log}));
    state.manifests.clear_failure(&src);
    state.bump(|c| c.success += 1);
    let rec = build_conversion_record(
        worker_no, item, rt, &job, &probe, Some(&spec), Some(&plan), "success", &src,
        src_size_bytes, &original_fingerprint, &original_fingerprint_error, &actual_path,
        &output_fingerprint, &output_fingerprint_error, None, None, None,
    );
    append_history(state, &rec);
}

fn split_fingerprint_result(
    res: Result<std::io::Result<String>, tokio::task::JoinError>,
) -> (Option<String>, Option<String>) {
    match res {
        Ok(Ok(v)) => (Some(v), None),
        Ok(Err(e)) => (None, Some(format!("fingerprint failed: {}", e))),
        Err(e) => (None, Some(format!("fingerprint task failed: {}", e))),
    }
}

async fn original_fingerprint_for(src: &str) -> (Option<String>, Option<String>) {
    let p = PathBuf::from(src);
    let res = tokio::task::spawn_blocking(move || hash::fingerprint_file(&p)).await;
    split_fingerprint_result(res)
}

fn truncate_detail(s: &str) -> String {
    s.chars().take(4000).collect()
}

fn file_name_of(path: &str) -> String {
    Path::new(path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string())
}

fn append_history(state: &EngineState, rec: &ConversionRecord) {
    if let Err(e) = history::append_record(&state.paths, rec) {
        state.logger.console(&format!("Conversion history record failed: {}: {}", rec.output_path, e));
    }
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn build_conversion_record(
    worker_no: u32,
    item: &QueueItem,
    rt: &RuntimeSettings,
    job: &ValidatedJob,
    probe: &ProbeResult,
    spec: Option<&CommandSpec>,
    plan: Option<&AutoPlan>,
    result: &str,
    src: &str,
    original_size_bytes: u64,
    original_fingerprint: &Option<String>,
    original_fingerprint_error: &Option<String>,
    output_path: &str,
    output_fingerprint: &Option<String>,
    output_fingerprint_error: &Option<String>,
    original_marked_path: Option<String>,
    reason: Option<String>,
    error: Option<String>,
) -> ConversionRecord {
    let (folder, folder_source) = folder_key_for(src, &job.sources);
    let mut rec = ConversionRecord::default();
    rec.schema = 2;
    rec.record_kind = "conversion".into();
    rec.time = Local::now().to_rfc3339();
    rec.file_mtime = if output_path.is_empty() { None } else { history::mtime_rfc3339(Path::new(output_path)) };
    rec.worker = Some(worker_no);
    rec.result = result.to_string();
    rec.reason = reason;
    rec.error = error;
    rec.folder = folder;
    rec.folder_source = folder_source.to_string();
    rec.original_path = Some(src.to_string());
    rec.original_name = Some(file_name_of(src));
    rec.original_size_bytes = Some(original_size_bytes);
    rec.original = Some(OriginalFacts::from_media(&probe.facts));
    rec.original_fingerprint = original_fingerprint.clone();
    rec.original_fingerprint_error = original_fingerprint_error.clone();
    rec.original_marked_path = original_marked_path;
    rec.config = Some(ConversionConfig {
        engine: if rt.handbrake_mode { "HandBrakeCLI" } else { "FFmpeg" }.to_string(),
        preset: item.preset.clone(),
        command: spec.map(|s| s.display()).unwrap_or_default(),
        auto_params: if rt.handbrake_mode { plan.map(|p| p.log_summary()).unwrap_or_default() } else { String::new() },
        container: job.container.clone(),
        replace_original_smaller: rt.replace_smaller,
        replace_original_always: rt.replace_always,
        delete_source_files: rt.delete_source_files,
        temp_toggle: rt.temp_toggle,
        auto_hw_decoding: rt.auto_hw_decoding,
        auto_deinterlace: rt.auto_deinterlace,
    });
    rec.destination_path = Some(item.destination.clone());
    rec.destination_final = Some(item.destination_final.clone());
    rec.output_path = output_path.to_string();
    rec.output_name = file_name_of(output_path);
    rec.output_size_bytes = if output_path.is_empty() { 0 } else { std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0) };
    rec.output_fingerprint = output_fingerprint.clone();
    rec.fingerprint_kind = FINGERPRINT_KIND.to_string();
    rec.output_fingerprint_error = output_fingerprint_error.clone();
    rec
}

/// Add `_av1x` to a source filename (before extension). Returns the unchanged path if already marked.
fn mark_av1x(state: &EngineState, src: &str) -> Result<String, String> {
    let path = Path::new(src);
    let name = path.file_name().and_then(|f| f.to_str()).ok_or_else(|| "missing file name".to_string())?;
    let (stem, ext_part) = match name.rfind('.') {
        Some(pos) => (&name[..pos], &name[pos..]),
        None => (name, ""),
    };
    if stem.to_lowercase().ends_with("_av1x") {
        return Ok(src.to_string());
    }
    let new_name = format!("{}_av1x{}", stem, ext_part);
    let new_path = path.parent().map(|p| p.join(&new_name)).unwrap_or_else(|| PathBuf::from(&new_name));
    if new_path.exists() {
        return Err(format!("target exists: {}", new_path.display()));
    }
    std::fs::rename(path, &new_path).map_err(|e| e.to_string())?;
    let new_s = new_path.to_string_lossy().to_string();
    state.logger.console(&format!("Marked _av1x: {} -> {}", src, new_s));
    Ok(new_s)
}

/// Mark a per-file encoder failure by adding `_av1x` to the still-existing source.
fn mark_failed_source(state: &EngineState, src: &str) -> String {
    if !Path::new(src).exists() {
        return src.to_string();
    }
    match mark_av1x(state, src) {
        Ok(p) => p,
        Err(e) => {
            state.logger.console(&format!("Mark _av1x failed: {}: {}", src, e));
            src.to_string()
        }
    }
}

fn log_destination(item: &QueueItem, rt: &RuntimeSettings) -> String {
    if rt.temp_toggle && !item.destination_final.is_empty() {
        item.destination_final.clone()
    } else {
        item.destination.clone()
    }
}

fn copy_fallback_target(item: &QueueItem, src: &str, rt: &RuntimeSettings) -> String {
    let file_name = Path::new(src).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "copy".into());
    let base = if rt.temp_toggle && !item.destination_final.is_empty() { &item.destination_final } else { &item.destination };
    let parent = Path::new(base).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    parent.join(file_name).to_string_lossy().to_string()
}

fn replace_original(src: &str, actual_dst: &str) -> Result<String, String> {
    let new_file_name = Path::new(actual_dst).file_name().map(|f| f.to_string_lossy().to_string()).ok_or_else(|| "missing destination file name".to_string())?;
    let parent = Path::new(src).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let new_path = parent.join(new_file_name);
    std::fs::remove_file(src).map_err(|e| e.to_string())?;
    move_overwrite(Path::new(actual_dst), &new_path).map_err(|e| e.to_string())?;
    Ok(new_path.to_string_lossy().to_string())
}

fn move_corrupted(state: &EngineState, rt: &RuntimeSettings, worker_no: u32, src: &str) {
    if !rt.move_corrupt || rt.corrupt_dir.is_empty() {
        return;
    }
    let file_end = Path::new(src).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let dest = Path::new(&rt.corrupt_dir).join(&file_end);
    let dest_s = dest.to_string_lossy().to_string();
    state.logger.console_worker(&format!("Moving corrupt file:{} to {}", src, dest_s), rt.save_worker_logs);
    match move_overwrite(Path::new(src), &dest) {
        Ok(_) => state.logger.console_worker(&format!("Moving corrupt file successful:{} to {}", src, dest_s), rt.save_worker_logs),
        Err(_) => state.logger.console_worker(&format!("Moving corrupt file unsuccessful:{} to {}", src, dest_s), rt.save_worker_logs),
    }
    let _ = worker_no;
}

async fn process_health_item(state: &Arc<EngineState>, worker_no: u32, item: &QueueItem, rt: &RuntimeSettings, probe: &ProbeResult) {
    let index = item.index;
    let src = item.source.clone();
    let save_logs = rt.save_worker_logs;
    let ffmpeg = match state.bins() {
        Ok(b) => b.ffmpeg,
        Err(e) => {
            let msg = format!("Binaries not available: {}\n", e);
            emit_worker(state, worker_no, "error", index, json!({"preset": "Health check", "status_text": "Error", "error": msg}));
            state.bump(|c| c.error += 1);
            return;
        }
    };
    let spec = command::health_thorough(&ffmpeg, Path::new(&src));
    state.logger.append(LogKind::Command, &format!("{}\n", spec.display()));
    state.logger.console_worker(&format!("Sending command to sub-worker:{}", spec.display()), save_logs);
    let frame_raw = probe.frame_count_raw.clone();
    let outcome = run_process(state, worker_no, index, rt, &spec, frame_raw.as_deref(), "percentage", true, None).await;

    if outcome.cancelled {
        emit_worker(state, worker_no, "cancelled", index, json!({"preset": item.preset, "status_text": "Cancelled", "error": outcome.error_log}));
        state.bump(|c| c.cancel += 1);
        return;
    }

    if outcome.exit_code == Some(0) {
        state.logger.append(LogKind::Healthy, &format!("{}\n", src));
        emit_worker(state, worker_no, "success", index, json!({"preset": item.preset, "status_text": "Success", "error": outcome.error_log}));
        state.logger.console_worker(&format!("No errors found with this file:{}", src), save_logs);
        state.bump(|c| c.success += 1);
        return;
    }

    // Failed health check
    if rt.repair_attempt {
        if let Some(source_dur_raw) = probe.duration_raw.clone() {
            // legacy writes ErrorLog right after starting the repair attempt
            state.logger.append(LogKind::Error, &error_log_text(&src, &outcome.error_log, save_logs, &Local::now()));

            let repaired = repaired_path(&src);
            let rspec = command::repair(&ffmpeg, Path::new(&src), Path::new(&repaired), &rt.crf_repair_value);
            state.logger.append(LogKind::Command, &format!("{}\n", rspec.display()));
            let routcome = run_process(state, worker_no, index, rt, &rspec, frame_raw.as_deref(), "repairPercentage", true, None).await;
            if routcome.cancelled {
                emit_worker(state, worker_no, "cancelled", index, json!({"preset": item.preset, "status_text": "Cancelled", "error": routcome.error_log}));
                let _ = std::fs::remove_file(&repaired);
                state.bump(|c| c.cancel += 1);
                return;
            }
            if routcome.exit_code != Some(0) {
                emit_worker(state, worker_no, "unableToRepair", index, json!({"preset": item.preset, "status_text": "Unable to repair file", "error": routcome.error_log}));
                move_corrupted(state, rt, worker_no, &src);
                state.bump(|c| c.error += 1);
                return;
            }
            // check repaired duration equals source duration (legacy parseInt compare)
            let rprobe = probe::probe(&ffmpeg.with_file_name("ffprobe.exe"), Path::new(&repaired)).await;
            let src_len = js_parse_int(&source_dur_raw);
            let rep_len = rprobe.duration_raw.as_deref().and_then(js_parse_int);
            if src_len.is_some() && src_len == rep_len {
                emit_worker(state, worker_no, "repaired", index, json!({"preset": item.preset, "status_text": "File repaired. Please inspect files.", "error": routcome.error_log}));
                move_corrupted(state, rt, worker_no, &src);
                state.bump(|c| c.success += 1);
            } else {
                let _ = std::fs::remove_file(&repaired);
                emit_worker(state, worker_no, "unableToRepair", index, json!({"preset": item.preset, "status_text": "Unable to repair file", "error": routcome.error_log}));
                move_corrupted(state, rt, worker_no, &src);
                state.bump(|c| c.error += 1);
            }
            return;
        } else {
            emit_worker(state, worker_no, "unableToRepair", index, json!({"preset": item.preset, "status_text": "Unable to repair file", "error": outcome.error_log}));
            move_corrupted(state, rt, worker_no, &src);
            state.logger.append(LogKind::Error, &error_log_text(&src, &outcome.error_log, save_logs, &Local::now()));
            state.bump(|c| c.error += 1);
            return;
        }
    }

    emit_worker(state, worker_no, "error", index, json!({"preset": item.preset, "status_text": "Error", "error": outcome.error_log}));
    state.logger.console_worker(&format!("Sub worker error when processing:{}", src), save_logs);
    move_corrupted(state, rt, worker_no, &src);
    state.logger.append(LogKind::Error, &error_log_text(&src, &outcome.error_log, save_logs, &Local::now()));
    state.bump(|c| c.error += 1);
}

fn finish_run(state: &Arc<EngineState>) {
    if state.run_finished.swap(true, Ordering::SeqCst) {
        return;
    }
    // delete queued source files
    let del: Vec<String> = {
        let mut q = state.delete_queue.lock().unwrap();
        q.drain(..).collect()
    };
    for p in del {
        if Path::new(&p).exists() {
            state.logger.console(&format!("Deleting source file:{}", p));
            if std::fs::remove_file(&p).is_err() {
                state.logger.console(&format!("Deleting source file failed:{}", p));
            }
        }
    }

    let counters = *state.counters.lock().unwrap();
    let mode = state.mode();
    let job = state.last_job.lock().unwrap().clone();
    let goal = *state.scan_goal.lock().unwrap();

    if let Some(job) = job {
        if let Some(g) = goal {
            let line = scans_line(g.legacy_total_found, g.un_converted_files, counters.dispatched as usize, &job.preset_text, &Local::now());
            state.logger.append(LogKind::Scans, &line);
        }
    }

    if mode == Some(ModeKind::HealthCheck) {
        let healthy = counters.success;
        let corrupt = counters.error;
        let denom = healthy + corrupt;
        let percent = if denom == 0 { "NaN".to_string() } else { format!("{:.2}", (healthy as f64 / denom as f64) * 100.0) };
        state.emit(json!({"kind":"health_stats","healthy":healthy,"corrupt":corrupt,"percent":percent}));
    }

    state.set_phase(Phase::Finished);
    state.emit_run_state(Phase::Finished, "Finished");
    state.logger.console("All workers complete");
    state.logger.console("Finished");
    *state.finished_at.lock().unwrap() = Some(Instant::now());
    state.periodic_active.store(false, Ordering::SeqCst);
}

// ---------- controls ----------

pub fn pause_queue(state: &Arc<EngineState>, daily: bool) {
    state.pause.store(true, Ordering::SeqCst);
    state.paused_by_daily.store(daily, Ordering::SeqCst);
    state.write_queue_gate("0");
    state.set_phase(Phase::Paused);
    let text = if daily { "Paused by daily scan scheduler" } else { "Paused by user" };
    state.emit_run_state(Phase::Paused, text);
    state.logger.console("Queue pause initiated.");
}

pub fn continue_queue(state: &Arc<EngineState>) {
    state.pause.store(false, Ordering::SeqCst);
    state.paused_by_daily.store(false, Ordering::SeqCst);
    state.write_queue_gate("1");
    if state.phase() == Phase::Paused {
        state.set_phase(Phase::Running);
    }
    state.emit_run_state(Phase::Running, "Running");
    state.logger.console("Continue queue initiated.");
    state.pause_notify.notify_waiters();
}

/// Let the currently running items finish, skip all remaining queued items, then stop and exit.
pub fn stop_after_current(state: &Arc<EngineState>) {
    let phase = state.phase();
    if phase != Phase::Running && phase != Phase::Paused {
        return;
    }
    if state.draining_stop.swap(true, Ordering::SeqCst) {
        return;
    }
    state.logger.console("Graceful stop requested: finishing current items, skipping remaining queue, then exit.");
    // Release any workers waiting in the pause loop so they observe draining_stop and exit.
    state.pause.store(false, Ordering::SeqCst);
    state.paused_by_daily.store(false, Ordering::SeqCst);
    state.pause_notify.notify_waiters();
    state.emit(json!({"kind": "draining_stop"}));
}

pub fn stop_queue(state: &Arc<EngineState>) {
    state.stop.store(true, Ordering::SeqCst);
    state.pause.store(false, Ordering::SeqCst);
    state.logger.console("Stop initiated.");
    {
        let flags: Vec<Arc<AtomicBool>> = state.worker_cancels.lock().unwrap().values().cloned().collect();
        for f in flags {
            f.store(true, Ordering::SeqCst);
        }
    }
    {
        let w = state.workers.lock().unwrap();
        for (_no, wr) in w.iter() {
            wr.cancel.store(true, Ordering::SeqCst);
            if let Some(pid) = wr.child_pid {
                kill_tree(pid);
            }
        }
    }
    let qlen = state.queue.lock().unwrap().len();
    state.next_index.store(qlen, Ordering::SeqCst);
    state.pause_notify.notify_waiters();
    state.set_phase(Phase::Finished);
    state.emit_run_state(Phase::Finished, "Finished");
}

pub fn cancel_item(state: &Arc<EngineState>, worker_no: u32) {
    worker_cancel_flag(state, worker_no).store(true, Ordering::SeqCst);
    let w = state.workers.lock().unwrap();
    if let Some(wr) = w.get(&worker_no) {
        wr.cancel.store(true, Ordering::SeqCst);
        if let Some(pid) = wr.child_pid {
            kill_tree(pid);
        }
    }
}

pub fn set_items_checked(state: &Arc<EngineState>, indices: Vec<usize>, checked: bool) {
    let mut q = state.queue.lock().unwrap();
    for i in indices {
        if let Some(item) = q.get_mut(i) {
            item.checked = checked;
        }
    }
}

pub fn clear_log_file(state: &EngineState, kind: LogKind) {
    let p = state.paths.log(kind);
    let _ = std::fs::write(p, b"");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Paths;
    use crate::validate::{validate, ValidateOutcome};
    use chrono::Local;
    use std::collections::HashMap;

    #[test]
    fn handbrake_percent_parsing() {
        assert_eq!(parse_handbrake_percent("Encoding: task 1 of 1, 45.67 %"), Some("45.67 %".to_string())); // legacy 6-char window
        assert_eq!(parse_handbrake_percent("Encoding: task 1 of 1, 45.67%"), Some(" 45.67%".to_string()));
        assert_eq!(parse_handbrake_percent("  12.34%"), Some(" 12.34%".to_string()));
        assert_eq!(parse_handbrake_percent("%"), None);
    }

    #[test]
    fn ffmpeg_percent_parsing() {
        assert_eq!(parse_ffmpeg_percent("frame=   50 fps=25 q=28", Some("100")), Some("50.00%".to_string()));
        assert_eq!(parse_ffmpeg_percent("frame=   50 fps=25", None), Some("NaN%".to_string()));
        assert_eq!(parse_ffmpeg_percent("no frame here", Some("100")), None);
    }

    #[test]
    fn js_parse_int_semantics() {
        assert_eq!(js_parse_int("30.500000"), Some(30));
        assert_eq!(js_parse_int("  -12abc"), Some(-12));
        assert_eq!(js_parse_int("abc"), None);
    }

    fn rt() -> RuntimeSettings {
        RuntimeSettings::default()
    }

    #[test]
    fn property_filter_include_any_and_all() {
        let raw = json!({"streams": [{"codec_name": "h264", "channels": 2}]});
        let mut r = rt();
        r.include_any = true;
        r.include_filter = "codec_name: 'h264'".into();
        let (ok, reason) = apply_property_filters(&raw, &r, 0);
        assert!(ok);
        assert!(reason.contains("Include: codec_name: 'h264' "));

        let mut r2 = rt();
        r2.include_any = true;
        r2.include_filter = "codec_name: 'hevc'".into();
        let (ok2, reason2) = apply_property_filters(&raw, &r2, 0);
        assert!(!ok2);
        assert_eq!(reason2, "Excluded, does not meet 'Include' conditions");

        // legacy all-check: validateArray.length + 1 == filter count
        let mut r3 = rt();
        r3.include_all = true;
        r3.include_filter = "codec_name: 'h264',codec_name: 'hevc'".into();
        let (ok3, _) = apply_property_filters(&raw, &r3, 0);
        assert!(ok3); // 1 match + 1 == 2 filters
    }

    #[test]
    fn property_filter_exclude_and_size() {
        let raw = json!({"streams": [{"codec_name": "h264"}]});
        let mut r = rt();
        r.exclude_any = true;
        r.exclude_filter = "codec_name: 'h264'".into();
        let (ok, reason) = apply_property_filters(&raw, &r, 0);
        assert!(!ok);
        assert!(reason.contains("Exclude: codec_name: 'h264' "));

        let mut r2 = rt();
        r2.min_size_on = true;
        r2.min_size_mb = 10.0;
        let (ok2, reason2) = apply_property_filters(&raw, &r2, 5_000_000);
        assert!(!ok2);
        assert_eq!(reason2, "File below minimum MB size ");
        let (ok3, _) = apply_property_filters(&raw, &r2, 20_000_000);
        assert!(ok3);
    }

    #[test]
    fn repaired_path_appends_suffix() {
        assert_eq!(repaired_path(r"C:\a\b.mp4"), r"C:\a\b_repaired_file.mp4");
        assert_eq!(repaired_path(r"C:\a\b"), r"C:\a\b_repaired_file");
    }

    // ----- integration with real binaries -----

    struct Fix {
        dir: tempfile::TempDir,
        state: Arc<EngineState>,
        src: PathBuf,
        dst: PathBuf,
        form: FormState,
    }

    fn alert_map() -> HashMap<String, String> {
        let mut m = HashMap::new();
        for id in [
            "alert_validation_custom_preset_1", "alert_validation_custom_preset_2", "alert_validation_custom_preset_3",
            "alert_validation_filenamesuffix_1", "alert_validation_filenamesuffix_2", "alert_validation_filenamesuffix_3",
            "alert_validation_source_folderno_1", "alert_validation_source_folderno_2", "alert_validation_source_folderno_3",
            "alert_validation_temp_folderno_1", "alert_validation_temp_folderno_2", "alert_validation_temp_folderno_3",
            "alert_validation_dest_folderno_1", "alert_validation_dest_folderno_2", "alert_validation_dest_folderno_3",
            "alert_validation_container", "alert_validation_corrupt_file_folder_1", "alert_validation_corrupt_file_folder_2",
            "alert_validation_source_folder_exist_1", "alert_validation_source_folder_exist_2",
            "alert_validation_tempOn_tempinside_source_1", "alert_validation_tempOn_tempinside_source_2", "alert_validation_tempOn_tempinside_source_3",
            "alert_validation_tempOn_destinside_source_1", "alert_validation_tempOn_destinside_source_2", "alert_validation_tempOn_destinside_source_3",
            "alert_validation_tempOff_destinside_source_1", "alert_validation_tempOff_destinside_source_2", "alert_validation_tempOff_destinside_source_3",
            "alert_validation_tempOn_err_creating_temp_1", "alert_validation_tempOn_temp_not_exist_1", "alert_validation_tempOn_temp_not_exist_2",
            "alert_validation_tempOff_err_creating_dest_1", "alert_validation_tempOff_dest_not_exist_1", "alert_validation_tempOff_dest_not_exist_2",
            "alert_validation_tempOn_err_creating_dest_1", "alert_validation_tempOn_dest_not_exist_1", "alert_validation_tempOn_dest_not_exist_2",
            "alert_validation_HandBrake_or_FFmpeg", "alert_validation_standard_or_custom",
            "alert_validation_scan_interval_min", "alert_validation_worker_numbers",
            "alert_validation_daily_run_time", "alert_validation_daily_run_time_end",
        ] {
            m.insert(id.to_string(), id.to_string());
        }
        m
    }


    /// Legacy upstream test clips; public source trees carry a copy under `testdata/`.
    fn test_input_folder() -> PathBuf {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let legacy = repo.join("electron-legacy").join("TestInputFolder");
        if legacy.is_dir() {
            legacy
        } else {
            repo.join("testdata").join("TestInputFolder")
        }
    }

    fn mk_fixture() -> Fix {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        paths.ensure_layout();
        let logger = Logger::new(paths.clone(), None);
        let manifests = Arc::new(ManifestStore::load(&paths));
        let bins = crate::paths::resolve_binaries(Path::new(env!("CARGO_MANIFEST_DIR")));
        assert!(bins.is_ok(), "binaries: {:?}", bins.err());
        let state = Arc::new(EngineState::new(paths.clone(), logger, bins, manifests, None));
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        let mut form = FormState::default();
        form.source_path = src.to_string_lossy().to_string();
        form.destination_path = dst.to_string_lossy().to_string();
        form.handbrake_mode = true;
        form.custom_preset_toggle = true;
        form.custom_preset_string = "--preset-import-file \"A.json\" -Z \"AV1\"".into();
        form.file_name_suffix_toggle = true;
        form.file_name_suffix = "_av1".into();
        form.container = ".mkv".into();
        form.auto_create_folders_toggle = true;
        form.replace_original_file_if_converted_is_smaller_toggle = true;
        form.worker_instance_number = "2".into();
        form.save_worker_logs_toggle = true;
        Fix { dir, state, src, dst, form }
    }

    async fn wait_finished(state: &Arc<EngineState>, secs: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(secs) {
            if state.phase() == Phase::Finished {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    async fn wait_phase(state: &Arc<EngineState>, want: Phase, secs: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(secs) {
            if state.phase() == want {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        false
    }

    fn make_job(form: &FormState, mode: ModeKind) -> ValidatedJob {
        match validate(form, mode, &alert_map(), &Local::now()) {
            ValidateOutcome::Ok { job } => job,
            other => panic!("validate: {:?}", other),
        }
    }

    fn ffmpeg_form(f: &Fix, preset: &str) -> FormState {
        let mut form = f.form.clone();
        form.handbrake_mode = false;
        form.ffmpeg_mode = true;
        form.custom_preset_string = preset.to_string();
        form.container = ".mp4".into();
        form
    }

    async fn run_to_completion(state: &Arc<EngineState>, job: ValidatedJob, secs: u64) {
        let st = state.clone();
        tokio::spawn(async move { start_scan(st, job).await });
        assert!(wait_finished(state, secs).await, "run did not finish");
    }

    #[tokio::test]
    async fn copy_task_completes_and_logs() {
        let f = mk_fixture();
        let mut form = f.form.clone();
        form.copy_srt_files_toggle = true;
        std::fs::write(f.src.join("sub.srt"), b"subtitle").unwrap();
        let job = make_job(&form, ModeKind::ScanAndConvert);
        run_to_completion(&f.state, job, 10).await;
        assert!(f.dst.join("sub.srt").exists());
        assert_eq!(std::fs::read(f.dst.join("sub.srt")).unwrap(), b"subtitle");
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.success, 1);
    }

    #[tokio::test]
    async fn unchecked_item_is_skipped_not_selected() {
        let f = mk_fixture();
        std::fs::write(f.src.join("a.mp4"), b"x").unwrap();
        let form = ffmpeg_form(&f, "-y -c copy, -f mp4");
        let job = make_job(&form, ModeKind::ScanOnly);
        let st = f.state.clone();
        tokio::spawn(async move { start_scan(st, job).await });
        assert!(wait_phase(&f.state, Phase::Scanned, 5).await);
        set_items_checked(&f.state, vec![0], false);
        let st2 = f.state.clone();
        tokio::spawn(async move { launch_workers(st2).await });
        assert!(wait_finished(&f.state, 10).await);
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.other, 1);
        assert_eq!(counters.success, 0);
    }

    #[tokio::test]
    async fn ffmpeg_conversion_with_replacement_and_always_branch() {
        let f = mk_fixture();
        let sample = test_input_folder().join("Test file 1.mp4");
        std::fs::copy(&sample, f.src.join("clip.mp4")).unwrap();
        // CRF 51 -> tiny output, smaller than source -> replace original
        let form = ffmpeg_form(&f, "-y, -c:v libx264 -crf 51 -f mp4");
        let job = make_job(&form, ModeKind::ScanAndConvert);
        run_to_completion(&f.state, job, 60).await;
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.success, 1, "counters {:?}", counters);
        assert!(!f.src.join("clip.mp4").exists(), "original should be deleted");
        assert!(f.src.join("clip_av1.mp4").exists(), "new file should be moved to source dir");
        let replaced = std::fs::read_to_string(f.state.paths.log(LogKind::Replaced)).unwrap();
        assert!(replaced.contains("clip_av1.mp4"));

        // conversion history: original + output fingerprints, folder, config
        let recs = crate::history::load_records(&f.state.paths);
        assert_eq!(recs.len(), 1, "records {:?}", recs);
        let rec = &recs[0];
        assert_eq!(rec.record_kind, "conversion");
        assert_eq!(rec.result, "original_replaced");
        assert_eq!(rec.worker, Some(1));
        assert!(rec.original_path.as_deref().unwrap().ends_with("clip.mp4"));
        assert_eq!(rec.original_marked_path, None);
        assert_eq!(rec.original_size_bytes, Some(std::fs::metadata(&sample).unwrap().len()));
        assert!(rec.original.as_ref().unwrap().duration_secs.unwrap_or(0.0) > 0.0);
        let sample_fp = crate::hash::fingerprint_file(&sample).unwrap();
        assert_eq!(rec.original_fingerprint.as_deref(), Some(sample_fp.as_str()));
        assert!(rec.original_fingerprint_error.is_none());
        let cfg = rec.config.as_ref().unwrap();
        assert_eq!(cfg.engine, "FFmpeg");
        assert!(cfg.command.contains("libx264"));
        assert_eq!(cfg.container, ".mp4");
        assert!(cfg.replace_original_smaller);
        assert!(rec.output_path.ends_with("clip_av1.mp4"));
        assert_eq!(rec.output_name, "clip_av1.mp4");
        let out_path = f.src.join("clip_av1.mp4");
        assert_eq!(rec.output_size_bytes, std::fs::metadata(&out_path).unwrap().len());
        let out_fp = crate::hash::fingerprint_file(&out_path).unwrap();
        assert_eq!(rec.output_fingerprint.as_deref(), Some(out_fp.as_str()));
        assert!(rec.output_fingerprint_error.is_none());
        assert_eq!(rec.fingerprint_kind, crate::hash::FINGERPRINT_KIND);

        // CRF 0 -> huge output, larger than source -> not replaced, source marked _av1x
        let g = mk_fixture();
        std::fs::copy(&sample, g.src.join("clip.mp4")).unwrap();
        let form2 = ffmpeg_form(&g, "-y, -c:v libx264 -crf 0 -preset ultrafast -f mp4");
        let job2 = make_job(&form2, ModeKind::ScanAndConvert);
        run_to_completion(&g.state, job2, 120).await;
        let c2 = *g.state.counters.lock().unwrap();
        assert_eq!(c2.success, 1, "counters {:?}", c2);
        assert!(!g.src.join("clip.mp4").exists(), "original renamed to _av1x");
        assert!(g.src.join("clip_av1x.mp4").exists(), "original marked _av1x");
        assert!(!g.dst.join("clip_av1.mp4").exists(), "larger output must be deleted");
        assert_eq!(std::fs::read_dir(&g.dst).unwrap().count(), 0, "staging folder stays empty (root kept)");
        let replaced2 = std::fs::read_to_string(g.state.paths.log(LogKind::Replaced)).unwrap();
        assert!(replaced2.trim().is_empty());
        let recs2 = crate::history::load_records(&g.state.paths);
        assert_eq!(recs2.len(), 1, "records2 {:?}", recs2);
        let rec2 = &recs2[0];
        assert_eq!(rec2.result, "original_not_replaced");
        let reason2 = rec2.reason.as_deref().unwrap_or("");
        assert!(reason2.contains("output_not_smaller"), "reason: {}", reason2);
        assert!(reason2.contains("original=") && reason2.contains("output="));
        assert!(reason2.contains("output_deleted"), "reason: {}", reason2);
        assert!(rec2.error.is_none());
        assert!(rec2.output_path.ends_with("clip_av1.mp4"));
        assert!(rec2.original_marked_path.as_deref().unwrap().ends_with("clip_av1x.mp4"));
        assert!(rec2.output_fingerprint.as_deref().unwrap().len() == 16);
        let marked_fp = crate::hash::fingerprint_file(&g.src.join("clip_av1x.mp4")).unwrap();
        assert_eq!(rec2.original_fingerprint.as_deref(), Some(marked_fp.as_str()));
    }

    #[tokio::test]
    async fn nested_staging_dirs_are_created_lazily_and_pruned() {
        let f = mk_fixture();
        let sample = test_input_folder().join("Test file 1.mp4");
        std::fs::create_dir_all(f.src.join("sub")).unwrap();
        std::fs::copy(&sample, f.src.join("sub").join("clip.mp4")).unwrap();
        let form = ffmpeg_form(&f, "-y, -c:v libx264 -crf 51 -f mp4");
        let job = make_job(&form, ModeKind::ScanOnly);
        let st = f.state.clone();
        tokio::spawn(async move { start_scan(st, job).await });
        assert!(wait_phase(&f.state, Phase::Scanned, 5).await);
        // Scan builds the queue without creating any output subdirectories.
        assert!(!f.dst.join("sub").exists(), "scan must not create staging subdirs");
        assert_eq!(f.state.queue.lock().unwrap().len(), 1);
        let st2 = f.state.clone();
        tokio::spawn(async move { launch_workers(st2).await });
        assert!(wait_finished(&f.state, 60).await);
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.success, 1, "counters {:?}", counters);
        assert!(f.src.join("sub").join("clip_av1.mp4").exists());
        assert!(!f.src.join("sub").join("clip.mp4").exists());
        // After the replaced file moved back to the source folder, the empty staging subdir is gone.
        assert!(!f.dst.join("sub").exists(), "empty staging subdir should be pruned");
        // The configured staging root itself is kept.
        assert!(f.dst.is_dir());
        assert_eq!(std::fs::read_dir(f.state.paths.pending_outputs_dir()).map(|r| r.count()).unwrap_or(0), 0);
    }

    #[tokio::test]
    async fn stop_after_current_finishes_current_and_skips_rest() {
        let f = mk_fixture();
        let ff = f.state.bins().unwrap().ffmpeg.clone();
        let clip = f.dir.path().join("gen.mp4");
        let status = std::process::Command::new(&ff)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=25:duration=2", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(status.success());
        std::fs::copy(&clip, f.src.join("a.mp4")).unwrap();
        std::fs::copy(&clip, f.src.join("b.mp4")).unwrap();
        let mut form = ffmpeg_form(&f, "-re -y, -c:v libx264 -preset ultrafast -crf 51 -f mp4");
        form.worker_instance_number = "1".into();
        let job = make_job(&form, ModeKind::ScanAndConvert);
        let st = f.state.clone();
        tokio::spawn(async move { start_scan(st, job).await });
        assert!(wait_phase(&f.state, Phase::Running, 5).await);
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop_after_current(&f.state);
        assert!(wait_finished(&f.state, 30).await);
        let c = *f.state.counters.lock().unwrap();
        assert_eq!(c.success, 1, "counters {:?}", c);
        assert_eq!(c.dispatched, 1, "no new item should be picked after the current one: {:?}", c);
        // one source replaced by its `_av1` output, the other left untouched
        let names: Vec<String> = std::fs::read_dir(&f.src).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names.len(), 2, "sources: {:?}", names);
        assert_eq!(names.iter().filter(|n| n.ends_with("_av1.mp4")).count(), 1, "names: {:?}", names);
        assert_eq!(names.iter().filter(|n| *n == "a.mp4" || *n == "b.mp4").count(), 1, "names: {:?}", names);
        assert_eq!(std::fs::read_dir(f.state.paths.pending_outputs_dir()).map(|r| r.count()).unwrap_or(0), 0);
    }

    #[test]
    fn iso_title_parsing_and_helpers() {
        let sample = r#"noise
JSON Title Set: {
  "MainFeature": 4,
  "TitleList": [
    {"Index": 1, "Duration": {"Ticks": 3420000}, "AudioList": []},
    {"Index": 3, "Duration": {"Ticks": 9000000}, "AudioList": [{"Format": "AC3"}]},
    {"Index": 4, "Duration": {"Ticks": 18000000}, "AudioList": [{"Format": "AC3"}]},
    {"Index": 8, "Duration": {"Ticks": 9000000}, "AudioList": []}
  ]
}"#;
        let titles = parse_iso_title_set(sample).unwrap();
        assert_eq!(titles, vec![IsoTitle { index: 3, seconds: 100.0 }, IsoTitle { index: 4, seconds: 200.0 }]);
        assert_eq!(concat_escape(r"C:\out\a b'c.mkv"), "C:/out/a b'\\''c.mkv");
        assert_eq!(iso_part_path(r"C:\out\x_av1.mkv", 3), r"C:\out\x_av1.part3.mkv");
        assert_eq!(map_progress_output(" 45.67 %", Some((50.0, 50.0))), "72.84%");
        assert_eq!(map_progress_output(" 45.67 %", None), " 45.67 %");
        assert!(parse_iso_title_set("no json here").is_err());
    }

    #[tokio::test]
    async fn verify_generated_output_checks_duration_and_decode() {
        let f = mk_fixture();
        let bins = f.state.bins().unwrap();
        let sample = test_input_folder().join("Test file 1.mp4");
        let sample_s = sample.to_string_lossy().to_string();
        let p = probe::probe(&bins.ffprobe, &sample).await;
        assert!(p.facts.probe_ok);
        let dur = p.facts.duration_secs.unwrap();
        assert!(verify_generated_output(&bins.ffmpeg, &bins.ffprobe, &sample_s, Some(dur)).await.is_ok());
        assert!(verify_generated_output(&bins.ffmpeg, &bins.ffprobe, &sample_s, Some(dur + 100.0)).await.is_err());
        let bad = f.dir.path().join("bad.mkv");
        std::fs::write(&bad, b"not a video").unwrap();
        assert!(verify_generated_output(&bins.ffmpeg, &bins.ffprobe, &bad.to_string_lossy(), None).await.is_err());
    }

    #[tokio::test]
    async fn failing_encoder_writes_failure_archive_and_error_log() {
        let f = mk_fixture();
        std::fs::write(f.src.join("bad.mp4"), b"not a video").unwrap();
        // bogus input -> ffmpeg exits non-zero and produces no output
        let form = ffmpeg_form(&f, "-y, -c:v libx264 -f mp4");
        let job = make_job(&form, ModeKind::ScanAndConvert);
        run_to_completion(&f.state, job, 30).await;
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.error, 1);
        assert!(!f.src.join("bad.mp4").exists(), "failed source renamed");
        assert!(f.src.join("bad_av1x.mp4").exists(), "failed source marked _av1x");
        let failed = std::fs::read_to_string(f.state.paths.log(LogKind::FailedArchive)).unwrap();
        assert!(failed.contains("bad_av1x.mp4"));
        let master = std::fs::read_to_string(f.state.paths.log(LogKind::Master)).unwrap();
        assert!(master.contains("NO OUTPUT FILE PRODUCED"));
        assert!(master.contains("Marked _av1x:"));
        let recs = crate::history::load_records(&f.state.paths);
        assert_eq!(recs.len(), 1, "failure record expected: {:?}", recs);
        let rec = &recs[0];
        assert_eq!(rec.record_kind, "conversion");
        assert_eq!(rec.result, "error");
        assert_eq!(rec.reason.as_deref(), Some("no_output_file_produced"));
        assert!(rec.error.as_deref().unwrap_or("").contains("NO OUTPUT FILE PRODUCED"));
        assert!(rec.original_path.as_deref().unwrap().ends_with("bad.mp4"));
        assert!(rec.original_marked_path.as_deref().unwrap().ends_with("bad_av1x.mp4"));
        assert!(rec.original_fingerprint.as_deref().unwrap().len() == 16);
        assert!(rec.config.as_ref().unwrap().command.contains("libx264"));
        assert!(rec.output_path.is_empty());
        assert!(rec.output_fingerprint.is_none());
    }

    #[tokio::test]
    async fn health_check_marks_healthy_and_corrupt() {
        let f = mk_fixture();
        let sample = test_input_folder().join("Test file 1.mp4");
        let corrupt = test_input_folder()
            .join("Corruptfile (1).avi");
        std::fs::copy(&sample, f.src.join("ok.mp4")).unwrap();
        std::fs::copy(&corrupt, f.src.join("bad.avi")).unwrap();
        let mut form = f.form.clone();
        form.custom_preset_string = "-v error, -f null".into();
        form.repair_attempt = false;
        form.move_corrupt_files_toggle = false;
        let job = make_job(&form, ModeKind::HealthCheck);
        run_to_completion(&f.state, job, 60).await;
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.success, 1, "counters {:?}", counters);
        assert_eq!(counters.error, 1, "counters {:?}", counters);
        let healthy = std::fs::read_to_string(f.state.paths.log(LogKind::Healthy)).unwrap();
        assert!(healthy.contains("ok.mp4"));
        assert!(!healthy.contains("bad.avi"));
        assert!(!std::fs::read_to_string(f.state.paths.log(LogKind::Error)).unwrap().is_empty());
    }

    #[tokio::test]
    async fn pause_continue_and_cancel_controls() {
        let f = mk_fixture();
        // generate a 2 second testsrc clip to encode
        let ff = f.state.bins().unwrap().ffmpeg.clone();
        let clip = f.src.join("slow.mp4");
        let status = std::process::Command::new(&ff)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=25:duration=2", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(status.success());
        // -re makes ffmpeg read at native frame rate so it runs ~2s
        let form = ffmpeg_form(&f, "-re -y, -c:v libx264 -preset ultrafast -crf 51 -f mp4");
        let job = make_job(&form, ModeKind::ScanAndConvert);
        let st = f.state.clone();
        tokio::spawn(async move { start_scan(st, job).await });
        assert!(wait_phase(&f.state, Phase::Running, 5).await);
        pause_queue(&f.state, false);
        assert_eq!(f.state.phase(), Phase::Paused);
        tokio::time::sleep(Duration::from_millis(300)).await;
        continue_queue(&f.state);
        assert!(wait_finished(&f.state, 30).await);
        assert_eq!(f.state.counters.lock().unwrap().success, 1);

        // cancel item on a fresh slow clip
        let g = mk_fixture();
        let ff2 = g.state.bins().unwrap().ffmpeg.clone();
        std::process::Command::new(&ff2)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=25:duration=4", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(g.src.join("slow2.mp4"))
            .status()
            .unwrap();
        let form2 = ffmpeg_form(&g, "-re -y, -c:v libx264 -preset ultrafast -crf 51 -f mp4");
        let job2 = make_job(&form2, ModeKind::ScanAndConvert);
        let st2 = g.state.clone();
        tokio::spawn(async move { start_scan(st2, job2).await });
        assert!(wait_phase(&g.state, Phase::Running, 5).await);
        tokio::time::sleep(Duration::from_millis(300)).await;
        cancel_item(&g.state, 1);
        assert!(wait_finished(&g.state, 15).await);
        assert_eq!(g.state.counters.lock().unwrap().cancel, 1);
        // Cancelling must delete the incomplete staging output and leave no dirs/files behind.
        assert_eq!(std::fs::read_dir(&g.dst).unwrap().count(), 0, "partial output must be cleaned up");
    }

    #[tokio::test]
    async fn cancel_between_stages_persists_and_blocks_next_process() {
        let f = mk_fixture();
        let ff = f.state.bins().unwrap().ffmpeg.clone();
        let marker = f.dst.join("should_not_exist.mkv");
        // Cancel requested while no child process is registered (e.g. during ffprobe/verify).
        cancel_item(&f.state, 7);
        assert!(is_worker_cancelled(&f.state, 7));
        let spec = CommandSpec {
            program: ff,
            args: vec!["-hide_banner".into(), "-y".into(), "-f".into(), "lavfi".into(), "-i".into(), "testsrc=size=16x16:rate=1:duration=1".into(), marker.to_string_lossy().to_string()],
        };
        let outcome = run_process(&f.state, 7, 0, &RuntimeSettings::default(), &spec, None, "percentage", false, None).await;
        assert!(outcome.cancelled, "already-cancelled worker must not start another process");
        assert!(!marker.exists(), "cancelled process must not run");
        reset_worker_cancel(&f.state, 7);
        assert!(!is_worker_cancelled(&f.state, 7));
    }

    #[tokio::test]
    async fn health_repair_attempt_unable_and_moves_corrupt() {
        let f = mk_fixture();
        let corrupt = test_input_folder()
            .join("Corruptfile (1).avi");
        std::fs::copy(&corrupt, f.src.join("bad.avi")).unwrap();
        let corrupt_dir = f.dir.path().join("corrupt");
        std::fs::create_dir_all(&corrupt_dir).unwrap();
        let mut form = f.form.clone();
        form.custom_preset_string = "-v error, -f null".into();
        form.repair_attempt = true;
        form.move_corrupt_files_toggle = true;
        form.corrupt_destination_path = corrupt_dir.to_string_lossy().to_string();
        let job = make_job(&form, ModeKind::HealthCheck);
        run_to_completion(&f.state, job, 60).await;
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.error, 1, "counters {:?}", counters);
        assert!(corrupt_dir.join("bad.avi").exists(), "corrupt file should be moved");
        assert!(!f.src.join("bad.avi").exists());
        assert!(!std::fs::read_to_string(f.state.paths.log(LogKind::Error)).unwrap().is_empty());
    }

    #[tokio::test]
    async fn stop_queue_kills_workers_without_finishing_logs() {
        let f = mk_fixture();
        let ff = f.state.bins().unwrap().ffmpeg.clone();
        std::process::Command::new(&ff)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=25:duration=4", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(f.src.join("long.mp4"))
            .status()
            .unwrap();
        let form = ffmpeg_form(&f, "-re -y, -c:v libx264 -preset ultrafast -crf 51 -f mp4");
        let job = make_job(&form, ModeKind::ScanAndConvert);
        let st = f.state.clone();
        tokio::spawn(async move { start_scan(st, job).await });
        assert!(wait_phase(&f.state, Phase::Running, 5).await);
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop_queue(&f.state);
        assert!(wait_finished(&f.state, 10).await);
        assert!(f.state.stop.load(Ordering::SeqCst));
        assert_eq!(f.state.counters.lock().unwrap().success, 0);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(std::fs::read_dir(&f.dst).unwrap().count(), 0, "stop must delete the partial output");
        let scans = std::fs::read_to_string(f.state.paths.log(LogKind::Scans)).unwrap();
        assert!(scans.is_empty(), "stop must not append Scans.txt: {}", scans);
    }

    #[tokio::test]
    #[ignore]
    async fn real_preset_autoparams_e2e() {
        let preset_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("presets").join("AV1.json");
        if !preset_path.exists() {
            eprintln!("bundled AV1.json preset not found, skipping");
            return;
        }
        let f = mk_fixture();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let gbr = repo.join("backup").join("phase7").join("gbr_tag.mkv");
        let normal = repo.join("backup").join("phase7").join("normal.mp4");
        let inter = repo.join("backup").join("phase2").join("interlaced.mkv");
        if !gbr.exists() || !normal.exists() || !inter.exists() {
            eprintln!("synthetic test clips missing, skipping");
            return;
        }
        std::fs::copy(&gbr, f.src.join("gbr_tag.mkv")).unwrap();
        std::fs::copy(&normal, f.src.join("normal.mp4")).unwrap();
        std::fs::copy(&inter, f.src.join("interlaced.mkv")).unwrap();

        let mut form = f.form.clone();
        form.handbrake_mode = true;
        form.ffmpeg_mode = false;
        form.custom_preset_string = format!("--preset-import-file \"{}\" -Z \"AV1\"", preset_path.display());
        form.container = ".mkv".into();
        form.file_name_suffix = "_av1".into();
        form.file_name_suffix_toggle = true;
        form.replace_original_file_if_converted_is_smaller_toggle = true;
        form.worker_instance_number = "2".into();
        form.auto_hw_decoding_toggle = true;
        form.auto_deinterlace_toggle = true;
        let job = make_job(&form, ModeKind::ScanAndConvert);
        run_to_completion(&f.state, job, 180).await;
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.success, 3, "counters {:?}", counters);
        assert_eq!(counters.error, 0);

        let master = std::fs::read_to_string(f.state.paths.log(LogKind::Master)).unwrap();
        assert!(master.contains("AutoParams gbr_tag.mkv: nvdec=off:color_space=gbr; decomb=off:progressive"), "{}", master);
        assert!(master.contains("AutoParams normal.mp4: nvdec=on; decomb=off:progressive"), "{}", master);
        assert!(master.contains("AutoParams interlaced.mkv: nvdec=on; decomb=on:field_order=tt"), "{}", master);

        let cmds = std::fs::read_to_string(f.state.paths.log(LogKind::Command)).unwrap();
        let lines: Vec<&str> = cmds.lines().collect();
        assert_eq!(lines.len(), 3, "{}", cmds);
        let l_gbr = lines.iter().find(|l| l.contains("gbr_tag.mkv")).unwrap();
        let l_norm = lines.iter().find(|l| l.contains("normal.mp4")).unwrap();
        let l_inter = lines.iter().find(|l| l.contains("interlaced.mkv")).unwrap();
        assert!(!l_gbr.contains("--enable-hw-decoding"));
        assert!(l_norm.contains("--enable-hw-decoding nvdec"));
        assert!(!l_norm.contains("--decomb"));
        assert!(l_inter.contains("--enable-hw-decoding nvdec"));
        assert!(l_inter.contains("--decomb --comb-detect"));

        // toggles off -> no auto args at all
        let g = mk_fixture();
        std::fs::copy(&normal, g.src.join("normal.mp4")).unwrap();
        let mut form2 = g.form.clone();
        form2.handbrake_mode = true;
        form2.ffmpeg_mode = false;
        form2.custom_preset_string = format!("--preset-import-file \"{}\" -Z \"AV1\"", preset_path.display());
        form2.auto_hw_decoding_toggle = false;
        form2.auto_deinterlace_toggle = false;
        let job2 = make_job(&form2, ModeKind::ScanAndConvert);
        run_to_completion(&g.state, job2, 120).await;
        assert_eq!(g.state.counters.lock().unwrap().success, 1);
        let master2 = std::fs::read_to_string(g.state.paths.log(LogKind::Master)).unwrap();
        assert!(master2.contains("AutoParams normal.mp4: nvdec=disabled:setting; decomb=disabled:setting"), "{}", master2);
        let cmds2 = std::fs::read_to_string(g.state.paths.log(LogKind::Command)).unwrap();
        assert!(!cmds2.contains("--enable-hw-decoding"));
        assert!(!cmds2.contains("--decomb"));
    }

    #[tokio::test]
    async fn duplicate_merge_replaces_both_sources_after_success() {
        let f = mk_fixture();
        let sample = test_input_folder().join("Test file 1.mp4");
        std::fs::copy(&sample, f.src.join("dup.mp4")).unwrap();
        std::fs::copy(&sample, f.src.join("dup.wmv")).unwrap();
        let form = ffmpeg_form(&f, "-y, -c:v libx264 -crf 51 -f mp4");
        let job = make_job(&form, ModeKind::ScanAndConvert);
        run_to_completion(&f.state, job, 60).await;
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.success, 1, "counters {:?}", counters);
        assert!(f.src.join("dup_av1.mp4").exists(), "converted output moved into source dir");
        assert!(!f.src.join("dup.mp4").exists(), "winning source replaced");
        assert!(!f.src.join("dup.wmv").exists(), "duplicate source removed after replace");
        let master = std::fs::read_to_string(f.state.paths.log(LogKind::Master)).unwrap();
        assert!(master.contains("Merged duplicate sources:"), "{}", master);
        assert!(master.contains("Duplicate source replaced:"), "{}", master);
    }

    #[tokio::test]
    async fn duplicate_merge_keeps_both_sources_when_output_not_smaller() {
        let f = mk_fixture();
        let sample = test_input_folder().join("Test file 1.mp4");
        std::fs::copy(&sample, f.src.join("dup.mp4")).unwrap();
        std::fs::copy(&sample, f.src.join("dup.wmv")).unwrap();
        let form = ffmpeg_form(&f, "-y, -c:v libx264 -crf 0 -preset ultrafast -f mp4");
        let job = make_job(&form, ModeKind::ScanAndConvert);
        run_to_completion(&f.state, job, 120).await;
        let counters = *f.state.counters.lock().unwrap();
        assert_eq!(counters.success, 1, "counters {:?}", counters);
        assert!(f.src.join("dup_av1x.mp4").exists(), "winning source marked _av1x");
        assert!(f.src.join("dup.wmv").exists(), "duplicate source kept when not replaced");
        assert!(!f.src.join("dup_av1.mp4").exists(), "larger output deleted");
    }
}
