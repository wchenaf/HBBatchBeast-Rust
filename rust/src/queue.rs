use crate::folder_key::folder_key_for;
use crate::history::HistoryIndex;
use crate::logging::{emit, Logger};
use crate::manifests::{path_key, read_path_lines, ManifestStore};
use crate::paths::LogKind;
use crate::probe::{self, MediaFacts};
use crate::validate::{ModeKind, ValidatedJob};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum CopyKind {
    Title,
    Srt,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub index: usize,
    pub source: String,
    pub preset: String,
    pub destination: String,
    pub destination_final: String,
    pub copy_kind: Option<CopyKind>,
    pub checked: bool,
    /// Same-stem sources with the same duration that are merged into this (higher-quality)
    /// source; they are removed once this source is converted and replaces its original.
    #[serde(default)]
    pub duplicate_sources: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanBuckets {
    pub already_replaced: Vec<String>,
    pub excluded_manifest: Vec<String>,
    pub already_converted: Vec<String>,
    pub failed_archived: Vec<String>,
    pub title_skipped: Vec<String>,
    pub av1x_marked: Vec<String>,
    pub duplicates_merged: Vec<String>,
    pub healthy_skipped: usize,
    pub copy_tasks: usize,
    pub new_tasks: usize,
}

/// Number of videos and distinct folders in a group.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderVideoCount {
    pub folders: usize,
    pub videos: usize,
}

/// Human-readable scan summary grouped by parent folder name and video files.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    /// Distinct folders (by parent folder name) and all video files (srt excluded).
    pub total: FolderVideoCount,
    /// Video files placed directly in a source root (included in `total.videos`).
    pub unfoldered_videos: usize,
    /// Already converted videos; `folders` counts only folders where every video is done.
    pub converted: FolderVideoCount,
    /// Videos queued for conversion; `folders` counts folders with at least one queued video.
    pub queued: FolderVideoCount,
    /// Total size in bytes of video files queued for conversion (copy tasks excluded).
    pub queued_bytes: u64,
    /// Folders having both converted and queued videos.
    pub partial_folders: usize,
    /// Copy tasks (srt and title-filter copies).
    pub copy_files: usize,
    pub already_replaced: FolderVideoCount,
    pub already_converted: FolderVideoCount,
    pub av1x_marked: FolderVideoCount,
    pub excluded: FolderVideoCount,
    pub failed: FolderVideoCount,
    pub title_filtered: FolderVideoCount,
    pub duplicates_merged: FolderVideoCount,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub legacy_total_found: usize,
    pub un_converted_files: usize,
    pub scanned_total: usize,
    pub queue: Vec<QueueItem>,
    pub buckets: ScanBuckets,
    pub summary: ScanSummary,
}

fn is_srt_name(file_name: &str) -> bool {
    file_name.contains(".srt") || file_name.contains(".SRT")
}

fn stem_of(file_name: &str) -> &str {
    match file_name.rfind('.') {
        Some(i) => &file_name[..i],
        None => file_name,
    }
}

/// Extension without the leading dot (empty/missing -> None).
fn ext_of(file_name: &str) -> Option<&str> {
    let pos = file_name.rfind('.')?;
    let ext = &file_name[pos + 1..];
    if ext.is_empty() {
        None
    } else {
        Some(ext)
    }
}

/// True when the source's folder holds another allowed-extension video with the same
/// stem but a different name (e.g. `movie.mp4` + `movie.wmv`). Both would otherwise
/// map to the same `movie_av1.mkv`; concurrent workers then corrupt the shared output
/// and verification fails for both, so the output name must carry the source extension.
fn has_stem_sibling(dir: &Path, file_name: &str, ext_lower: &[String]) -> bool {
    let stem = stem_of(file_name).to_lowercase();
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return false,
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = match p.file_name().and_then(|n| n.to_str()) {
            Some(n) => n,
            None => continue,
        };
        if name.eq_ignore_ascii_case(file_name) || is_srt_name(name) || !ext_allowed(name, ext_lower) {
            continue;
        }
        if stem_of(name).to_lowercase() == stem {
            return true;
        }
    }
    false
}

fn is_av1x_marked(file_name: &str) -> bool {
    stem_of(file_name).to_lowercase().ends_with("_av1x")
}

/// Legacy forever-fallback: a stem ending `_av1` (any extension), or the configured
/// output suffix followed by the configured container extension.
fn is_legacy_av1_output(file_name: &str, suffix: &str, container: &str) -> bool {
    let stem = stem_of(file_name).to_lowercase();
    if stem.ends_with("_av1") {
        return true;
    }
    if !suffix.is_empty() && !container.is_empty() {
        let ext = match file_name.rfind('.') {
            Some(i) => file_name[i + 1..].to_lowercase(),
            None => String::new(),
        };
        let want = container.trim_start_matches('.').to_lowercase();
        if !want.is_empty() && ext == want && stem.ends_with(&suffix.to_lowercase()) {
            return true;
        }
    }
    false
}

fn ext_allowed(file_name: &str, ext_lower: &[String]) -> bool {
    let pos = match file_name.rfind('.') {
        Some(i) => i,
        None => return false,
    };
    let ext = file_name[pos + 1..].to_lowercase();
    ext_lower.iter().any(|e| !e.is_empty() && *e == ext)
}

fn title_filter_hit(stem: &str, filter: &str) -> bool {
    filter.split(',').any(|t| !t.is_empty() && stem.contains(t))
}

/// Copy targets keep the original filename (legacy `destination_unmodified`).
pub fn build_copy_path(dest_root: &str, rel_parent: &str, file_name: &str) -> String {
    let mut p = PathBuf::from(dest_root.trim_end_matches('\\'));
    if !rel_parent.is_empty() {
        p.push(rel_parent.trim_start_matches('\\'));
    }
    p.push(file_name);
    p.to_string_lossy().to_string()
}

/// Output file name: `{stem}{suffix}{container}`, or `{stem}_{ext_tag}{suffix}{container}`
/// when the stem has same-stem sibling sources (keeps their outputs distinct).
fn output_name_for(file_name: &str, suffix: &str, container: &str, ext_tag: Option<&str>) -> String {
    let stem = stem_of(file_name);
    if is_srt_name(file_name) {
        return format!("{}.srt", stem);
    }
    match ext_tag {
        Some(tag) if !tag.is_empty() => format!("{}_{}{}{}", stem, tag, suffix, container),
        _ => format!("{}{}{}", stem, suffix, container),
    }
}

/// Join destination root + relative source parent + output file name.
fn join_output_path(dest_root: &str, rel_parent: &str, out_name: &str) -> String {
    let mut p = PathBuf::from(dest_root.trim_end_matches('\\'));
    if !rel_parent.is_empty() {
        p.push(rel_parent.trim_start_matches('\\'));
    }
    p.push(out_name);
    p.to_string_lossy().to_string()
}

