#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autoparams;
mod command;
mod config;
mod engine;
mod folder_key;
mod hash;
mod hbupdate;
mod history;
mod logging;
mod machine;
mod manifests;
mod paths;
mod presets;
mod probe;
mod queue;
mod scheduler;
mod toolsupdate;
mod tray;
mod validate;

use chrono::Local;
use config::{ConfigAlert, FormState};
use engine::{EngineState, RuntimeSettings};
use logging::{emit, Logger};
use manifests::ManifestStore;
use paths::{resolve_binaries, LogKind, Paths};
use probe::js_to_string;
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{Manager, State, WindowEvent};
use validate::{ModeKind, ValidateOutcome, ValidatedJob};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BootstrapData {
    version: String,
    data_dir: String,
    log_dir: String,
    bins_error: Option<String>,
    form: FormState,
    config_alert: Option<ConfigAlert>,
    first_run: bool,
    auto_start: bool,
    platform: String,
    lang: String,
}

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
fn bootstrap(state: State<'_, Arc<EngineState>>) -> BootstrapData {
    let st = state.inner();
    let loaded = config::load(&st.paths);
    st.logger.console("HBBatchBeast loaded");
    if loaded.first_run {
        st.logger.console("First run: default configuration");
    } else {
        match &loaded.alert {
            None => {
                st.logger.console("Loading configuration file");
                st.logger.console("Configuration file loaded");
            }
            Some(_) => {
                st.logger.console("Unable to load configuration file");
            }
        }
    }
    *st.config_doc.lock().unwrap() = Some(loaded.doc.clone());
    st.manifests.migrate_av1x(&loaded.doc, &st.logger);
    let bins_error = st.bins().err();
    if let Some(e) = &bins_error {
        st.logger.console(&format!("Binaries error: {}", e));
    }
    let auto_start = loaded.form.run_on_program_startup_toggle && bins_error.is_none();
    BootstrapData {
        version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: st.paths.data.to_string_lossy().to_string(),
        log_dir: st.paths.logs_dir.to_string_lossy().to_string(),
        bins_error,
        form: loaded.form,
        config_alert: loaded.alert,
        first_run: loaded.first_run,
        auto_start,
        platform: "win32".to_string(),
        lang: config::lang(&loaded.doc),
    }
}

#[tauri::command]
fn set_language(state: State<'_, Arc<EngineState>>, lang: String) -> Result<String, String> {
    let st = state.inner();
    let mut doc = st.config_doc.lock().unwrap().clone().unwrap_or_else(config::default_doc);
    let norm = config::set_lang(&mut doc, &lang);
    config::save(&st.paths, &doc)?;
    *st.config_doc.lock().unwrap() = Some(doc);
    tray::set_language(st.app.as_ref(), &norm);
    Ok(norm)
}

#[tauri::command]
fn save_config(state: State<'_, Arc<EngineState>>, form: FormState) -> Result<serde_json::Value, String> {
    let st = state.inner();
    st.logger.console("Saving configuration settings");
    let mut doc = st.config_doc.lock().unwrap().clone().unwrap_or_else(config::default_doc);
    form.apply_to_config(&mut doc);
    config::save(&st.paths, &doc)?;
    *st.config_doc.lock().unwrap() = Some(doc.clone());
    st.logger.console("Configuration settings saved");
    Ok(doc)
}

#[tauri::command]
fn validate_job(state: State<'_, Arc<EngineState>>, form: FormState, mode: String, alert_texts: serde_json::Value) -> ValidateOutcome {
    let mode_kind = ModeKind::parse(&mode).unwrap_or(ModeKind::ScanAndConvert);
    let mut map = HashMap::new();
    if let Some(o) = alert_texts.as_object() {
        for (k, v) in o {
            if let Some(s) = v.as_str() {
                map.insert(k.clone(), s.to_string());
            }
        }
    }
    let outcome = validate::validate(&form, mode_kind, &map, &Local::now());
    if matches!(outcome, ValidateOutcome::Deferred { .. }) {
        state.daily_armed.store(true, Ordering::SeqCst);
    }
    outcome
}

