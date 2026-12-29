use crate::logging::Logger;
use crate::paths::{date_legacy, time_legacy, LogKind, Paths};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FailedEntry {
    pub time: String,
    pub preset: String,
    pub error: String,
}

/// Read a newline-separated path list file; missing file -> empty list.
pub fn read_path_lines(path: &Path) -> Vec<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .split('\n')
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub fn path_key(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// If `p` exists and its stem ends with `_av1x`, rename it back (strip `_av1x`).
/// Returns the final path; a conflicting target is an error (original kept).
pub fn strip_av1x_path(p: &str) -> Result<String, String> {
    let path = Path::new(p);
    if !path.exists() {
        return Ok(p.to_string());
    }
    let name = path.file_name().and_then(|f| f.to_str()).ok_or_else(|| "missing file name".to_string())?;
    let (stem, ext_part) = match name.rfind('.') {
        Some(pos) => (&name[..pos], &name[pos..]),
        None => (name, ""),
    };
    let lower = stem.to_lowercase();
    if !lower.ends_with("_av1x") || stem.len() <= 5 {
        return Ok(p.to_string());
    }
    let new_name = format!("{}{}", &stem[..stem.len() - 5], ext_part);
    let new_path = path.parent().map(|par| par.join(&new_name)).unwrap_or_else(|| PathBuf::from(&new_name));
    if new_path.exists() {
        return Err(format!("target exists: {}", new_path.display()));
    }
    std::fs::rename(path, &new_path).map_err(|e| e.to_string())?;
    Ok(new_path.to_string_lossy().to_string())
}

/// Persistent state for excluded (skipped) files and the failure archive.
/// Single authority for `Logs/skippedFileList.txt` and `Logs/failedFiles.json`.
pub struct ManifestStore {
    paths: Paths,
    skipped: RwLock<BTreeSet<String>>,
    failed: RwLock<BTreeMap<String, FailedEntry>>,
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

impl ManifestStore {
    pub fn load(paths: &Paths) -> ManifestStore {
        let skipped = read_path_lines(&paths.log(LogKind::Skipped)).into_iter().collect::<BTreeSet<_>>();
        let failed: BTreeMap<String, FailedEntry> = std::fs::read_to_string(paths.log(LogKind::FailedArchive))
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeMap<String, FailedEntry>>(&t).ok())
            .unwrap_or_default();
        ManifestStore { paths: paths.clone(), skipped: RwLock::new(skipped), failed: RwLock::new(failed) }
    }

    fn persist_skipped(&self, set: &BTreeSet<String>) {
        let p = self.paths.log(LogKind::Skipped);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut out = String::new();
        for l in set {
            out.push_str(l);
            out.push('\n');
        }
        let _ = std::fs::write(p, out);
    }

    fn persist_failed(&self, map: &BTreeMap<String, FailedEntry>) {
        let p = self.paths.log(LogKind::FailedArchive);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let text = serde_json::to_string(map).unwrap_or_else(|_| "{}".to_string());
        let _ = std::fs::write(p, text);
    }

    fn log_master(&self, msg: &str) {
        let now = Local::now();
        let line = format!("[{date}#{time}]{msg}\r\n", date = date_legacy(&now), time = time_legacy(&now));
        let p = self.paths.log(LogKind::Master);
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
            let _ = f.write_all(line.as_bytes());
        }
    }

    pub fn is_skipped(&self, p: &str) -> bool {
        self.skipped.read().map(|s| s.contains(p)).unwrap_or(false)
    }

    pub fn is_failed(&self, p: &str) -> bool {
        self.failed.read().map(|m| m.contains_key(p)).unwrap_or(false)
    }

    pub fn skipped_list(&self) -> Vec<String> {
        self.skipped.read().map(|s| s.iter().cloned().collect()).unwrap_or_default()
    }

    pub fn failed_list(&self) -> Vec<(String, FailedEntry)> {
        self.failed.read().map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
    }

    pub fn skipped_snapshot(&self) -> BTreeSet<String> {
        self.skipped.read().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn failed_keys_snapshot(&self) -> BTreeSet<String> {
        self.failed.read().map(|m| m.keys().cloned().collect()).unwrap_or_default()
    }

    /// Add to skippedFileList.txt (deduplicated). Returns true when newly added.
    pub fn add_skipped(&self, p: &str) -> bool {
        let mut set = match self.skipped.write() {
            Ok(g) => g,
            Err(_) => return false,
        };
        let added = set.insert(p.to_string());
        if added {
            self.persist_skipped(&set);
        }
        added
    }

    /// Remove from skippedFileList.txt. Returns true when it was present.
    pub fn unexclude(&self, p: &str) -> bool {
        let mut set = match self.skipped.write() {
            Ok(g) => g,
            Err(_) => return false,
        };
        let removed = set.remove(p);
        if removed {
            self.persist_skipped(&set);
        }
        removed
    }

    /// Record a conversion failure in failedFiles.json (error truncated to 500 chars).
    pub fn record_failure(&self, p: &str, preset: &str, error: &str) {
        let now = Local::now();
        let entry = FailedEntry {
            time: format!("{}#{}", date_legacy(&now), time_legacy(&now)),
            preset: preset.to_string(),
            error: truncate_chars(error, 500),
        };
        let mut map = match self.failed.write() {
            Ok(g) => g,
            Err(_) => return,
        };
        map.insert(p.to_string(), entry);
        self.persist_failed(&map);
    }

    /// Clear every entry from skippedFileList.txt (memory + disk). Returns removed count.
    pub fn clear_skipped(&self) -> usize {
        let mut set = match self.skipped.write() {
            Ok(g) => g,
            Err(_) => return 0,
        };
        let removed = set.len();
        if removed > 0 {
            set.clear();
            self.persist_skipped(&set);
        }
        removed
    }

    /// Remove a path from the failure archive (conversion succeeded later).
    pub fn clear_failure(&self, p: &str) {
        let mut map = match self.failed.write() {
            Ok(g) => g,
            Err(_) => return,
        };
        if map.remove(p).is_some() {
            self.persist_failed(&map);
        }
    }

    /// Remove the given paths (or all when None) from the failure archive.
    /// `_av1x`-marked files are renamed back (suffix stripped) first; a conflicting
    /// target keeps the archive entry. Returns final paths that were un-archived.
    pub fn retry_failed(&self, paths: Option<Vec<String>>) -> Vec<String> {
        let mut map = match self.failed.write() {
            Ok(g) => g,
            Err(_) => return Vec::new(),
        };
        let targets: Vec<String> = match paths {
            Some(list) => list,
            None => map.keys().cloned().collect(),
        };
        let mut removed = Vec::new();
        for p in targets {
            if !map.contains_key(&p) {
                continue;
            }
            match strip_av1x_path(&p) {
                Ok(final_path) => {
                    map.remove(&p);
                    if final_path != p {
                        self.log_master(&format!("Retry: removed _av1x {} -> {}", p, final_path));
                    }
                    removed.push(final_path);
                }
                Err(e) => {
                    self.log_master(&format!("Retry: _av1x conflict, kept {} ({})", p, e));
                }
            }
        }
        if !removed.is_empty() {
            self.persist_failed(&map);
        }
        removed
    }

    /// One-time migration of legacy `_av1x`-suffixed filenames into skippedFileList.txt
    /// with the original names restored. Guarded by `Logs/.av1x_migration_done`.
    pub fn migrate_av1x(&self, doc: &Value, logger: &Logger) {
        let marker = self.paths.logs_dir.join(".av1x_migration_done");
        if marker.exists() {
            return;
        }
        let idx = crate::config::slot_index(doc);
        let empty = serde_json::json!({});
        let slot = doc.get("configs").and_then(|c| c.get(idx)).unwrap_or(&empty);
        let source_path = slot
            .get("tab_batch")
            .and_then(|b| b.get("path"))
            .and_then(|p| p.get("source_path"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let roots: Vec<String> = source_path
            .split('\n')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('\\').to_string())
            .filter(|s| !s.is_empty())
            .collect();

        if !roots.is_empty() {
            let mut files: Vec<PathBuf> = Vec::new();
            for r in &roots {
                collect_files(Path::new(r), &mut files);
            }
            for file in files {
                let fname = match file.file_name() {
                    Some(f) => f.to_string_lossy().to_string(),
                    None => continue,
                };
                let (stem, ext_part) = match fname.rfind('.') {
                    Some(pos) => (&fname[..pos], &fname[pos..]),
                    None => (fname.as_str(), ""),
                };
                let lower = stem.to_lowercase();
                if !lower.ends_with("_av1x") || stem.len() <= 5 {
                    continue;
                }
                let new_stem = &stem[..stem.len() - 5];
                let new_name = format!("{}{}", new_stem, ext_part);
                let new_path = file.parent().map(|p| p.join(&new_name)).unwrap_or_else(|| PathBuf::from(&new_name));
                if !new_path.exists() {
                    match std::fs::rename(&file, &new_path) {
                        Ok(_) => {
                            logger.console(&format!(
                                "av1x migration: renamed {} -> {}",
                                file.display(),
                                new_path.display()
                            ));
                            self.add_skipped(&path_key(&new_path));
                        }
                        Err(e) => {
                            logger.console(&format!("av1x migration: rename failed {} ({})", file.display(), e));
                            self.add_skipped(&path_key(&file));
                        }
                    }
                } else {
                    logger.console(&format!(
                        "av1x migration: conflict, kept {} (target exists: {})",
                        file.display(),
                        new_path.display()
                    ));
                    self.add_skipped(&path_key(&file));
                }
            }
        }
        let now = Local::now();
        let _ = std::fs::write(&marker, format!("{} {}\n", date_legacy(&now), time_legacy(&now)));
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for entry in rd.flatten() {
        let p = entry.path();
        match entry.file_type() {
            Ok(ft) => {
                if ft.is_dir() {
                    collect_files(&p, out);
                } else if ft.is_file() {
                    out.push(p);
                }
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_doc;
    use crate::paths::LogKind;
    use serde_json::json;

    fn setup() -> (tempfile::TempDir, Paths, Logger) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        paths.ensure_layout();
        let logger = Logger::new(paths.clone(), None);
        (dir, paths, logger)
    }

    #[test]
    fn skipped_add_and_unexclude_persist() {
        let (_d, paths, _l) = setup();
        let store = ManifestStore::load(&paths);
        assert!(!store.is_skipped(r"G:\a.mp4"));
        assert!(store.add_skipped(r"G:\a.mp4"));
        assert!(!store.add_skipped(r"G:\a.mp4"));
        assert!(store.is_skipped(r"G:\a.mp4"));
        let reloaded = ManifestStore::load(&paths);
        assert!(reloaded.is_skipped(r"G:\a.mp4"));
        let text = std::fs::read_to_string(paths.log(LogKind::Skipped)).unwrap();
        assert_eq!(text, "G:\\a.mp4\n");
        assert!(reloaded.unexclude(r"G:\a.mp4"));
        assert!(!reloaded.unexclude(r"G:\a.mp4"));
        assert!(!ManifestStore::load(&paths).is_skipped(r"G:\a.mp4"));
    }

    #[test]
    fn failure_archive_record_clear_retry_and_truncate() {
        let (_d, paths, _l) = setup();
        let store = ManifestStore::load(&paths);
        let long_err = "e".repeat(700);
        store.record_failure(r"G:\bad.mp4", "-Z \"AV1\"", &long_err);
        assert!(store.is_failed(r"G:\bad.mp4"));
        let entry = &store.failed_list()[0].1;
        assert_eq!(entry.error.chars().count(), 500);
        assert_eq!(entry.preset, "-Z \"AV1\"");
        assert!(entry.time.contains('#'));

        store.record_failure(r"G:\bad2.mp4", "p", "err");
        let reloaded = ManifestStore::load(&paths);
        assert!(reloaded.is_failed(r"G:\bad.mp4"));
        assert!(reloaded.is_failed(r"G:\bad2.mp4"));

        reloaded.clear_failure(r"G:\bad.mp4");
        assert!(!reloaded.is_failed(r"G:\bad.mp4"));
        assert!(reloaded.is_failed(r"G:\bad2.mp4"));

        reloaded.record_failure(r"G:\bad3.mp4", "p", "err");
        let removed = reloaded.retry_failed(Some(vec![r"G:\bad2.mp4".to_string()]));
        assert_eq!(removed, vec![r"G:\bad2.mp4".to_string()]);
        assert!(!reloaded.is_failed(r"G:\bad2.mp4"));
        assert!(reloaded.is_failed(r"G:\bad3.mp4"));

        let all = reloaded.retry_failed(None);
        assert_eq!(all, vec![r"G:\bad3.mp4".to_string()]);
        assert_eq!(ManifestStore::load(&paths).failed_list().len(), 0);
        let text = std::fs::read_to_string(paths.log(LogKind::FailedArchive)).unwrap();
        assert_eq!(text, "{}");
    }

    #[test]
    fn clear_skipped_removes_entries_in_memory_and_on_disk() {
        let (_d, paths, _l) = setup();
        let store = ManifestStore::load(&paths);
        store.add_skipped(r"G:\a.mp4");
        store.add_skipped(r"G:\b.mp4");
        assert_eq!(store.clear_skipped(), 2);
        assert!(store.skipped_list().is_empty());
        assert_eq!(store.clear_skipped(), 0);
        assert_eq!(std::fs::read_to_string(paths.log(LogKind::Skipped)).unwrap(), "");
        assert!(ManifestStore::load(&paths).skipped_list().is_empty());
    }

    #[test]
    fn retry_failed_strips_av1x_and_keeps_conflicts() {
        let (dir, paths, _l) = setup();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let marked = src.join("bad_av1x.mp4");
        let original = src.join("bad.mp4");
        std::fs::write(&marked, b"x").unwrap();
        let store = ManifestStore::load(&paths);
        store.record_failure(&marked.to_string_lossy(), "p", "err");
        let removed = store.retry_failed(Some(vec![marked.to_string_lossy().to_string()]));
        assert_eq!(removed, vec![original.to_string_lossy().to_string()]);
        assert!(original.exists());
        assert!(!marked.exists());
        assert!(store.failed_list().is_empty());

        // conflict: target already exists -> keep archive entry and both files
        let marked2 = src.join("dup_av1x.mp4");
        let target2 = src.join("dup.mp4");
        std::fs::write(&marked2, b"old").unwrap();
        std::fs::write(&target2, b"new").unwrap();
        store.record_failure(&marked2.to_string_lossy(), "p", "err");
        let removed2 = store.retry_failed(Some(vec![marked2.to_string_lossy().to_string()]));
        assert!(removed2.is_empty());
        assert!(store.is_failed(&marked2.to_string_lossy()));
        assert!(marked2.exists());
        assert_eq!(std::fs::read(&target2).unwrap(), b"new");
        let log = std::fs::read_to_string(paths.log(LogKind::Master)).unwrap();
        assert!(log.contains("_av1x conflict"));
    }

    #[test]
    fn av1x_migration_renames_and_excludes_once() {
        let (dir, paths, logger) = setup();
        let src = dir.path().join("src");
        let sub = src.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(src.join("a_av1x.mp4"), b"x").unwrap();
        std::fs::write(src.join("b_av1x.mp4"), b"x").unwrap();
        std::fs::write(src.join("b.mp4"), b"existing").unwrap(); // conflict
        std::fs::write(sub.join("c_AV1X.mkv"), b"x").unwrap();
        std::fs::write(src.join("normal.mp4"), b"x").unwrap();

        let mut doc = default_doc();
        doc["selected_config"] = json!(0);
        doc["configs"][0]["tab_batch"]["path"]["source_path"] = json!(src.to_string_lossy().replace('/', "\\"));

        let store = ManifestStore::load(&paths);
        store.migrate_av1x(&doc, &logger);

        assert!(src.join("a.mp4").exists());
        assert!(!src.join("a_av1x.mp4").exists());
        assert!(src.join("b_av1x.mp4").exists()); // conflict left in place
        assert!(sub.join("c.mkv").exists());
        assert!(src.join("normal.mp4").exists());

        let skipped = store.skipped_list();
        assert!(skipped.contains(&path_key(&src.join("a.mp4"))));
        assert!(skipped.contains(&path_key(&src.join("b_av1x.mp4"))));
        assert!(skipped.contains(&path_key(&sub.join("c.mkv"))));
        assert!(!skipped.contains(&path_key(&src.join("normal.mp4"))));
        assert!(paths.logs_dir.join(".av1x_migration_done").exists());

        // second run is a no-op
        let before = store.skipped_list();
        store.migrate_av1x(&doc, &logger);
        assert_eq!(before, store.skipped_list());
    }

    #[test]
    fn av1x_migration_with_no_sources_just_writes_marker() {
        let (_d, paths, logger) = setup();
        let doc = default_doc();
        let store = ManifestStore::load(&paths);
        store.migrate_av1x(&doc, &logger);
        assert!(paths.logs_dir.join(".av1x_migration_done").exists());
        assert!(store.skipped_list().is_empty());
    }
}