/// Build the destination output path the same way legacy queueBuild does.
pub fn build_output_path(dest_root: &str, rel_parent: &str, file_name: &str, suffix: &str, container: &str) -> String {
    join_output_path(dest_root, rel_parent, &output_name_for(file_name, suffix, container, None))
}

/// Insert `_{n+1}` before the container extension so a duplicate destination stays unique.
fn tag_output_path(path: &str, container: &str, n: usize) -> String {
    if n == 0 {
        return path.to_string();
    }
    let p = Path::new(path);
    let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let cut = if !container.is_empty() && name.len() >= container.len() && name[name.len() - container.len()..].eq_ignore_ascii_case(container) {
        name.len() - container.len()
    } else {
        name.len()
    };
    let tagged = format!("{}_{}{}", &name[..cut], n + 1, &name[cut..]);
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tagged).to_string_lossy().to_string(),
        _ => tagged,
    }
}

const DUP_DURATION_TOLERANCE_SECS: f64 = 2.0;

/// Two probed durations count as the same video when they differ by at most 2 seconds.
fn durations_equal(a: f64, b: f64) -> bool {
    (a - b).abs() <= DUP_DURATION_TOLERANCE_SECS
}

/// One same-stem source candidate considered for duplicate merging.
struct DupCandidate {
    path: String,
    name: String,
    facts: MediaFacts,
    size: u64,
}

impl DupCandidate {
    /// Higher is better: resolution area, then bitrate (computed from size/duration when
    /// ffprobe omits it), then file size.
    fn quality_key(&self) -> (u64, u64, u64) {
        let area = self.facts.width.unwrap_or(0).saturating_mul(self.facts.height.unwrap_or(0));
        let bitrate = self.facts.bit_rate_bps.unwrap_or_else(|| {
            let dur = self.facts.duration_secs.unwrap_or(0.0);
            if dur > 0.0 {
                ((self.size as f64) * 8.0 / dur) as u64
            } else {
                0
            }
        });
        (area, bitrate, self.size)
    }
}

/// Index of the highest-quality candidate; ties pick the lexicographically smallest path
/// (case-insensitive) so the choice is deterministic.
fn pick_best_duplicate(cands: &[DupCandidate]) -> usize {
    let mut best = 0usize;
    for i in 1..cands.len() {
        let ki = cands[i].quality_key();
        let kb = cands[best].quality_key();
        let better = if ki != kb {
            ki > kb
        } else {
            cands[i].path.to_lowercase() < cands[best].path.to_lowercase()
        };
        if better {
            best = i;
        }
    }
    best
}

struct ScanCtx<'a> {
    job: &'a ValidatedJob,
    logger: &'a Logger,
    replaced: BTreeSet<String>,
    healthy: BTreeSet<String>,
    skipped: BTreeSet<String>,
    failed: BTreeSet<String>,
    history: HistoryIndex,
    ext_lower: Vec<String>,
    ffprobe: Option<PathBuf>,
    claimed_dests: HashSet<String>,
    handled_group_members: HashSet<String>,
    result: ScanResult,
}

impl<'a> ScanCtx<'a> {
    fn emit_progress(&self) {
        if self.result.scanned_total > 0 && self.result.scanned_total % 100 == 0 {
            emit(&self.logger.app, json!({"kind": "scan_total", "count": self.result.scanned_total}));
        }
        let qlen = self.result.queue.len();
        if qlen > 0 && qlen % 100 == 0 {
            emit(&self.logger.app, json!({"kind": "scan_build_queue", "count": qlen}));
        }
    }

    fn push_item(
        &mut self,
        source: &str,
        preset: &str,
        dest: &str,
        dest_final: &str,
        copy_kind: Option<CopyKind>,
        duplicate_sources: Vec<String>,
    ) {
        let index = self.result.queue.len();
        match copy_kind {
            Some(CopyKind::Srt) => self.result.buckets.copy_tasks += 1,
            Some(CopyKind::Title) => self.result.buckets.copy_tasks += 1,
            None => {
                if self.job.mode != ModeKind::HealthCheck {
                    self.result.buckets.new_tasks += 1;
                }
            }
        }
        self.result.queue.push(QueueItem {
            index,
            source: source.to_string(),
            preset: preset.to_string(),
            destination: dest.to_string(),
            destination_final: dest_final.to_string(),
            copy_kind,
            checked: true,
            duplicate_sources,
        });
        self.emit_progress();
    }

    /// Claim a unique destination path (appending `_2`, `_3`... when already claimed by
    /// another queued item); the temp final path gets the same tag.
    fn claim_unique_destination(&mut self, mut dest: String, mut dest_final: String) -> (String, String) {
        let container = self.job.container.clone();
        let mut n = 0usize;
        while !self.claimed_dests.insert(dest.to_lowercase()) {
            n += 1;
            dest = tag_output_path(&dest, &container, n);
            if !dest_final.is_empty() {
                dest_final = tag_output_path(&dest_final, &container, n);
            }
        }
        (dest, dest_final)
    }

    /// Duplicate merging needs ffprobe and at least one destructive source option.
    fn duplicate_merge_enabled(&self) -> bool {
        self.job.mode != ModeKind::HealthCheck
            && (self.job.replace_smaller || self.job.replace_always || self.job.delete_source_files)
            && self.ffprobe.is_some()
    }

    /// True when this file would be queued as a normal conversion task (same filters as
    /// `handle_file` up to step 10) and its plain output does not exist yet.
    fn is_merge_candidate(&self, full: &Path, file_name: &str, suffix: &str, plain_dest: &str) -> bool {
        let full_s = full.to_string_lossy().to_string();
        if !full.is_file() || is_srt_name(file_name) {
            return false;
        }
        // Apostrophe renaming happens inside handle_file; merged members bypass it.
        if self.job.remove_apostrophes && file_name.contains('\'') {
            return false;
        }
        if (self.job.replace_smaller || self.job.replace_always) && self.replaced.contains(&full_s) {
            return false;
        }
        if self.skipped.contains(&full_s) || self.failed.contains(&full_s) {
            return false;
        }
        if is_av1x_marked(file_name) || is_legacy_av1_output(file_name, suffix, &self.job.container) {
            return false;
        }
        let (folder, _) = folder_key_for(&full_s, &self.job.sources);
        if self.history.matches_scanned_output(&full_s, file_name, &folder) {
            return false;
        }
        if title_filter_hit(stem_of(file_name), &self.job.title_word_filter) {
            return false;
        }
        !Path::new(plain_dest).exists()
    }