#[tauri::command]
fn start_scan(state: State<'_, Arc<EngineState>>, job: ValidatedJob) {
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        engine::start_scan(st, job).await;
    });
}

#[tauri::command]
fn update_runtime_settings(state: State<'_, Arc<EngineState>>, settings: RuntimeSettings) {
    *state.runtime.write().unwrap() = settings;
}

#[tauri::command]
fn launch_workers(state: State<'_, Arc<EngineState>>) {
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        engine::launch_workers(st).await;
    });
}

#[tauri::command]
fn set_items_checked(state: State<'_, Arc<EngineState>>, indices: Vec<usize>, checked: bool) {
    engine::set_items_checked(state.inner(), indices, checked);
}

#[tauri::command]
fn pause_queue(state: State<'_, Arc<EngineState>>) {
    engine::pause_queue(state.inner(), false);
}

#[tauri::command]
fn continue_queue(state: State<'_, Arc<EngineState>>) {
    engine::continue_queue(state.inner());
}

#[tauri::command]
fn stop_queue(state: State<'_, Arc<EngineState>>) {
    engine::stop_queue(state.inner());
}

#[tauri::command]
fn stop_after_current(state: State<'_, Arc<EngineState>>) {
    engine::stop_after_current(state.inner());
}

#[tauri::command]
fn cancel_item(state: State<'_, Arc<EngineState>>, worker_no: u32) {
    engine::cancel_item(state.inner(), worker_no);
}

#[tauri::command]
fn retry_failed(state: State<'_, Arc<EngineState>>, paths: Option<Vec<String>>) -> Vec<String> {
    state.manifests.retry_failed(paths)
}

