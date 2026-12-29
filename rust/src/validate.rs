use crate::config::FormState;
use chrono::{DateTime, Local, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModeKind {
    #[serde(rename = "scanandconvert")]
    ScanAndConvert,
    #[serde(rename = "scanonly")]
    ScanOnly,
    #[serde(rename = "healthCheck")]
    HealthCheck,
}

impl ModeKind {
    pub fn parse(s: &str) -> Option<ModeKind> {
        match s {
            "scanandconvert" => Some(ModeKind::ScanAndConvert),
            "scanonly" => Some(ModeKind::ScanOnly),
            "healthCheck" => Some(ModeKind::HealthCheck),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            ModeKind::ScanAndConvert => "scanandconvert",
            ModeKind::ScanOnly => "scanonly",
            ModeKind::HealthCheck => "healthCheck",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidatedJob {
    pub mode: ModeKind,
    pub preset_text: String,
    pub sources: Vec<String>,
    pub dests: Vec<String>,
    pub temp_finals: Vec<String>,
    pub temp_toggle: bool,
    pub corrupt_dir: Option<String>,
    pub presets: Vec<String>,
    pub suffixes: Vec<String>,
    pub ext_filter: String,
    pub container: String,
    pub title_word_filter: String,
    pub replace_smaller: bool,
    pub replace_always: bool,
    pub remove_apostrophes: bool,
    pub reverse_queue: bool,
    pub auto_create_folders: bool,
    pub copy_srt: bool,
    pub worker_count: usize,
    pub save_worker_logs: bool,
    pub scan_interval_secs: u64,
    pub periodic_scanning: bool,
    pub daily_enabled: bool,
    pub daily_start: String,
    pub daily_end: String,
    pub handbrake_mode: bool,
    pub ffmpeg_mode: bool,
    pub custom_bat_path: String,
    pub copy_filtered_files: bool,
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
    pub delete_source_files: bool,
    pub run_priority: bool,
    pub repair_attempt: bool,
    pub crf_repair_value: String,
    pub move_corrupt: bool,
    pub auto_hw_decoding: bool,
    pub auto_deinterlace: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "result", rename_all = "lowercase")]
pub enum ValidateOutcome {
    Ok { job: ValidatedJob },
    Deferred { start_time: String },
    Error { message: String },
}

fn txt(texts: &HashMap<String, String>, id: &str) -> String {
    texts.get(id).cloned().unwrap_or_default()
}

fn err(texts: &HashMap<String, String>, id: &str) -> ValidateOutcome {
    ValidateOutcome::Error { message: txt(texts, id) }
}

fn trim_one_trailing_backslash(s: &str) -> String {
    if s.ends_with('\\') {
        s[..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn exists_path(p: &str) -> bool {
    !p.is_empty() && Path::new(p).exists()
}

/// Legacy `path-is-inside` equivalent (case-insensitive on Windows; boundary-aware).
pub fn path_is_inside(child: &str, parent: &str) -> bool {
    let norm = |s: &str| {
        let mut t = s.replace('/', "\\").to_lowercase();
        while t.ends_with('\\') && t.len() > 1 {
            t.pop();
        }
        t
    };
    let c = norm(child);
    let p = norm(parent);
    if p.is_empty() || c == p {
        return false;
    }
    c.starts_with(&format!("{}\\", p))
}

fn digit_at(s: &str, idx: usize) -> bool {
    s.chars().nth(idx).map(|c| c.is_ascii_digit()).unwrap_or(false)
}

/// Parse "hh:mm" into minutes; assumes digits already validated.
pub fn hhmm_to_minutes(s: &str) -> Option<u32> {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 5 {
        return None;
    }
    if ![0, 1, 3, 4].iter().all(|&i| chars[i].is_ascii_digit()) {
        return None;
    }
    let hh: u32 = format!("{}{}", chars[0], chars[1]).parse().ok()?;
    let mm: u32 = format!("{}{}", chars[3], chars[4]).parse().ok()?;
    Some(hh * 60 + mm)
}

/// Legacy daily-window check including midnight crossover.
pub fn in_daily_window(now_minutes: u32, start_minutes: u32, end_minutes: u32) -> bool {
    let mut now = now_minutes;
    let mut end = end_minutes;
    if end < start_minutes {
        if now > 0 && now < end {
            now += 24 * 60;
        }
        end += 24 * 60;
    }
    start_minutes <= now && now <= end
}

pub fn validate(form: &FormState, mode: ModeKind, alert_texts: &HashMap<String, String>, now: &DateTime<Local>) -> ValidateOutcome {
    let is_health = mode == ModeKind::HealthCheck;
    let mut sources: Vec<String> = form.source_path.split('\n').map(|s| s.to_string()).collect();
    let mut dests: Vec<String> = form.destination_path.split('\n').map(|s| s.to_string()).collect();
    let mut temp_finals: Vec<String> =
        if form.temp_toggle { form.temp_destination_path.split('\n').map(|s| s.to_string()).collect() } else { Vec::new() };
    let mut corrupt = form.corrupt_destination_path.clone();

    // 1. custom preset / suffix line counts
    if !is_health && form.custom_preset_toggle {
        let preset_lines: Vec<&str> = form.custom_preset_string.split('\n').collect();
        if sources.len() != preset_lines.len() {
            return ValidateOutcome::Error {
                message: format!(
                    "{} {} {} {} {}",
                    txt(alert_texts, "alert_validation_custom_preset_1"),
                    sources.len(),
                    txt(alert_texts, "alert_validation_custom_preset_2"),
                    preset_lines.len(),
                    txt(alert_texts, "alert_validation_custom_preset_3")
                ),
            };
        }
        if form.file_name_suffix_toggle {
            let suffix_lines: Vec<&str> = form.file_name_suffix.split('\n').collect();
            if sources.len() != suffix_lines.len() {
                return ValidateOutcome::Error {
                    message: format!(
                        "{} {} {} {} {}",
                        txt(alert_texts, "alert_validation_filenamesuffix_1"),
                        sources.len(),
                        txt(alert_texts, "alert_validation_filenamesuffix_2"),
                        suffix_lines.len(),
                        txt(alert_texts, "alert_validation_filenamesuffix_3")
                    ),
                };
            }
        }
    }

    // 2. source / destination / temp folder count checks
    if !is_health {
        if !form.temp_toggle {
            if sources.len() != dests.len() {
                return ValidateOutcome::Error {
                    message: format!(
                        "{} {} {} {} {}",
                        txt(alert_texts, "alert_validation_source_folderno_1"),
                        sources.len(),
                        txt(alert_texts, "alert_validation_source_folderno_2"),
                        dests.len(),
                        txt(alert_texts, "alert_validation_source_folderno_3")
                    ),
                };
            }
        } else {
            if sources.len() != dests.len() {
                return ValidateOutcome::Error {
                    message: format!(
                        "{} {} {} {} {}",
                        txt(alert_texts, "alert_validation_temp_folderno_1"),
                        sources.len(),
                        txt(alert_texts, "alert_validation_temp_folderno_2"),
                        dests.len(),
                        txt(alert_texts, "alert_validation_temp_folderno_3")
                    ),
                };
            }
            if sources.len() != temp_finals.len() {
                return ValidateOutcome::Error {
                    message: format!(
                        "{} {} {} {} {}",
                        txt(alert_texts, "alert_validation_dest_folderno_1"),
                        sources.len(),
                        txt(alert_texts, "alert_validation_dest_folderno_2"),
                        temp_finals.len(),
                        txt(alert_texts, "alert_validation_dest_folderno_3")
                    ),
                };
            }
        }
    }

    // 3. per-source checks
    for y in 0..sources.len() {
        if is_health && form.move_corrupt_files_toggle {
            corrupt = trim_one_trailing_backslash(&corrupt);
        }
        sources[y] = trim_one_trailing_backslash(&sources[y]);

        if !is_health {
            if y < dests.len() {
                dests[y] = trim_one_trailing_backslash(&dests[y]);
            }
            if form.temp_toggle && y < temp_finals.len() {
                temp_finals[y] = trim_one_trailing_backslash(&temp_finals[y]);
            }
            if !form.container.contains('.') {
                return err(alert_texts, "alert_validation_container");
            }
        }

        if is_health && form.move_corrupt_files_toggle {
            if corrupt.is_empty() || !exists_path(&format!("{}\\", corrupt)) {
                return ValidateOutcome::Error {
                    message: format!(
                        "{} {} {}",
                        txt(alert_texts, "alert_validation_corrupt_file_folder_1"),
                        corrupt,
                        txt(alert_texts, "alert_validation_corrupt_file_folder_2")
                    ),
                };
            }
        }

        if !exists_path(&format!("{}\\", sources[y])) || sources[y].is_empty() {
            return ValidateOutcome::Error {
                message: format!(
                    "{} {} {} {}",
                    txt(alert_texts, "alert_validation_source_folder_exist_1"),
                    y + 1,
                    sources[y],
                    txt(alert_texts, "alert_validation_source_folder_exist_2")
                ),
            };
        }

        if !is_health {
            if form.temp_toggle {
                if path_is_inside(&dests[y], &sources[y]) {
                    return ValidateOutcome::Error {
                        message: format!(
                            "{} {} {} {} {} {} {}",
                            txt(alert_texts, "alert_validation_tempOn_tempinside_source_1"),
                            y + 1,
                            dests[y],
                            txt(alert_texts, "alert_validation_tempOn_tempinside_source_2"),
                            y + 1,
                            sources[y],
                            txt(alert_texts, "alert_validation_tempOn_tempinside_source_3")
                        ),
                    };
                }
                if path_is_inside(&temp_finals[y], &sources[y]) {
                    return ValidateOutcome::Error {
                        message: format!(
                            "{} {} {} {} {} {} {}",
                            txt(alert_texts, "alert_validation_tempOn_destinside_source_1"),
                            y + 1,
                            temp_finals[y],
                            txt(alert_texts, "alert_validation_tempOn_destinside_source_2"),
                            y + 1,
                            sources[y],
                            txt(alert_texts, "alert_validation_tempOn_destinside_source_3")
                        ),
                    };
                }
            } else if path_is_inside(&dests[y], &sources[y]) {
                return ValidateOutcome::Error {
                    message: format!(
                        "{} {} {} {} {} {} {}",
                        txt(alert_texts, "alert_validation_tempOff_destinside_source_1"),
                        y + 1,
                        dests[y],
                        txt(alert_texts, "alert_validation_tempOff_destinside_source_2"),
                        y + 1,
                        sources[y],
                        txt(alert_texts, "alert_validation_tempOff_destinside_source_3")
                    ),
                };
            }

            if form.temp_toggle {
                if !exists_path(&format!("{}\\", dests[y])) || dests[y].is_empty() {
                    if form.auto_create_folders_toggle {
                        if std::fs::create_dir_all(&dests[y]).is_err() {
                            return ValidateOutcome::Error {
                                message: format!(
                                    "{} {}: {}\\",
                                    txt(alert_texts, "alert_validation_tempOn_err_creating_temp_1"),
                                    y + 1,
                                    dests[y]
                                ),
                            };
                        }
                    } else {
                        return ValidateOutcome::Error {
                            message: format!(
                                "{} {} {} {}",
                                txt(alert_texts, "alert_validation_tempOn_temp_not_exist_1"),
                                y + 1,
                                dests[y],
                                txt(alert_texts, "alert_validation_tempOn_temp_not_exist_2")
                            ),
                        };
                    }
                }
                if !exists_path(&format!("{}\\", temp_finals[y])) || temp_finals[y].is_empty() {
                    if form.auto_create_folders_toggle {
                        if std::fs::create_dir_all(&temp_finals[y]).is_err() {
                            return ValidateOutcome::Error {
                                message: format!(
                                    "{} {}: {}\\",
                                    txt(alert_texts, "alert_validation_tempOn_err_creating_dest_1"),
                                    y + 1,
                                    temp_finals[y]
                                ),
                            };
                        }
                    } else {
                        return ValidateOutcome::Error {
                            message: format!(
                                "{} {} {} {}",
                                txt(alert_texts, "alert_validation_tempOn_dest_not_exist_1"),
                                y + 1,
                                temp_finals[y],
                                txt(alert_texts, "alert_validation_tempOn_dest_not_exist_2")
                            ),
                        };
                    }
                }
            } else if !exists_path(&format!("{}\\", dests[y])) || dests[y].is_empty() {
                if form.auto_create_folders_toggle {
                    if std::fs::create_dir_all(&dests[y]).is_err() {
                        return ValidateOutcome::Error {
                            message: format!(
                                "{} {}: {}\\",
                                txt(alert_texts, "alert_validation_tempOff_err_creating_dest_1"),
                                y + 1,
                                dests[y]
                            ),
                        };
                    }
                } else {
                    return ValidateOutcome::Error {
                        message: format!(
                            "{} {} {} {}",
                            txt(alert_texts, "alert_validation_tempOff_dest_not_exist_1"),
                            y + 1,
                            dests[y],
                            txt(alert_texts, "alert_validation_tempOff_dest_not_exist_2")
                        ),
                    };
                }
            }
        } else {
            if y < dests.len() {
                dests[y] = String::new();
            }
            if y < temp_finals.len() {
                temp_finals[y] = String::new();
            }
        }
    }

    // 4. global option checks
    if !is_health {
        if !form.handbrake_mode && !form.ffmpeg_mode {
            return err(alert_texts, "alert_validation_HandBrake_or_FFmpeg");
        }
        if form.periodic_scanning_toggle {
            if let Ok(v) = form.periodic_scan_interval.trim().parse::<f64>() {
                if v < 5.0 {
                    return err(alert_texts, "alert_validation_scan_interval_min");
                }
            }
        }
    }
    let worker_count = match form.worker_instance_number.trim().parse::<f64>() {
        Ok(v) if v >= 1.0 => v as usize,
        _ => return err(alert_texts, "alert_validation_worker_numbers"),
    };

    // 5. daily run window
    if !is_health && form.daily_scanning_toggle {
        let start = &form.daily_run_time;
        let end = &form.daily_run_time_end;
        if !(digit_at(start, 0) && digit_at(start, 1) && digit_at(start, 3) && digit_at(start, 4)) {
            return err(alert_texts, "alert_validation_daily_run_time");
        }
        if !(digit_at(end, 0) && digit_at(end, 1) && digit_at(end, 3) && digit_at(end, 4)) {
            return err(alert_texts, "alert_validation_daily_run_time_end");
        }
        let start_m = hhmm_to_minutes(start).unwrap_or(0);
        let end_m = hhmm_to_minutes(end).unwrap_or(0);
        let now_m = now.hour() * 60 + now.minute();
        if !in_daily_window(now_m, start_m, end_m) {
            return ValidateOutcome::Deferred { start_time: start.clone() };
        }
    }

    // 6. build job
    let n = sources.len();
    let presets: Vec<String> = if is_health {
        vec!["-v error, -f null".to_string(); n]
    } else if form.custom_preset_toggle {
        form.custom_preset_string.split('\n').map(|s| s.to_string()).collect()
    } else if form.preset_option_text.is_empty() {
        vec![format!("-Z \"{}\"", form.preset); n]
    } else {
        vec![format!("-Z \"{}\"", form.preset_option_text); n]
    };
    let suffixes: Vec<String> = if !form.file_name_suffix_toggle {
        vec![String::new(); n]
    } else if form.custom_preset_toggle {
        form.file_name_suffix.split('\n').map(|s| s.to_string()).collect()
    } else {
        let first = form.file_name_suffix.split('\n').next().unwrap_or("").to_string();
        vec![first; n]
    };
    let preset_text = if is_health {
        "Health check".to_string()
    } else if form.custom_preset_toggle {
        form.custom_preset_string.clone()
    } else if form.preset_option_text.is_empty() {
        format!("-Z \"{}\"", form.preset)
    } else {
        format!("-Z \"{}\"", form.preset_option_text)
    };
    let ext_filter = if form.copy_srt_files_toggle && !is_health {
        format!("{},srt,SRT", form.included_file_types)
    } else {
        form.included_file_types.clone()
    };
    let (handbrake_mode, ffmpeg_mode) = if is_health { (false, true) } else { (form.handbrake_mode, form.ffmpeg_mode) };
    let move_corrupt = is_health && form.move_corrupt_files_toggle;

    let job = ValidatedJob {
        mode,
        preset_text,
        sources,
        dests,
        temp_finals,
        temp_toggle: form.temp_toggle,
        corrupt_dir: if move_corrupt { Some(corrupt) } else { None },
        presets,
        suffixes,
        ext_filter,
        container: form.container.clone(),
        title_word_filter: form.title_word_filter.clone(),
        replace_smaller: form.replace_original_file_if_converted_is_smaller_toggle,
        replace_always: form.replace_original_file_always_toggle,
        remove_apostrophes: form.remove_filename_apostrophes,
        reverse_queue: form.reverse_file_queue,
        auto_create_folders: form.auto_create_folders_toggle,
        copy_srt: form.copy_srt_files_toggle,
        worker_count,
        save_worker_logs: form.save_worker_logs_toggle,
        scan_interval_secs: form.periodic_scan_interval.trim().parse::<u64>().unwrap_or(300),
        periodic_scanning: form.periodic_scanning_toggle,
        daily_enabled: form.daily_scanning_toggle,
        daily_start: form.daily_run_time.clone(),
        daily_end: form.daily_run_time_end.clone(),
        handbrake_mode,
        ffmpeg_mode,
        custom_bat_path: form.custom_bat_path.clone(),
        copy_filtered_files: form.copy_filtered_files_toggle,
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
        delete_source_files: form.delete_source_files_toggle,
        run_priority: form.low_process_priority_toggle,
        repair_attempt: form.repair_attempt,
        crf_repair_value: form.crf_repair_value.clone(),
        move_corrupt,
        auto_hw_decoding: form.auto_hw_decoding_toggle,
        auto_deinterlace: form.auto_deinterlace_toggle,
    };
    ValidateOutcome::Ok { job }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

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

    struct Fixture {
        _dir: tempfile::TempDir,
        form: FormState,
        src: String,
        dst: String,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        std::fs::create_dir_all(&src).unwrap();
        let mut form = FormState::default();
        form.source_path = src.to_string_lossy().to_string();
        form.destination_path = dst.to_string_lossy().to_string();
        form.handbrake_mode = true;
        form.custom_preset_toggle = true;
        form.custom_preset_string = "--preset-import-file \"A.json\" -Z \"AV1\"".into();
        form.preset_option_text = "Fast".into();
        form.auto_create_folders_toggle = true;
        form.worker_instance_number = "8".into();
        Fixture { _dir: dir, form, src: src.to_string_lossy().to_string(), dst: dst.to_string_lossy().to_string() }
    }

    fn now(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 28, h, m, 0).unwrap()
    }

    fn expect_err(o: ValidateOutcome) -> String {
        match o {
            ValidateOutcome::Error { message } => message,
            other => panic!("expected error, got {:?}", other),
        }
    }

    #[test]
    fn counts_mismatch_messages() {
        let mut f = fixture();
        f.form.destination_path = format!("{}\n{}", f.form.destination_path, f.form.destination_path);
        let m = expect_err(validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)));
        assert_eq!(
            m,
            "alert_validation_source_folderno_1 1 alert_validation_source_folderno_2 2 alert_validation_source_folderno_3"
        );

        let mut f2 = fixture();
        f2.form.source_path = format!("{}\n{}", f2.src, f2.src);
        f2.form.destination_path = format!("{}\n{}", f2.dst, f2.dst);
        f2.form.custom_preset_string = String::new();
        let m2 = expect_err(validate(&f2.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)));
        assert!(m2.starts_with("alert_validation_custom_preset_1 2 alert_validation_custom_preset_2 1"));
    }

    #[test]
    fn trailing_backslashes_trimmed() {
        let mut f = fixture();
        f.form.source_path = format!("{}\\", f.src);
        f.form.destination_path = format!("{}\\", f.dst);
        match validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)) {
            ValidateOutcome::Ok { job } => {
                assert_eq!(job.sources[0], f.src);
                assert_eq!(job.dests[0], f.dst);
            }
            o => panic!("unexpected {:?}", o),
        }
    }

    #[test]
    fn destination_inside_source_rejected() {
        let f = fixture();
        let mut form = f.form.clone();
        form.destination_path = format!(r"{}\out", f.src);
        let m = expect_err(validate(&form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)));
        assert!(m.starts_with("alert_validation_tempOff_destinside_source_1 1"));
    }

    #[test]
    fn missing_source_rejected() {
        let f = fixture();
        let mut form = f.form.clone();
        form.source_path = format!(r"{}\nope", f.src);
        let m = expect_err(validate(&form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)));
        assert!(m.starts_with("alert_validation_source_folder_exist_1 1"));
    }

    #[test]
    fn container_must_contain_dot() {
        let mut f = fixture();
        f.form.container = "mkv".into();
        assert_eq!(expect_err(validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0))), "alert_validation_container");
    }

    #[test]
    fn auto_create_folders_creates_root_destination() {
        let f = fixture();
        let new_dst = f._dir.path().join("created_dest");
        let mut form = f.form.clone();
        form.destination_path = new_dst.to_string_lossy().to_string();
        let o = validate(&form, ModeKind::ScanAndConvert, &texts(), &now(12, 0));
        assert!(matches!(o, ValidateOutcome::Ok { .. }));
        assert!(new_dst.is_dir());
    }

    #[test]
    fn auto_create_off_missing_dest_alert() {
        let f = fixture();
        let new_dst = f._dir.path().join("missing_dest");
        let mut form = f.form.clone();
        form.destination_path = new_dst.to_string_lossy().to_string();
        form.auto_create_folders_toggle = false;
        let m = expect_err(validate(&form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)));
        assert!(m.starts_with("alert_validation_tempOff_dest_not_exist_1 1"));
    }

    #[test]
    fn encoder_and_worker_and_interval_checks() {
        let mut f = fixture();
        f.form.handbrake_mode = false;
        f.form.ffmpeg_mode = false;
        assert_eq!(expect_err(validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0))), "alert_validation_HandBrake_or_FFmpeg");

        let mut f2 = fixture();
        f2.form.worker_instance_number = "0".into();
        assert_eq!(expect_err(validate(&f2.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0))), "alert_validation_worker_numbers");

        let mut f3 = fixture();
        f3.form.periodic_scanning_toggle = true;
        f3.form.periodic_scan_interval = "2".into();
        assert_eq!(expect_err(validate(&f3.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0))), "alert_validation_scan_interval_min");
    }

    #[test]
    fn daily_window_validation_and_deferred() {
        let mut f = fixture();
        f.form.daily_scanning_toggle = true;
        f.form.daily_run_time = "9:0".into();
        f.form.daily_run_time_end = "17:00".into();
        assert_eq!(expect_err(validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0))), "alert_validation_daily_run_time");

        f.form.daily_run_time = "18:00".into();
        f.form.daily_run_time_end = "20:00".into();
        match validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)) {
            ValidateOutcome::Deferred { start_time } => assert_eq!(start_time, "18:00"),
            o => panic!("expected deferred, got {:?}", o),
        }
        match validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(19, 0)) {
            ValidateOutcome::Ok { job } => assert!(job.daily_enabled),
            o => panic!("expected ok, got {:?}", o),
        }
    }

    #[test]
    fn daily_cross_midnight_window() {
        assert!(in_daily_window(23 * 60 + 30, 22 * 60, 2 * 60));
        assert!(in_daily_window(60, 22 * 60, 2 * 60));
        assert!(!in_daily_window(12 * 60, 22 * 60, 2 * 60));
    }

    #[test]
    fn health_mode_clears_dest_and_uses_ffmpeg_presets() {
        let mut f = fixture();
        f.form.container = "bad_no_dot".into();
        f.form.move_corrupt_files_toggle = false;
        match validate(&f.form, ModeKind::HealthCheck, &texts(), &now(12, 0)) {
            ValidateOutcome::Ok { job } => {
                assert_eq!(job.presets[0], "-v error, -f null");
                assert_eq!(job.dests[0], "");
                assert_eq!(job.preset_text, "Health check");
                assert!(job.ffmpeg_mode && !job.handbrake_mode);
            }
            o => panic!("unexpected {:?}", o),
        }
    }

    #[test]
    fn standard_preset_and_suffix_mapping() {
        let mut f = fixture();
        f.form.custom_preset_toggle = false;
        f.form.preset_option_text = "AV1 Preset".into();
        f.form.file_name_suffix_toggle = true;
        f.form.file_name_suffix = "_av1\n_extra".into();
        f.form.copy_srt_files_toggle = true;
        match validate(&f.form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)) {
            ValidateOutcome::Ok { job } => {
                assert_eq!(job.presets[0], "-Z \"AV1 Preset\"");
                assert_eq!(job.suffixes, vec!["_av1".to_string()]);
                assert_eq!(job.preset_text, "-Z \"AV1 Preset\"");
                assert_eq!(job.ext_filter, "mp4,mkv,mov,m4v,mpg,mpeg,avi,flv,webm,wmv,vob,evo,mts,m2ts,ts,iso,,srt,SRT");
            }
            o => panic!("unexpected {:?}", o),
        }
    }

    #[test]
    fn suffix_toggle_off_empties_suffixes() {
        let f = fixture();
        let mut form = f.form.clone();
        form.file_name_suffix_toggle = false;
        match validate(&form, ModeKind::ScanAndConvert, &texts(), &now(12, 0)) {
            ValidateOutcome::Ok { job } => assert_eq!(job.suffixes, vec!["".to_string()]),
            o => panic!("unexpected {:?}", o),
        }
    }

    #[test]
    fn corrupt_dir_required_when_move_corrupt_on() {
        let mut f = fixture();
        f.form.move_corrupt_files_toggle = true;
        f.form.corrupt_destination_path = String::new();
        let m = expect_err(validate(&f.form, ModeKind::HealthCheck, &texts(), &now(12, 0)));
        assert!(m.starts_with("alert_validation_corrupt_file_folder_1"));
    }

    #[test]
    fn path_is_inside_edge_cases() {
        assert!(path_is_inside(r"C:\a\b", r"C:\a"));
        assert!(path_is_inside(r"c:\A\B", r"C:\a"));
        assert!(!path_is_inside(r"C:\ab", r"C:\a"));
        assert!(!path_is_inside(r"C:\a", r"C:\a"));
    }
}