    /// Merge a same-stem group when every member is convertible and all probed durations
    /// match (<= 2s spread): only the highest-quality source is queued (plain output name),
    /// the others become `duplicate_sources`. Returns false (no side effects) otherwise.
    fn try_handle_duplicate_group(&mut self, members: &[PathBuf], root: &str, y: usize) -> bool {
        if !self.duplicate_merge_enabled() || members.len() < 2 {
            return false;
        }
        let ffprobe = match &self.ffprobe {
            Some(p) => p.clone(),
            None => return false,
        };
        let suffix = self.job.suffixes.get(y).cloned().unwrap_or_default();
        let dest_root = self.job.dests.get(y).cloned().unwrap_or_default();
        let first = &members[0];
        let first_name = match first.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => return false,
        };
        let rel = first.strip_prefix(Path::new(root)).unwrap_or_else(|_| Path::new(&first_name));
        let rel_parent = rel.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let plain_name = output_name_for(&first_name, &suffix, &self.job.container, None);
        let plain_dest = join_output_path(&dest_root, &rel_parent, &plain_name);

        let mut cands: Vec<DupCandidate> = Vec::with_capacity(members.len());
        for m in members {
            let name = match m.file_name().and_then(|n| n.to_str()) {
                Some(n) => n.to_string(),
                None => return false,
            };
            if !self.is_merge_candidate(m, &name, &suffix, &plain_dest) {
                return false;
            }
            let size = std::fs::metadata(m).map(|md| md.len()).unwrap_or(0);
            let probed = probe::probe_blocking(&ffprobe, m);
            match probed.facts.duration_secs {
                Some(d) if probed.facts.probe_ok && d > 0.0 => {}
                _ => return false,
            }
            cands.push(DupCandidate { path: m.to_string_lossy().to_string(), name, facts: probed.facts, size });
        }
        let min_d = cands.iter().map(|c| c.facts.duration_secs.unwrap_or(0.0)).fold(f64::INFINITY, f64::min);
        let max_d = cands.iter().map(|c| c.facts.duration_secs.unwrap_or(0.0)).fold(f64::NEG_INFINITY, f64::max);
        if !durations_equal(min_d, max_d) {
            return false;
        }

        let best_idx = pick_best_duplicate(&cands);
        let best = &cands[best_idx];
        let companions: Vec<String> =
            cands.iter().enumerate().filter(|(i, _)| *i != best_idx).map(|(_, c)| c.path.clone()).collect();
        let out_name = output_name_for(&best.name, &suffix, &self.job.container, None);
        let dest = join_output_path(&dest_root, &rel_parent, &out_name);
        let dest_final = if self.job.temp_toggle {
            let final_root = self.job.temp_finals.get(y).cloned().unwrap_or_default();
            join_output_path(&final_root, &rel_parent, &out_name)
        } else {
            String::new()
        };
        let (dest, dest_final) = self.claim_unique_destination(dest, dest_final);

        // Best source accounts like a normal conversion task; companions go to the merged bucket.
        self.result.scanned_total += 1;
        self.result.legacy_total_found += 1;
        if !Path::new(&dest).exists() {
            self.result.un_converted_files += 1;
        }
        for comp in &companions {
            self.result.scanned_total += 1;
            self.result.legacy_total_found += 1;
            self.result.buckets.duplicates_merged.push(comp.clone());
            self.emit_progress();
        }
        self.logger.console(&format!(
            "Merged duplicate sources: best={} duration={:.1}s companions={}",
            best.path,
            best.facts.duration_secs.unwrap_or(0.0),
            companions.join("|")
        ));
        let preset = self.job.presets.get(y).cloned().unwrap_or_default();
        let best_path = best.path.clone();
        self.push_item(&best_path, &preset, &dest, &dest_final, None, companions);
        true
    }

    fn handle_file(&mut self, full: &Path, root: &str, y: usize) {
        let mut full = full.to_path_buf();
        let file_name = match full.file_name() {
            Some(f) => f.to_string_lossy().to_string(),
            None => return,
        };
        if !ext_allowed(&file_name, &self.ext_lower) {
            return;
        }

        // remove_filename_apostrophes: rename source file, skip file on failure (legacy behaviour)
        if self.job.remove_apostrophes {
            let s = full.to_string_lossy().to_string();
            if s.contains('\'') {
                let renamed = PathBuf::from(s.replace('\'', " "));
                if std::fs::rename(&full, &renamed).is_err() {
                    return;
                }
                full = renamed;
            }
        }
        let full_s = full.to_string_lossy().to_string();
        let file_name = match full.file_name() {
            Some(f) => f.to_string_lossy().to_string(),
            None => return,
        };

        let preset = self.job.presets.get(y).cloned().unwrap_or_default();
        let suffix = self.job.suffixes.get(y).cloned().unwrap_or_default();

        if self.job.mode == ModeKind::HealthCheck {
            self.result.scanned_total += 1;
            if self.healthy.contains(&full_s) {
                self.result.buckets.healthy_skipped += 1;
                return;
            }
            self.result.legacy_total_found += 1;
            self.push_item(&full_s, &preset, "", "", None, Vec::new());
            self.emit_progress();
            return;
        }

        // replaced list exclusion (legacy: not counted in totalFileFoundCounter)
        if (self.job.replace_smaller || self.job.replace_always) && self.replaced.contains(&full_s) {
            self.result.scanned_total += 1;
            self.result.buckets.already_replaced.push(full_s);
            self.emit_progress();
            return;
        }

        // conversion history: recognized by exact path, output name+size, or folder+size
        let (folder, _) = folder_key_for(&full_s, &self.job.sources);
        if !self.skipped.contains(&full_s) && self.history.matches_scanned_output(&full_s, &file_name, &folder) {
            self.result.scanned_total += 1;
            self.result.buckets.already_replaced.push(full_s);
            self.emit_progress();
            return;
        }
        // permanent `_av1` suffix fallback (legacy converted outputs)
        if !self.skipped.contains(&full_s) && is_legacy_av1_output(&file_name, &suffix, &self.job.container) {
            self.result.scanned_total += 1;
            self.result.buckets.already_replaced.push(full_s);
            self.emit_progress();
            return;
        }
        // `_av1x` marked files (failed / larger output / manually marked)
        if !self.skipped.contains(&full_s) && is_av1x_marked(&file_name) {
            self.result.scanned_total += 1;
            self.result.buckets.av1x_marked.push(full_s);
            self.emit_progress();
            return;
        }

        self.result.scanned_total += 1;
        self.result.legacy_total_found += 1;

        let rel = full.strip_prefix(Path::new(root)).unwrap_or(Path::new(&file_name));
        let rel_parent = rel.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let dest_root = self.job.dests.get(y).cloned().unwrap_or_default();
        let parent_dir = full.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let ext_tag = if has_stem_sibling(&parent_dir, &file_name, &self.ext_lower) {
            ext_of(&file_name).map(|e| e.to_lowercase())
        } else {
            None
        };
        let out_name = output_name_for(&file_name, &suffix, &self.job.container, ext_tag.as_deref());
        let dest = join_output_path(&dest_root, &rel_parent, &out_name);
        let dest_final = if self.job.temp_toggle {
            let final_root = self.job.temp_finals.get(y).cloned().unwrap_or_default();
            join_output_path(&final_root, &rel_parent, &out_name)
        } else {
            String::new()
        };

        // Output directories are created lazily in the engine right before a file
        // is actually written, and pruned once empty, so scans never litter the
        // destination/staging folder with empty subfolders.

        let exists = Path::new(&dest).exists();
        if !exists {
            self.result.un_converted_files += 1;
        }

        // classification order
        if self.skipped.contains(&full_s) {
            self.result.buckets.excluded_manifest.push(full_s);
            self.emit_progress();
            return;
        }
        if exists {
            self.result.buckets.already_converted.push(full_s);
            self.emit_progress();
            return;
        }
        if self.failed.contains(&full_s) {
            self.result.buckets.failed_archived.push(full_s);
            self.emit_progress();
            return;
        }
        if is_srt_name(&file_name) {
            let copy_dest = build_copy_path(&dest_root, &rel_parent, &file_name);
            let copy_final = if self.job.temp_toggle {
                let final_root = self.job.temp_finals.get(y).cloned().unwrap_or_default();
                build_copy_path(&final_root, &rel_parent, &file_name)
            } else {
                String::new()
            };
            self.push_item(&full_s, &preset, &copy_dest, &copy_final, Some(CopyKind::Srt), Vec::new());
            return;
        }
        let stem = stem_of(&file_name);
        if title_filter_hit(stem, &self.job.title_word_filter) {
            if self.job.copy_filtered_files {
                let copy_dest = build_copy_path(&dest_root, &rel_parent, &file_name);
                let copy_final = if self.job.temp_toggle {
                    let final_root = self.job.temp_finals.get(y).cloned().unwrap_or_default();
                    build_copy_path(&final_root, &rel_parent, &file_name)
                } else {
                    String::new()
                };
                self.push_item(&full_s, &preset, &copy_dest, &copy_final, Some(CopyKind::Title), Vec::new());
            } else {
                self.result.buckets.title_skipped.push(full_s);
                self.emit_progress();
            }
            return;
        }
        // Never hand two queued items the same output path (e.g. duplicated source roots).
        let (dest, dest_final) = self.claim_unique_destination(dest, dest_final);
        self.push_item(&full_s, &preset, &dest, &dest_final, None, Vec::new());
    }
}

