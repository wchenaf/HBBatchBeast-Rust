use crate::engine::{self, EngineState, Phase};
use crate::validate::{hhmm_to_minutes, in_daily_window, ModeKind};
use chrono::{DateTime, Local, Timelike};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const STALL_TIMEOUT_SECS: u64 = 180;

/// Spawn the 1-second scheduler loop.
pub fn spawn(state: Arc<EngineState>) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            tick(&state, Local::now());
        }
    });
}

/// One scheduler tick (exposed with explicit `now` for tests).
pub fn tick(state: &Arc<EngineState>, now: DateTime<Local>) {
    let now_min = now.hour() * 60 + now.minute();
    let phase = state.phase();
    let job = state.last_job.lock().ok().and_then(|g| g.clone());

    let (daily_enabled, daily_start, daily_end, periodic_scanning, interval_secs, mode, preset_error) = match &job {
        Some(j) => (
            j.daily_enabled && j.mode != ModeKind::HealthCheck,
            hhmm_to_minutes(&j.daily_start),
            hhmm_to_minutes(&j.daily_end),
            j.periodic_scanning && j.mode != ModeKind::HealthCheck,
            j.scan_interval_secs,
            j.mode,
            false,
        ),
        None => (false, None, None, false, 0, ModeKind::ScanAndConvert, false),
    };

    // 1. daily window auto pause / continue
    if daily_enabled {
        if let (Some(s), Some(e)) = (daily_start, daily_end) {
            let within = in_daily_window(now_min, s, e);
            if phase == Phase::Paused && state.paused_by_daily.load(Ordering::SeqCst) && within {
                engine::continue_queue(state);
            } else if phase == Phase::Running && !within && !state.pause.load(Ordering::SeqCst) {
                engine::pause_queue(state, true);
            }
            if state.daily_armed.load(Ordering::SeqCst) && within {
                state.daily_armed.store(false, Ordering::SeqCst);
                state.emit(json!({"kind": "daily_window_open"}));
            }
        }
    }

    // 2. after finished: daily 5s restart or periodic countdown
    if state.phase() == Phase::Finished && !state.stop.load(Ordering::SeqCst) && mode != ModeKind::HealthCheck {
        if daily_enabled {
            let elapsed = state.finished_at.lock().ok().and_then(|g| *g).map(|t| t.elapsed());
            if let Some(el) = elapsed {
                if el >= Duration::from_secs(5) && !state.rescan_emitted.swap(true, Ordering::SeqCst) {
                    state.emit(json!({"kind": "rescan_due", "mode": "scanandconvert"}));
                }
            }
        } else if periodic_scanning && interval_secs > 0 {
            if !state.periodic_active.swap(true, Ordering::SeqCst) {
                state.periodic_remaining.store(interval_secs, Ordering::SeqCst);
            }
            if !state.rescan_emitted.load(Ordering::SeqCst) {
                let rem = state.periodic_remaining.load(Ordering::SeqCst);
                if rem == 0 {
                    if !state.rescan_emitted.swap(true, Ordering::SeqCst) {
                        state.emit(json!({"kind": "rescan_due", "mode": "scanandconvert"}));
                    }
                } else {
                    let nr = rem - 1;
                    state.periodic_remaining.store(nr, Ordering::SeqCst);
                    state.emit(json!({"kind": "timer", "remaining": nr}));
                    if nr == 0 && !state.rescan_emitted.swap(true, Ordering::SeqCst) {
                        state.emit(json!({"kind": "rescan_due", "mode": "scanandconvert"}));
                    }
                }
            }
        }
    }

    // 3. 180 second stall timeout (HandBrake batch mode only, not paused)
    if state.phase() == Phase::Running && !state.pause.load(Ordering::SeqCst) && mode != ModeKind::HealthCheck {
        let handbrake_mode = state.runtime.read().map(|r| r.handbrake_mode).unwrap_or(false);
        if handbrake_mode {
            let to_cancel: Vec<u32> = state
                .workers
                .lock()
                .map(|w| {
                    w.iter()
                        .filter(|(_, wr)| wr.last_progress_at.elapsed() >= Duration::from_secs(STALL_TIMEOUT_SECS))
                        .map(|(n, _)| *n)
                        .collect()
                })
                .unwrap_or_default();
            for n in to_cancel {
                state.logger.console(&format!("Worker {} 180 second timeout, cancelling item", n));
                engine::cancel_item(state, n);
            }
        }
    }

    let _ = preset_error;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FormState;
    use crate::logging::Logger;
    use crate::manifests::ManifestStore;
    use crate::paths::Paths;
    use crate::validate::{validate, ValidateOutcome, ValidatedJob};
    use chrono::TimeZone;
    use std::collections::HashMap;

    fn texts() -> HashMap<String, String> {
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

    fn state_with_job(tweak: impl FnOnce(&mut FormState)) -> (tempfile::TempDir, Arc<EngineState>) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        paths.ensure_layout();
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
        form.container = ".mkv".into();
        form.auto_create_folders_toggle = true;
        tweak(&mut form);
        let logger = Logger::new(paths.clone(), None);
        let manifests = Arc::new(ManifestStore::load(&paths));
        let state = Arc::new(EngineState::new(paths, logger, Ok(crate::paths::Binaries { handbrake: "hb".into(), ffmpeg: "ff".into(), ffprobe: "fp".into() }), manifests, None));
        let job: ValidatedJob = match validate(&form, ModeKind::ScanAndConvert, &texts(), &t(10, 0)) {
            ValidateOutcome::Ok { job } => job,
            other => panic!("{:?}", other),
        };
        *state.last_job.lock().unwrap() = Some(job);
        *state.mode.lock().unwrap() = Some(ModeKind::ScanAndConvert);
        (dir, state)
    }

    fn t(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 28, h, m, 0).unwrap()
    }

    #[test]
    fn daily_window_pauses_and_continues_automatically() {
        let (_d, state) = state_with_job(|f| {
            f.daily_scanning_toggle = true;
            f.daily_run_time = "09:00".into();
            f.daily_run_time_end = "17:00".into();
            f.worker_instance_number = "1".into();
        });
        state.set_phase(Phase::Running);
        tick(&state, t(20, 0));
        assert_eq!(state.phase(), Phase::Paused);
        assert!(state.paused_by_daily.load(Ordering::SeqCst));
        assert_eq!(std::fs::read_to_string(&state.paths.queue_start_stop).unwrap(), "0");

        tick(&state, t(10, 0));
        assert_eq!(state.phase(), Phase::Running);
        assert!(!state.paused_by_daily.load(Ordering::SeqCst));
        assert_eq!(std::fs::read_to_string(&state.paths.queue_start_stop).unwrap(), "1");
    }

    #[test]
    fn daily_armed_emits_window_open_event_only_when_inside() {
        let (_d, state) = state_with_job(|f| {
            f.daily_scanning_toggle = true;
            f.daily_run_time = "09:00".into();
            f.daily_run_time_end = "17:00".into();
        });
        state.set_phase(Phase::Scanned);
        state.daily_armed.store(true, Ordering::SeqCst);
        tick(&state, t(20, 0));
        assert!(state.daily_armed.load(Ordering::SeqCst));
        tick(&state, t(10, 0));
        assert!(!state.daily_armed.load(Ordering::SeqCst));
    }

    #[test]
    fn periodic_countdown_decrements_and_finishes_with_rescan_flag() {
        let (_d, state) = state_with_job(|f| {
            f.periodic_scanning_toggle = true;
            f.periodic_scan_interval = "5".into();
        });
        state.set_phase(Phase::Finished);
        *state.finished_at.lock().unwrap() = Some(Instant::now());
        state.periodic_active.store(false, Ordering::SeqCst);
        state.rescan_emitted.store(false, Ordering::SeqCst);
        tick(&state, t(12, 0));
        assert!(state.periodic_active.load(Ordering::SeqCst));
        assert_eq!(state.periodic_remaining.load(Ordering::SeqCst), 4);
        tick(&state, t(12, 0));
        assert_eq!(state.periodic_remaining.load(Ordering::SeqCst), 3);
        tick(&state, t(12, 0));
        assert_eq!(state.periodic_remaining.load(Ordering::SeqCst), 2);
        tick(&state, t(12, 0));
        assert_eq!(state.periodic_remaining.load(Ordering::SeqCst), 1);
        tick(&state, t(12, 0));
        assert_eq!(state.periodic_remaining.load(Ordering::SeqCst), 0);
        assert!(state.rescan_emitted.load(Ordering::SeqCst));
    }

    #[test]
    fn daily_finished_restarts_after_five_seconds() {
        let (_d, state) = state_with_job(|f| {
            f.daily_scanning_toggle = true;
            f.daily_run_time = "00:00".into();
            f.daily_run_time_end = "23:59".into();
        });
        state.set_phase(Phase::Finished);
        *state.finished_at.lock().unwrap() = Some(Instant::now());
        tick(&state, t(12, 0));
        assert!(!state.rescan_emitted.load(Ordering::SeqCst));
        *state.finished_at.lock().unwrap() = Some(Instant::now() - Duration::from_secs(6));
        tick(&state, t(12, 0));
        assert!(state.rescan_emitted.load(Ordering::SeqCst));
    }

    #[test]
    fn stall_timeout_cancels_worker_without_progress() {
        let (_d, state) = state_with_job(|f| {
            f.worker_instance_number = "1".into();
        });
        state.set_phase(Phase::Running);
        {
            let mut w = state.workers.lock().unwrap();
            w.insert(
                1,
                crate::engine::WorkerRuntime { child_pid: None, cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)), last_progress_at: Instant::now() - Duration::from_secs(200), last_progress_text: String::new() },
            );
        }
        tick(&state, t(12, 0));
        let w = state.workers.lock().unwrap();
        assert!(w.get(&1).unwrap().cancel.load(Ordering::SeqCst), "stalled worker must be cancelled");
    }
}