#[tauri::command]
fn unexclude_file(state: State<'_, Arc<EngineState>>, path: String) -> bool {
    state.manifests.unexclude(&path)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FailedView {
    path: String,
    time: String,
    preset: String,
    error: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ManifestLists {
    skipped: Vec<String>,
    failed: Vec<FailedView>,
}

#[tauri::command]
fn manifest_lists(state: State<'_, Arc<EngineState>>) -> ManifestLists {
    let skipped = state.manifests.skipped_list();
    let failed = state
        .manifests
        .failed_list()
        .into_iter()
        .map(|(path, e)| FailedView { path, time: e.time, preset: e.preset, error: e.error })
        .collect();
    ManifestLists { skipped, failed }
}

#[tauri::command]
fn clear_healthy_cache(state: State<'_, Arc<EngineState>>) {
    engine::clear_log_file(state.inner(), LogKind::Healthy);
}

#[tauri::command]
fn clear_replaced_cache(state: State<'_, Arc<EngineState>>) {
    engine::clear_log_file(state.inner(), LogKind::Replaced);
}

fn config_source_lines(state: &EngineState) -> Vec<String> {
    let doc = state.config_doc.lock().unwrap().clone().unwrap_or_else(config::default_doc);
    let form = FormState::from_config(&doc);
    form.source_path
        .split('\n')
        .map(|s| s.trim().trim_end_matches(['\\', '/']).to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[tauri::command]
async fn backfill_conversion_history(state: State<'_, Arc<EngineState>>) -> Result<history::BackfillSummary, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let logger = st.logger.clone();
        let sources = config_source_lines(&st);
        let app = logger.app.clone();
        let summary = history::backfill_history(&logger, &sources, |done, total| {
            emit(&app, json!({"kind": "history_backfill", "done": done, "total": total}));
        });
        logger.console(&format!(
            "Conversion history backfill complete: total={} recorded={} skipped={} failed={}",
            summary.total, summary.recorded, summary.skipped, summary.failed
        ));
        summary
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn resolve_default_preset(state: State<'_, Arc<EngineState>>) -> presets::DefaultPreset {
    let st = state.inner();
    let res = presets::resolve_default_preset(&st.paths, st.bins(), &st.logger);
    if res.encoder != "unprobed" {
        st.set_encoder_hint(&res.encoder);
    }
    res
}

#[tauri::command]
fn recommend_settings(state: State<'_, Arc<EngineState>>, output_dir: Option<String>) -> machine::Recommendation {
    let st = state.inner();
    let mut hint = st.encoder_hint();
    if hint.is_empty() {
        let bins = st.bins();
        if bins.is_ok() {
            let res = presets::resolve_default_preset(&st.paths, bins, &st.logger);
            if res.encoder != "unprobed" {
                st.set_encoder_hint(&res.encoder);
            }
            hint = res.encoder;
        } else {
            hint = "unprobed".to_string();
        }
    }
    machine::build_recommendation(&hint, output_dir.as_deref())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolsStatus {
    ok: bool,
    error: Option<String>,
    handbrake: Option<String>,
    ffmpeg: Option<String>,
    ffprobe: Option<String>,
    target_dir: String,
}

#[tauri::command]
fn tools_status(state: State<'_, Arc<EngineState>>) -> ToolsStatus {
    let st = state.inner();
    let target_dir = paths::install_target_dir(&st.paths).to_string_lossy().to_string();
    match st.bins() {
        Ok(b) => ToolsStatus {
            ok: true,
            error: None,
            handbrake: Some(b.handbrake.to_string_lossy().to_string()),
            ffmpeg: Some(b.ffmpeg.to_string_lossy().to_string()),
            ffprobe: Some(b.ffprobe.to_string_lossy().to_string()),
            target_dir,
        },
        Err(e) => ToolsStatus { ok: false, error: Some(e), handbrake: None, ffmpeg: None, ffprobe: None, target_dir },
    }
}

#[tauri::command]
fn refresh_binaries(state: State<'_, Arc<EngineState>>) -> Result<(), String> {
    let st = state.inner();
    let bins = resolve_binaries(&st.paths.exe_dir);
    match bins {
        Ok(b) => {
            st.set_bins(Ok(b));
            Ok(())
        }
        Err(e) => {
            st.set_bins(Err(e.clone()));
            Err(e)
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolsDownloadResult {
    installed: Vec<String>,
    errors: Vec<String>,
}

#[tauri::command]
async fn download_missing_tools(state: State<'_, Arc<EngineState>>) -> Result<ToolsDownloadResult, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let dir = paths::install_target_dir(&st.paths);
        let mut installed: Vec<String> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        let need_hb = !dir.join("HandBrakeCLI.exe").is_file();
        let need_ffmpeg = !dir.join("ffmpeg.exe").is_file();
        let need_ffprobe = !dir.join("ffprobe.exe").is_file();
        if need_hb {
            match hbupdate::install_handbrake_missing(&dir) {
                Ok(_) => installed.push("HandBrakeCLI.exe".to_string()),
                Err(e) => errors.push(format!("HandBrakeCLI: {}", e)),
            }
        }
        if need_ffmpeg || need_ffprobe {
            match toolsupdate::install_ffmpeg_missing(&dir) {
                Ok(_) => {
                    if need_ffmpeg {
                        installed.push("ffmpeg.exe".to_string());
                    }
                    if need_ffprobe {
                        installed.push("ffprobe.exe".to_string());
                    }
                }
                Err(e) => errors.push(format!("FFmpeg/FFprobe: {}", e)),
            }
        }
        let resolved = resolve_binaries(&st.paths.exe_dir);
        let resolved_text = if resolved.is_ok() { "ok".to_string() } else { "missing".to_string() };
        st.logger.console(&format!(
            "Tools download: installed=[{}] errors=[{}] resolved={}",
            installed.join(", "),
            errors.join("; "),
            resolved_text
        ));
        st.set_bins(resolved);
        ToolsDownloadResult { installed, errors }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn handbrake_version(state: State<'_, Arc<EngineState>>) -> Result<String, String> {
    let hb = state.bins().map(|b| b.handbrake)?;
    tokio::task::spawn_blocking(move || hbupdate::query_local_version(&hb))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn check_handbrake_update(
    state: State<'_, Arc<EngineState>>,
) -> Result<hbupdate::HandBrakeUpdateInfo, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let hb = st.bins().map(|b| b.handbrake)?;
        let info = hbupdate::check_for_update(&hb)?;
        st.logger.console(&format!(
            "HandBrakeCLI check: current={} latest={} update_available={}",
            info.current_version, info.latest_version, info.update_available
        ));
        Ok(info)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn update_handbrake(
    state: State<'_, Arc<EngineState>>,
    preset_text: Option<String>,
) -> Result<hbupdate::HandBrakeUpdateResult, String> {
    let st = state.inner().clone();
    let phase = st.phase();
    if matches!(phase, engine::Phase::Running | engine::Phase::Paused | engine::Phase::Scanning) {
        return Err("HandBrake update is only allowed while no scan or conversion is running".into());
    }
    tokio::task::spawn_blocking(move || {
        let res = {
            let bins = st.bins()?;
            let doc = st.config_doc.lock().unwrap().clone().unwrap_or_else(config::default_doc);
            let form = FormState::from_config(&doc);
            hbupdate::perform_update(&bins, &form, preset_text.as_deref())
        };
        match &res {
            Ok(r) => st.logger.console(&format!(
                "HandBrakeCLI updated: {} -> {} (backup: {})",
                r.old_version, r.version, r.backup_path
            )),
            Err(e) => st.logger.console(&format!("HandBrakeCLI update failed: {}", e)),
        }
        res
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn cleanup_av1x_suffixes(
    state: State<'_, Arc<EngineState>>,
    backup_file: Option<String>,
) -> Result<history::CleanupSummary, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let logger = st.logger.clone();
        let sources = config_source_lines(&st);
        let backup = backup_file.as_ref().map(std::path::PathBuf::from);
        let summary = history::cleanup_av1x(&logger, &st.manifests, backup.as_deref(), &sources);
        logger.console(&format!(
            "_av1x cleanup complete: renamed={} conflicts={} failed={} cleared_skipped={}",
            summary.renamed, summary.conflicts, summary.failed, summary.cleared_skipped
        ));
        summary
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_folder() -> Option<String> {
    tokio::task::spawn_blocking(|| rfd::FileDialog::new().pick_folder())
        .await
        .ok()
        .flatten()
        .map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
async fn pick_file() -> Option<String> {
    tokio::task::spawn_blocking(|| rfd::FileDialog::new().pick_file())
        .await
        .ok()
        .flatten()
        .map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn view_logs(state: State<'_, Arc<EngineState>>, log_type: String) -> bool {
    let p = if log_type == "History" {
        state.paths.log(LogKind::History)
    } else {
        state.paths.logs_dir.join(format!("{}.txt", log_type))
    };
    if p.exists() {
        opener::open(&p).is_ok()
    } else {
        false
    }
}

#[tauri::command]
fn view_folder(state: State<'_, Arc<EngineState>>, folder: Option<String>) -> bool {
    let p = match folder {
        Some(f) if !f.trim().is_empty() => std::path::PathBuf::from(f),
        _ => state.paths.logs_dir.clone(),
    };
    if p.exists() {
        opener::open(&p).is_ok()
    } else {
        false
    }
}

#[tauri::command]
fn open_url(url: String) -> bool {
    opener::open(url).is_ok()
}

#[tauri::command]
async fn load_media_info(state: State<'_, Arc<EngineState>>, path: String) -> Result<String, String> {
    let ffprobe = match state.bins() {
        Ok(b) => b.ffprobe,
        Err(e) => return Err(e),
    };
    let res = probe::probe(&ffprobe, Path::new(&path)).await;
    if !res.facts.probe_ok {
        return Ok("Could not extract info".to_string());
    }
    let mut out = String::new();
    if let Some(streams) = res.raw.get("streams").and_then(|s| s.as_array()) {
        for stream in streams {
            if let Some(obj) = stream.as_object() {
                for (k, v) in obj {
                    out.push_str(&format!("{}: '{}'\n", k, js_to_string(v)));
                }
                out.push('\n');
            }
        }
    }
    Ok(out)
}

#[tauri::command]
fn window_action(state: State<'_, Arc<EngineState>>, action: String) {
    let st = state.inner();
    let win = st.app.as_ref().and_then(|a| a.get_webview_window("main"));
    match action.as_str() {
        "close_confirmed" => {
            st.confirm_close.store(true, Ordering::SeqCst);
            if let Some(w) = win {
                let _ = w.close();
            }
        }
        "close" => {
            if let Some(w) = win {
                let _ = w.close();
            }
        }
        "minimize" => {
            if let Some(w) = win {
                let _ = w.minimize();
            }
        }
        "toggle_maximize" => {
            if let Some(w) = win {
                if w.is_maximized().unwrap_or(false) {
                    let _ = w.unmaximize();
                } else {
                    let _ = w.maximize();
                }
            }
        }
        "start_drag" => {
            if let Some(w) = win {
                let _ = w.start_dragging();
            }
        }
        "hide" => {
            if let Some(w) = win {
                let _ = w.hide();
            }
        }
        "show" => {
            if let Some(w) = win {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }
        _ => {}
    }
}

fn clamp_initial_window(win: &tauri::WebviewWindow) {
    let monitor = match win.current_monitor() {
        Ok(Some(m)) => m,
        _ => match win.primary_monitor() {
            Ok(Some(m)) => m,
            _ => return,
        },
    };
    let scale = if monitor.scale_factor() > 0.0 { monitor.scale_factor() } else { 1.0 };
    let logical_w = monitor.size().width as f64 / scale;
    let logical_h = monitor.size().height as f64 / scale;
    let target_w = 1400.0_f64.min((logical_w - 80.0).max(640.0));
    let target_h = 1000.0_f64.min((logical_h - 100.0).max(440.0));
    let _ = win.set_size(tauri::LogicalSize::new(target_w, target_h));
    let _ = win.center();
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let paths = Paths::detect();
            paths.ensure_layout();
            presets::ensure_bundled_presets(&paths);
            let lang = config::peek_lang(&paths);
            let logger = Logger::new(paths.clone(), Some(app.handle().clone()));
            let manifests = Arc::new(ManifestStore::load(&paths));
            let bins = resolve_binaries(&paths.exe_dir);
            let state = Arc::new(EngineState::new(paths, logger, bins, manifests, Some(app.handle().clone())));
            app.manage(state.clone());

            let _ = tray::build(app.handle(), &lang);
            scheduler::spawn(state.clone());

            if let Some(win) = app.get_webview_window("main") {
                clamp_initial_window(&win);
                let st = state.clone();
                win.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        if !st.confirm_close.load(Ordering::SeqCst) {
                            api.prevent_close();
                            st.emit(json!({"kind": "close_requested"}));
                        }
                    }
                    WindowEvent::Resized(_) => {
                        if let Some(w) = st.app.as_ref().and_then(|a| a.get_webview_window("main")) {
                            if w.is_minimized().unwrap_or(false) {
                                let _ = w.hide();
                            }
                        }
                    }
                    _ => {}
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_version,
            bootstrap,
            save_config,
            set_language,
            validate_job,
            start_scan,
            update_runtime_settings,
            launch_workers,
            set_items_checked,
            pause_queue,
            continue_queue,
            stop_queue,
            stop_after_current,
            cancel_item,
            retry_failed,
            unexclude_file,
            manifest_lists,
            clear_healthy_cache,
            clear_replaced_cache,
            backfill_conversion_history,
            resolve_default_preset,
            recommend_settings,
            tools_status,
            refresh_binaries,
            download_missing_tools,
            handbrake_version,
            check_handbrake_update,
            update_handbrake,
            cleanup_av1x_suffixes,
            pick_folder,
            pick_file,
            view_logs,
            view_folder,
            open_url,
            load_media_info,
            window_action
        ])
        .run(tauri::generate_context!())
        .expect("error while running hbbatchbeast");
}