fn walk_dir(dir: &Path, ctx: &mut ScanCtx, root: &str, y: usize) {
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        match entry.file_type() {
            Ok(ft) => {
                if ft.is_dir() {
                    walk_dir(&p, ctx, root, y);
                } else if ft.is_file() {
                    files.push(p);
                }
            }
            Err(_) => {}
        }
    }
    if ctx.duplicate_merge_enabled() {
        let mut groups: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for p in &files {
            let name = match p.file_name().and_then(|n| n.to_str()) {
                Some(n) => n,
                None => continue,
            };
            if is_srt_name(name) || !ext_allowed(name, &ctx.ext_lower) {
                continue;
            }
            groups.entry(stem_of(name).to_lowercase()).or_default().push(p.clone());
        }
        for (_, members) in groups {
            if members.len() >= 2 && ctx.try_handle_duplicate_group(&members, root, y) {
                for m in &members {
                    ctx.handled_group_members.insert(m.to_string_lossy().to_string());
                }
            }
        }
    }
    for p in files {
        let key = p.to_string_lossy().to_string();
        if ctx.handled_group_members.contains(&key) {
            continue;
        }
        ctx.handle_file(&p, root, y);
    }
}

#[derive(Default)]
struct SummaryAcc {
    total_videos: usize,
    unfoldered_videos: usize,
    folder_totals: HashMap<String, usize>,
    folder_done: HashMap<String, usize>,
    folder_queued: HashMap<String, usize>,
}

impl SummaryAcc {
    fn add_paths(&mut self, paths: &[String], done: bool, queued: bool, roots: &[String]) -> FolderVideoCount {
        let mut stat = FolderVideoCount::default();
        let mut folders: HashSet<String> = HashSet::new();
        for p in paths {
            let is_srt = Path::new(p).file_name().and_then(|n| n.to_str()).map(is_srt_name).unwrap_or(false);
            if is_srt {
                continue;
            }
            stat.videos += 1;
            self.total_videos += 1;
            let (folder, _) = folder_key_for(p, roots);
            if folder.is_empty() {
                self.unfoldered_videos += 1;
                continue;
            }
            let key = folder.to_lowercase();
            folders.insert(key.clone());
            *self.folder_totals.entry(key.clone()).or_insert(0) += 1;
            if done {
                *self.folder_done.entry(key.clone()).or_insert(0) += 1;
            }
            if queued {
                *self.folder_queued.entry(key.clone()).or_insert(0) += 1;
            }
        }
        stat.folders = folders.len();
        stat
    }
}

fn summarize_result(result: &ScanResult, roots: &[String]) -> ScanSummary {
    let mut acc = SummaryAcc::default();
    let b = &result.buckets;
    let mut summary = ScanSummary::default();

    summary.already_replaced = acc.add_paths(&b.already_replaced, true, false, roots);
    summary.already_converted = acc.add_paths(&b.already_converted, true, false, roots);
    summary.av1x_marked = acc.add_paths(&b.av1x_marked, false, false, roots);
    summary.excluded = acc.add_paths(&b.excluded_manifest, false, false, roots);
    summary.failed = acc.add_paths(&b.failed_archived, false, false, roots);
    summary.title_filtered = acc.add_paths(&b.title_skipped, false, false, roots);
    summary.duplicates_merged = acc.add_paths(&b.duplicates_merged, false, false, roots);

    let queued_sources: Vec<String> = result.queue.iter().filter(|q| q.copy_kind.is_none()).map(|q| q.source.clone()).collect();
    summary.queued = acc.add_paths(&queued_sources, false, true, roots);
    summary.queued_bytes = queued_sources
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    summary.copy_files = result.queue.iter().filter(|q| q.copy_kind.is_some()).count();

    summary.total.videos = acc.total_videos;
    summary.total.folders = acc.folder_totals.len();
    summary.unfoldered_videos = acc.unfoldered_videos;

    summary.converted.videos = summary.already_replaced.videos + summary.already_converted.videos;
    summary.converted.folders = acc
        .folder_totals
        .iter()
        .filter(|(t, total)| **total > 0 && acc.folder_done.get(*t).copied().unwrap_or(0) == **total)
        .count();
    summary.partial_folders =
        acc.folder_queued.keys().filter(|t| acc.folder_done.get(*t).copied().unwrap_or(0) > 0).count();

    summary
}

