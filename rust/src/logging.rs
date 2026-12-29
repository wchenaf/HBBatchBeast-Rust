use crate::paths::{date_legacy, time_legacy, LogKind, Paths};
use chrono::{DateTime, Local};
use serde_json::{json, Value};
use std::io::Write;

pub const EVENT_NAME: &str = "hbb-event";

/// Emit a structured event to the webview (no-op when no AppHandle, e.g. unit tests).
pub fn emit(app: &Option<tauri::AppHandle>, payload: Value) {
    if let Some(a) = app {
        use tauri::Emitter;
        let _ = a.emit(EVENT_NAME, payload);
    }
}

#[derive(Clone)]
pub struct Logger {
    pub paths: Paths,
    pub app: Option<tauri::AppHandle>,
}

impl Logger {
    pub fn new(paths: Paths, app: Option<tauri::AppHandle>) -> Logger {
        Logger { paths, app }
    }

    /// Always write to MasterLog and echo to the console panel.
    pub fn console(&self, msg: &str) {
        let now = Local::now();
        let line = format!("[{date}#{time}]{msg}\r\n", date = date_legacy(&now), time = time_legacy(&now));
        self.append_raw(LogKind::Master, &line);
        emit(&self.app, json!({"kind": "console", "time": time_legacy(&now), "message": msg, "skip_write": false}));
    }

    /// Echo to the console panel without writing MasterLog.
    pub fn console_local(&self, msg: &str) {
        let now = Local::now();
        emit(&self.app, json!({"kind": "console", "time": time_legacy(&now), "message": msg, "skip_write": true}));
    }

    /// Worker console messages: only written to MasterLog when save_worker_logs is enabled (legacy behaviour).
    pub fn console_worker(&self, msg: &str, save_worker_logs: bool) {
        if save_worker_logs {
            self.console(msg);
        } else {
            self.console_local(msg);
        }
    }

    /// Append raw text to a log file; errors are ignored (returns false on failure).
    pub fn append(&self, kind: LogKind, text: &str) -> bool {
        self.append_raw(kind, text)
    }

    fn append_raw(&self, kind: LogKind, text: &str) -> bool {
        let p = self.paths.log(kind);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            Ok(mut f) => f.write_all(text.as_bytes()).is_ok(),
            Err(_) => false,
        }
    }
}

/// Legacy fileConversionLog line.
pub fn conversion_line(ok: bool, src: &str, dst: &str, preset: &str, now: &DateTime<Local>) -> String {
    let tag = if ok { "Processed" } else { "ERROR" };
    format!(
        "[{d}#{t}]--------{tag}----------{src}------------to----------{dst}----------using preset----------:{preset}\r\n",
        d = date_legacy(now),
        t = time_legacy(now)
    )
}

/// Legacy ErrorLog.txt entry: timestamped + full log when save_worker_logs is on, else just the path.
pub fn error_log_text(src: &str, full: &str, save_worker_logs: bool, now: &DateTime<Local>) -> String {
    if save_worker_logs {
        format!("[{d}#{t}]{src}\r\n{full}\r\n", d = date_legacy(now), t = time_legacy(now))
    } else {
        format!("{src}\r\n")
    }
}

/// Legacy Scans.txt summary line.
pub fn scans_line(total: usize, unconverted: usize, processed: usize, preset: &str, now: &DateTime<Local>) -> String {
    use chrono::{Datelike, Timelike};
    let (dd, mm, yyyy) = (now.day(), now.month(), now.year());
    let (hh, mi, ss) = (now.hour(), now.minute(), now.second());
    format!(
        "Scan completed on {dd:02}-{mm:02}-{yyyy}-{hh:02}-{mi:02}-{ss:02}.-------Total files found:{total}---------Unconverted files:{unconverted}------.Files processed:{processed} out of {unconverted}-------Preset:{preset}. \r\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use crate::paths::LogKind;

    #[test]
    fn conversion_line_success_exact() {
        let t = Local.with_ymd_and_hms(2026, 12, 28, 14, 3, 9).unwrap();
        let line = conversion_line(true, r"G:\in\a.mp4", r"C:\out\a_av1.mkv", "-Z \"AV1\"", &t);
        assert_eq!(
            line,
            "[28-December-2026#14:03:09]--------Processed----------G:\\in\\a.mp4------------to----------C:\\out\\a_av1.mkv----------using preset----------:-Z \"AV1\"\r\n"
        );
    }

    #[test]
    fn conversion_line_error_exact() {
        let t = Local.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let line = conversion_line(false, "s", "d", "p", &t);
        assert!(line.starts_with("[02-January-2026#03:04:05]--------ERROR----------s------------to----------d----------using preset----------:p\r\n"));
    }

    #[test]
    fn error_log_with_and_without_verbose() {
        let t = Local.with_ymd_and_hms(2026, 12, 28, 14, 3, 9).unwrap();
        assert_eq!(error_log_text("G:\\a.mp4", "err text", false, &t), "G:\\a.mp4\r\n");
        assert_eq!(error_log_text("G:\\a.mp4", "err text", true, &t), "[28-December-2026#14:03:09]G:\\a.mp4\r\nerr text\r\n");
    }

    #[test]
    fn scans_line_exact() {
        let t = Local.with_ymd_and_hms(2026, 12, 28, 6, 2, 3).unwrap();
        let line = scans_line(100, 20, 18, "-Z \"AV1\"", &t);
        assert_eq!(
            line,
            "Scan completed on 28-12-2026-06-02-03.-------Total files found:100---------Unconverted files:20------.Files processed:18 out of 20-------Preset:-Z \"AV1\". \r\n"
        );
    }

    #[test]
    fn logger_writes_master_log_and_formats_line() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        paths.ensure_layout();
        let logger = Logger::new(paths.clone(), None);
        logger.console("Hello");
        logger.console_worker("worker only console", false);
        logger.console_worker("worker written", true);
        let text = std::fs::read_to_string(paths.log(LogKind::Master)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("]Hello"));
        assert!(lines[0].starts_with('['));
        assert!(lines[1].ends_with("]worker written"));
        assert!(!text.contains("worker only console"));
    }
}