/// Delete partial outputs left behind by a previous run that crashed or was force-killed.
/// Each encode registers a marker under `Logs/pending_outputs/`; the marker is removed when
/// the item completes, so any marker still present at scan time belongs to an interrupted item.
fn cleanup_pending_outputs(logger: &Logger, job: &ValidatedJob) {
    let dir = logger.paths.pending_outputs_dir();
    let rd = match std::fs::read_dir(&dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let roots: Vec<String> = job.dests.iter().chain(job.temp_finals.iter()).cloned().collect();
    for entry in rd.flatten() {
        let marker = entry.path();
        if !marker.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&marker).unwrap_or_default();
        for line in text.lines() {
            let out = line.trim();
            if out.is_empty() {
                continue;
            }
            let p = Path::new(out);
            if p.is_file() {
                match std::fs::remove_file(p) {
                    Ok(_) => logger.console(&format!("Removed incomplete output from previous run:{}", out)),
                    Err(e) => logger.console(&format!("Failed to remove incomplete output:{}: {}", out, e)),
                }
            }
            if let Some(parent) = p.parent() {
                crate::paths::prune_empty_dirs(parent, &roots);
            }
        }
        let _ = std::fs::remove_file(&marker);
    }
}

/// Scan all configured sources and build the conversion queue with visibility buckets.
/// `ffprobe` is required for same-stem duplicate merging (probed durations/quality).
pub async fn scan(job: &ValidatedJob, manifests: &ManifestStore, logger: &Logger, ffprobe: Option<&Path>) -> ScanResult {
    let job = job.clone();
    let logger = logger.clone();
    let ffprobe = ffprobe.map(|p| p.to_path_buf());
    cleanup_pending_outputs(&logger, &job);
    let replaced: BTreeSet<String> = read_path_lines(&logger.paths.log(LogKind::Replaced)).into_iter().collect();
    let healthy: BTreeSet<String> = read_path_lines(&logger.paths.log(LogKind::Healthy)).into_iter().collect();
    let skipped = manifests.skipped_snapshot();
    let failed = manifests.failed_keys_snapshot();
    let history = HistoryIndex::load(&logger.paths);

    let handle = tokio::task::spawn_blocking(move || {
        let ext_lower: Vec<String> = job.ext_filter.split(',').map(|s| s.to_lowercase()).collect();
        let mut ctx = ScanCtx {
            job: &job,
            logger: &logger,
            replaced,
            healthy,
            skipped,
            failed,
            history,
            ext_lower,
            ffprobe,
            claimed_dests: HashSet::new(),
            handled_group_members: HashSet::new(),
            result: ScanResult::default(),
        };
        for y in 0..job.sources.len() {
            let root = job.sources[y].trim_end_matches('\\').to_string();
            walk_dir(Path::new(&root), &mut ctx, &root, y);
        }
        if job.reverse_queue {
            ctx.result.queue.reverse();
            for (i, item) in ctx.result.queue.iter_mut().enumerate() {
                item.index = i;
            }
        }
        let mut result = ctx.result;
        result.summary = summarize_result(&result, &job.sources);
        result
    });
    handle.await.unwrap_or_default()
}

/// Convenience helper used by engine/manifest commands.
pub fn key_of(path: &Path) -> String {
    path_key(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FormState;
    use crate::paths::Paths;
    use crate::validate::{validate, ModeKind, ValidateOutcome};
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

    struct Fixture {
        dir: tempfile::TempDir,
        paths: Paths,
        logger: Logger,
        form: FormState,
        src: PathBuf,
        dst: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        paths.ensure_layout();
        let logger = Logger::new(paths.clone(), None);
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
        form.worker_instance_number = "4".into();
        form.title_word_filter = "_skip".into();
        Fixture { dir, paths, logger, form, src, dst }
    }

    fn job_from(form: &FormState, mode: ModeKind) -> ValidatedJob {
        match validate(form, mode, &texts(), &chrono::Local::now()) {
            ValidateOutcome::Ok { job } => job,
            other => panic!("validation failed: {:?}", other),
        }
    }

    #[tokio::test]
    async fn classification_buckets_and_order() {
        let f = fixture();
        let mut form = f.form.clone();
        form.copy_filtered_files_toggle = true;
        form.copy_srt_files_toggle = true;
        form.custom_preset_string = "--preset-import-file \"A.json\" -Z \"AV1\"".into();
        // validation requires custom preset lines == sources (1) ok
        std::fs::write(f.src.join("new.mp4"), b"x").unwrap();
        std::fs::create_dir_all(f.src.join("sub")).unwrap();
        std::fs::write(f.src.join("sub").join("nested.mp4"), b"y").unwrap();
        std::fs::write(f.src.join("converted.mp4"), b"x").unwrap();
        std::fs::write(f.dst.join("converted_av1.mkv"), b"done").unwrap();
        std::fs::write(f.src.join("replaced.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("excluded.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("failed.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("title_skip_word.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("sub").join("s.srt"), b"x").unwrap();
        std::fs::write(f.src.join("not_video.txt"), b"x").unwrap();

        // replaced list entry for replaced.mp4
        std::fs::write(
            f.paths.log(LogKind::Replaced),
            format!("{}\n", f.src.join("replaced.mp4").to_string_lossy()),
        )
        .unwrap();
        let store = ManifestStore::load(&f.paths);
        store.add_skipped(&f.src.join("excluded.mp4").to_string_lossy());
        store.record_failure(&f.src.join("failed.mp4").to_string_lossy(), "p", "err");
        // title filter must skip this one: use a separate form with copy_filtered off
        let job_copy = job_from(&form, ModeKind::ScanAndConvert);
        let res = scan(&job_copy, &store, &f.logger, None).await;
        // title_skip_word.mp4 is copied because copy_filtered_files=true
        assert_eq!(res.buckets.already_replaced.len(), 1);
        assert_eq!(res.buckets.excluded_manifest.len(), 1);
        assert_eq!(res.buckets.already_converted.len(), 1);
        assert_eq!(res.buckets.failed_archived.len(), 1);
        assert_eq!(res.buckets.title_skipped.len(), 0);
        // queue: new.mp4, sub/nested.mp4, title_skip_word.mp4 (copy title), sub/s.srt (copy srt)
        assert_eq!(res.queue.len(), 4);
        assert_eq!(res.buckets.new_tasks, 2);
        assert_eq!(res.buckets.copy_tasks, 2);
        assert!(res.queue.iter().any(|q| q.source.ends_with("s.srt") && q.copy_kind == Some(CopyKind::Srt)));
        assert!(res
            .queue
            .iter()
            .any(|q| q.source.ends_with("title_skip_word.mp4") && q.copy_kind == Some(CopyKind::Title)));
        let nested = res.queue.iter().find(|q| q.source.ends_with("nested.mp4")).unwrap();
        assert!(nested.destination.ends_with(r"dst\sub\nested_av1.mkv"));
        // Scan must not create output subdirectories; the engine creates them lazily.
        assert!(!f.dst.join("sub").is_dir());

        // identity: scanned_total == buckets + queue
        let sum = res.buckets.already_replaced.len()
            + res.buckets.excluded_manifest.len()
            + res.buckets.already_converted.len()
            + res.buckets.failed_archived.len()
            + res.buckets.title_skipped.len()
            + res.buckets.av1x_marked.len()
            + res.buckets.duplicates_merged.len()
            + res.queue.len();
        assert_eq!(sum, res.scanned_total);
        assert_eq!(res.legacy_total_found, res.scanned_total - res.buckets.already_replaced.len());
        // un_converted: output missing among non-replaced extension-valid files
        assert_eq!(res.un_converted_files, 6); // new,nested,excluded,failed,title_skip_av1,s.srt (converted exists; replaced excluded)

        // with copy_filtered off -> title skip goes to bucket not queue
        let mut form2 = f.form.clone();
        form2.copy_srt_files_toggle = false;
        let job2 = job_from(&form2, ModeKind::ScanAndConvert);
        let res2 = scan(&job2, &store, &f.logger, None).await;
        assert_eq!(res2.buckets.title_skipped.len(), 1);
        assert!(res2.queue.iter().all(|q| !q.source.ends_with("title_skip_word.mp4")));
        assert_eq!(res2.queue.len(), 2);
    }

    #[tokio::test]
    async fn legacy_av1_fallback_and_av1x_bucket() {
        let f = fixture();
        std::fs::write(f.src.join("old_av1.mkv"), b"x").unwrap();
        std::fs::write(f.src.join("old2_av1.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("marked_av1x.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("marked2_AV1X.mkv"), b"x").unwrap();
        std::fs::write(f.src.join("normal.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("skipped_av1.mkv"), b"x").unwrap();
        let store = ManifestStore::load(&f.paths);
        store.add_skipped(&f.src.join("skipped_av1.mkv").to_string_lossy());
        // Literal `_av1` fallback must work even when the configured suffix is off and
        // container differs; `_av1x` must never be caught by the `_av1` fallback.
        let mut form = f.form.clone();
        form.file_name_suffix_toggle = false;
        form.container = ".mp4".into();
        form.replace_original_file_if_converted_is_smaller_toggle = false;
        let job = job_from(&form, ModeKind::ScanAndConvert);
        let res = scan(&job, &store, &f.logger, None).await;
        assert_eq!(res.buckets.already_replaced.len(), 2);
        assert!(res.buckets.already_replaced.iter().any(|p| p.ends_with("old_av1.mkv")));
        assert!(res.buckets.already_replaced.iter().any(|p| p.ends_with("old2_av1.mp4")));
        assert_eq!(res.buckets.av1x_marked.len(), 2);
        assert!(res.buckets.av1x_marked.iter().any(|p| p.ends_with("marked_av1x.mp4")));
        assert!(res.buckets.av1x_marked.iter().any(|p| p.ends_with("marked2_AV1X.mkv")));
        // skipped manifest wins over the `_av1` fallback
        assert_eq!(res.buckets.excluded_manifest.len(), 1);
        assert!(res.buckets.excluded_manifest[0].ends_with("skipped_av1.mkv"));
        assert_eq!(res.queue.len(), 1);
        assert!(res.queue[0].source.ends_with("normal.mp4"));
        assert_eq!(res.buckets.new_tasks, 1);
        assert_eq!(res.scanned_total, 6);
        assert_eq!(res.legacy_total_found, 2);
        assert_eq!(res.un_converted_files, 2);
    }

    #[tokio::test]
    async fn scan_summary_groups_by_folder_and_video() {
        let f = fixture();
        let mkdir = |rel: &str| {
            let d = f.src.join(rel);
            std::fs::create_dir_all(&d).unwrap();
            d
        };
        // Movie1: 2 queued videos -> pending folder (5 + 7 bytes)
        let m1 = mkdir("Movie1");
        std::fs::write(m1.join("a.mp4"), b"12345").unwrap();
        std::fs::write(m1.join("b.mp4"), b"1234567").unwrap();
        // Movie2: destination output exists -> fully converted folder (2 bytes, not queued)
        let m2 = mkdir("Movie2");
        std::fs::write(m2.join("clip.mp4"), b"12").unwrap();
        std::fs::create_dir_all(f.dst.join("Movie2")).unwrap();
        std::fs::write(f.dst.join("Movie2").join("clip_av1.mkv"), b"done").unwrap();
        // Movie3: legacy `_av1` suffix -> fully converted folder (6 bytes, not queued)
        let m3 = mkdir("Movie3");
        std::fs::write(m3.join("clip_av1.mkv"), b"123456").unwrap();
        // Movie4: one converted `_av1` + one source mp4 -> partially converted folder (3 queued + 8 bytes output)
        let m4 = mkdir("Movie4");
        std::fs::write(m4.join("clip.mp4"), b"123").unwrap();
        std::fs::write(m4.join("clip_av1.mkv"), b"12345678").unwrap();
        // Video directly in the source root -> counted in totals as unfoldered (10 queued bytes).
        std::fs::write(f.src.join("loose.mp4"), b"1234567890").unwrap();

        let job = job_from(&f.form, ModeKind::ScanOnly);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, None).await;
        let s = &res.summary;
        assert_eq!(s.total.videos, 7);
        assert_eq!(s.total.folders, 4);
        assert_eq!(s.unfoldered_videos, 1);
        assert_eq!(s.converted.videos, 3);
        assert_eq!(s.converted.folders, 2);
        assert_eq!(s.queued.videos, 4);
        assert_eq!(s.queued.folders, 2);
        assert_eq!(s.queued_bytes, 25);
        assert_eq!(s.partial_folders, 1);
        assert_eq!(s.already_replaced, FolderVideoCount { folders: 2, videos: 2 });
        assert_eq!(s.already_converted, FolderVideoCount { folders: 1, videos: 1 });
        assert_eq!(s.copy_files, 0);
        // every video lands in exactly one bucket or the queue
        let categorized = s.converted.videos
            + s.queued.videos
            + s.av1x_marked.videos
            + s.excluded.videos
            + s.failed.videos
            + s.title_filtered.videos;
        assert_eq!(categorized, s.total.videos);
    }

    #[tokio::test]
    async fn scan_cleans_pending_partial_outputs() {
        let f = fixture();
        std::fs::write(f.src.join("clip.mp4"), b"x").unwrap();
        let part = f.dst.join("sub").join("clip_av1.mkv");
        std::fs::create_dir_all(part.parent().unwrap()).unwrap();
        std::fs::write(&part, b"partial").unwrap();
        let pending = f.paths.pending_outputs_dir();
        std::fs::create_dir_all(&pending).unwrap();
        std::fs::write(pending.join("deadbeef.txt"), format!("{}\n", part.to_string_lossy())).unwrap();

        let job = job_from(&f.form, ModeKind::ScanOnly);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, None).await;

        assert!(!part.exists(), "partial output must be deleted during scan");
        assert!(!f.dst.join("sub").exists(), "empty staging subdir must be pruned");
        assert!(f.dst.is_dir(), "configured root stays");
        assert_eq!(std::fs::read_dir(&pending).unwrap().count(), 0, "marker cleared");
        assert_eq!(res.buckets.already_converted.len(), 0);
        assert_eq!(res.queue.len(), 1, "source must be queued again instead of treated as converted");
    }

    #[tokio::test]
    async fn history_records_prevent_requeue_after_path_changes() {
        let f = fixture();
        let done = f.src.join("recorded_done.mkv");
        let moved = f.src.join("moved_out.mkv");
        let renamed = f.src.join("Movie777").join("renamed.mkv");
        std::fs::create_dir_all(renamed.parent().unwrap()).unwrap();
        std::fs::write(&done, b"0123456789").unwrap();
        std::fs::write(&moved, b"abcdefghij").unwrap();
        std::fs::write(&renamed, b"qwertyuiop").unwrap();
        std::fs::write(f.src.join("normal.mp4"), b"x").unwrap();
        let mk = |output_path: String, output_name: &str, result: &str, folder: &str, size: u64| {
            let mut r = crate::history::ConversionRecord::default();
            r.record_kind = "backfill".into();
            r.time = "2026-12-28T20:00:00+08:00".into();
            r.result = result.into();
            r.folder = folder.into();
            r.output_path = output_path;
            r.output_name = output_name.into();
            r.output_size_bytes = size;
            r.output_fingerprint = Some("0123456789abcdef".into());
            r
        };
        crate::history::append_record(
            &f.paths,
            &mk(done.to_string_lossy().to_string(), "recorded_done.mkv", "backfilled", "", 10),
        )
        .unwrap();
        crate::history::append_record(
            &f.paths,
            &mk(r"X:\oldfolder\moved_out.mkv".into(), "moved_out.mkv", "backfilled", "", 10),
        )
        .unwrap();
        crate::history::append_record(
            &f.paths,
            &mk(r"X:\oldfolder\old_name.mkv".into(), "old_name.mkv", "original_replaced", "Movie777", 10),
        )
        .unwrap();
        let job = job_from(&f.form, ModeKind::ScanAndConvert);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, None).await;
        assert_eq!(res.buckets.already_replaced.len(), 3);
        assert!(res.buckets.already_replaced.iter().any(|p| p.ends_with("recorded_done.mkv")));
        assert!(res.buckets.already_replaced.iter().any(|p| p.ends_with("moved_out.mkv")));
        assert!(res.buckets.already_replaced.iter().any(|p| p.ends_with("renamed.mkv")));
        assert_eq!(res.queue.len(), 1);
        assert!(res.queue[0].source.ends_with("normal.mp4"));
        assert_eq!(res.scanned_total, 4);
        assert_eq!(res.legacy_total_found, 1);
        assert_eq!(res.un_converted_files, 1);
    }

    #[tokio::test]
    async fn reverse_and_temp_final_paths() {
        let f = fixture();
        let temp_dst = f.dir.path().join("tmpdst");
        std::fs::create_dir_all(&temp_dst).unwrap();
        let mut form = f.form.clone();
        form.temp_toggle = true;
        form.temp_destination_path = temp_dst.to_string_lossy().to_string();
        form.reverse_file_queue = true;
        std::fs::write(f.src.join("a.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("b.mp4"), b"x").unwrap();
        let job = job_from(&form, ModeKind::ScanAndConvert);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, None).await;
        assert_eq!(res.queue.len(), 2);
        let srcs: Vec<&str> = res.queue.iter().map(|q| q.source.as_str()).collect();
        assert!(srcs[0] > srcs[1], "queue must be reversed");
        assert_eq!(res.queue[0].index, 0);
        assert!(res.queue[0].destination.contains("dst"));
        assert!(res.queue[0].destination_final.contains("tmpdst"));
    }

    #[tokio::test]
    async fn apostrophe_rename_and_skip_on_failure() {
        let f = fixture();
        let name = format!("it's a {}.mp4", f.dir.path().file_name().unwrap().to_string_lossy());
        let p = f.src.join(&name);
        std::fs::write(&p, b"x").unwrap();
        let mut form = f.form.clone();
        form.remove_filename_apostrophes = true;
        let job = job_from(&form, ModeKind::ScanOnly);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, None).await;
        assert!(res.queue.iter().all(|q| !q.source.contains('\'')));
        let expected = name.replace('\'', " ");
        assert!(f.src.join(&expected).exists());
    }

    #[tokio::test]
    async fn health_check_buckets_healthy_files() {
        let f = fixture();
        std::fs::write(f.src.join("ok.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("new.mp4"), b"y").unwrap();
        std::fs::write(f.paths.log(LogKind::Healthy), format!("{}\n", f.src.join("ok.mp4").to_string_lossy())).unwrap();
        let job = job_from(&f.form, ModeKind::HealthCheck);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, None).await;
        assert_eq!(res.buckets.healthy_skipped, 1);
        assert_eq!(res.queue.len(), 1);
        assert!(res.queue[0].source.ends_with("new.mp4"));
        assert_eq!(res.queue[0].destination, "");
        assert_eq!(res.scanned_total, 2);
        assert_eq!(res.legacy_total_found, 1);
        assert_eq!(res.un_converted_files, 0);
    }

    #[test]
    fn output_path_builder_matches_legacy_shapes() {
        assert_eq!(
            build_output_path(r"C:\out", r"sub\deep", "name.mp4", "_av1", ".mkv"),
            r"C:\out\sub\deep\name_av1.mkv"
        );
        assert_eq!(build_output_path(r"C:\out", "", "name.mp4", "", ".mp4"), r"C:\out\name.mp4");
        assert_eq!(build_output_path(r"C:\out", "sub", "x.srt", "_av1", ".mkv"), r"C:\out\sub\x.srt");
    }

    #[test]
    fn tag_output_path_inserts_number_before_container() {
        assert_eq!(tag_output_path(r"C:\out\x_av1.mkv", ".mkv", 0), r"C:\out\x_av1.mkv");
        assert_eq!(tag_output_path(r"C:\out\x_av1.mkv", ".mkv", 1), r"C:\out\x_av1_2.mkv");
        assert_eq!(tag_output_path("x_av1.mkv", ".mkv", 2), "x_av1_3.mkv");
        assert_eq!(tag_output_path(r"C:\out\x_av1", "", 1), r"C:\out\x_av1_2");
    }

    #[tokio::test]
    async fn same_stem_different_extension_gets_unique_destinations() {
        let f = fixture();
        std::fs::write(f.src.join("dup.mp4"), b"x").unwrap();
        std::fs::write(f.src.join("dup.wmv"), b"y").unwrap();
        std::fs::write(f.src.join("solo.mp4"), b"z").unwrap();
        let job = job_from(&f.form, ModeKind::ScanAndConvert);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, None).await;
        assert_eq!(res.queue.len(), 3);
        let dest_of = |suffix: &str| {
            res.queue
                .iter()
                .find(|q| q.source.ends_with(suffix))
                .map(|q| q.destination.clone())
                .unwrap()
        };
        assert!(dest_of("dup.mp4").ends_with(r"dst\dup_mp4_av1.mkv"));
        assert!(dest_of("dup.wmv").ends_with(r"dst\dup_wmv_av1.mkv"));
        // a stem without siblings keeps the legacy output name
        assert!(dest_of("solo.mp4").ends_with(r"dst\solo_av1.mkv"));
        let unique: HashSet<String> = res.queue.iter().map(|q| q.destination.to_lowercase()).collect();
        assert_eq!(unique.len(), 3, "destinations must be unique: {:?}", res.queue);
    }

    fn dup_cand(path: &str, w: u64, h: u64, bitrate: Option<u64>, size: u64) -> DupCandidate {
        DupCandidate {
            path: path.to_string(),
            name: Path::new(path).file_name().unwrap().to_string_lossy().to_string(),
            facts: MediaFacts { width: Some(w), height: Some(h), bit_rate_bps: bitrate, duration_secs: Some(60.0), ..Default::default() },
            size,
        }
    }

    #[test]
    fn durations_equal_uses_two_second_tolerance() {
        assert!(durations_equal(100.0, 102.0));
        assert!(durations_equal(100.0, 98.0));
        assert!(!durations_equal(100.0, 102.01));
    }

    #[test]
    fn pick_best_duplicate_orders_by_quality_then_path() {
        // higher resolution wins even with smaller size
        let c = vec![
            dup_cand(r"a.mp4", 1280, 720, Some(10_000_000), 900),
            dup_cand(r"b.wmv", 1920, 1080, Some(1_000), 100),
        ];
        assert_eq!(pick_best_duplicate(&c), 1);
        // same resolution -> higher bitrate
        let c = vec![
            dup_cand(r"a.mp4", 1920, 1080, Some(2_000), 900),
            dup_cand(r"b.wmv", 1920, 1080, Some(9_000), 100),
        ];
        assert_eq!(pick_best_duplicate(&c), 1);
        // same resolution + bitrate -> larger size
        let c = vec![
            dup_cand(r"a.mp4", 1920, 1080, Some(9_000), 100),
            dup_cand(r"b.wmv", 1920, 1080, Some(9_000), 900),
        ];
        assert_eq!(pick_best_duplicate(&c), 1);
        // full tie -> lexicographically smallest path (case-insensitive)
        let c = vec![
            dup_cand(r"B.wmv", 1920, 1080, Some(9_000), 100),
            dup_cand(r"a.mp4", 1920, 1080, Some(9_000), 100),
        ];
        assert_eq!(pick_best_duplicate(&c), 1);
        // missing bitrate falls back to size * 8 / duration
        let c = vec![dup_cand(r"a.mp4", 1920, 1080, None, 600), dup_cand(r"b.wmv", 1920, 1080, None, 1200)];
        assert_eq!(pick_best_duplicate(&c), 1);
    }

    fn test_bins() -> Option<crate::paths::Binaries> {
        crate::paths::resolve_binaries(Path::new(env!("CARGO_MANIFEST_DIR"))).ok()
    }

    fn sample_file() -> PathBuf {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let legacy = repo.join("electron-legacy").join("TestInputFolder");
        let folder = if legacy.is_dir() { legacy } else { repo.join("testdata").join("TestInputFolder") };
        folder.join("Test file 1.mp4")
    }

    #[tokio::test]
    async fn same_duration_siblings_merge_into_higher_quality_source() {
        let bins = match test_bins() {
            Some(b) => b,
            None => return,
        };
        let f = fixture();
        let sample = sample_file();
        std::fs::copy(&sample, f.src.join("dup.mp4")).unwrap();
        std::fs::copy(&sample, f.src.join("dup.wmv")).unwrap();
        let job = job_from(&f.form, ModeKind::ScanAndConvert);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, Some(&bins.ffprobe)).await;
        assert_eq!(res.queue.len(), 1, "queue {:?}", res.queue);
        let item = &res.queue[0];
        // identical copies tie on quality -> lexicographically smallest path wins
        assert!(item.source.ends_with("dup.mp4"), "source: {}", item.source);
        assert!(item.destination.ends_with(r"dst\dup_av1.mkv"), "dest: {}", item.destination);
        assert_eq!(item.duplicate_sources.len(), 1);
        assert!(item.duplicate_sources[0].ends_with("dup.wmv"));
        assert_eq!(res.buckets.duplicates_merged.len(), 1);
        assert!(res.buckets.duplicates_merged[0].ends_with("dup.wmv"));
        assert_eq!(res.scanned_total, 2);
        assert_eq!(res.legacy_total_found, 2);
        assert_eq!(res.buckets.new_tasks, 1);
        assert_eq!(res.summary.duplicates_merged.videos, 1);
    }

    #[tokio::test]
    async fn different_duration_siblings_keep_ext_tagged_outputs() {
        let bins = match test_bins() {
            Some(b) => b,
            None => return,
        };
        let f = fixture();
        let sample = sample_file();
        std::fs::copy(&sample, f.src.join("diff.mp4")).unwrap();
        let out = std::process::Command::new(&bins.ffmpeg)
            .args(["-y", "-v", "error", "-i"])
            .arg(&sample)
            .args(["-t", "2", "-c", "copy"])
            .arg(f.src.join("diff.wmv"))
            .output()
            .unwrap();
        assert!(out.status.success(), "ffmpeg clip failed: {}", String::from_utf8_lossy(&out.stderr));
        let job = job_from(&f.form, ModeKind::ScanAndConvert);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, Some(&bins.ffprobe)).await;
        assert_eq!(res.queue.len(), 2, "queue {:?}", res.queue);
        assert!(res.buckets.duplicates_merged.is_empty());
        assert!(res.queue.iter().any(|q| q.destination.ends_with(r"dst\diff_mp4_av1.mkv")));
        assert!(res.queue.iter().any(|q| q.destination.ends_with(r"dst\diff_wmv_av1.mkv")));
        assert!(res.queue.iter().all(|q| q.duplicate_sources.is_empty()));
    }

    #[tokio::test]
    async fn same_duration_siblings_do_not_merge_without_destructive_option() {
        let bins = match test_bins() {
            Some(b) => b,
            None => return,
        };
        let f = fixture();
        let sample = sample_file();
        std::fs::copy(&sample, f.src.join("dup.mp4")).unwrap();
        std::fs::copy(&sample, f.src.join("dup.wmv")).unwrap();
        let mut form = f.form.clone();
        form.replace_original_file_if_converted_is_smaller_toggle = false;
        form.replace_original_file_always_toggle = false;
        form.delete_source_files_toggle = false;
        let job = job_from(&form, ModeKind::ScanAndConvert);
        let store = ManifestStore::load(&f.paths);
        let res = scan(&job, &store, &f.logger, Some(&bins.ffprobe)).await;
        assert_eq!(res.queue.len(), 2, "queue {:?}", res.queue);
        assert!(res.buckets.duplicates_merged.is_empty());
        assert!(res.queue.iter().any(|q| q.destination.ends_with(r"dst\dup_mp4_av1.mkv")));
        assert!(res.queue.iter().any(|q| q.destination.ends_with(r"dst\dup_wmv_av1.mkv")));
    }
}
