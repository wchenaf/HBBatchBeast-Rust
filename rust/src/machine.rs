//! Machine capability detection and recommended settings for the first-run wizard.

use serde::Serialize;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MachineInfo {
    pub cpu_threads: usize,
    pub ram_total_mb: u64,
    pub ram_available_mb: u64,
    /// "nvenc" | "cpu" | "unprobed"
    pub encoder: String,
    pub disk_free_gb: Option<f64>,
    pub disk_total_gb: Option<f64>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    pub machine: MachineInfo,
    pub workers: usize,
    pub auto_hw_decoding: bool,
}

pub fn cpu_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(64)
}

/// (total MB, available MB); (0, 0) when unavailable.
#[cfg(windows)]
pub fn memory_status() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut st: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut st) } != 0 {
        (st.ullTotalPhys / (1024 * 1024), st.ullAvailPhys / (1024 * 1024))
    } else {
        (0, 0)
    }
}

#[cfg(not(windows))]
pub fn memory_status() -> (u64, u64) {
    (0, 0)
}

/// (free GB, total GB) of the volume containing `path` (walks up to an existing ancestor).
#[cfg(windows)]
pub fn disk_free_space(path: &str) -> Option<(f64, f64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut probe = PathBuf::from(trimmed);
    while !probe.exists() {
        if !probe.pop() {
            return None;
        }
    }
    let wide: Vec<u16> = probe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) };
    if ok == 0 {
        return None;
    }
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    Some((free as f64 / GB, total as f64 / GB))
}

#[cfg(not(windows))]
pub fn disk_free_space(_path: &str) -> Option<(f64, f64)> {
    None
}

/// Recommended parallel worker count:
/// - NVENC AV1: half the CPU threads (2..=8) — hardware encoding runs alongside CPU decode.
/// - CPU SVT-AV1: 1 — the encoder already saturates all cores.
/// - unknown/unprobed: conservative 2.
/// Low-memory machines (< 8 GB RAM total) are capped at 2.
pub fn recommend_workers(cpu_threads: usize, ram_total_mb: u64, encoder: &str) -> usize {
    let threads = cpu_threads.max(1);
    let base = match encoder {
        "nvenc" => ((threads + 1) / 2).clamp(2, 8),
        "cpu" => 1,
        _ => 2,
    };
    if ram_total_mb > 0 && ram_total_mb < 8192 {
        base.min(2)
    } else {
        base
    }
}

/// NVDEC hardware decoding is only recommended when an NVIDIA encoder was detected.
pub fn recommend_auto_hw_decoding(encoder: &str) -> bool {
    encoder == "nvenc"
}

pub fn build_recommendation(encoder: &str, output_dir: Option<&str>) -> Recommendation {
    let threads = cpu_threads();
    let (ram_total, ram_avail) = memory_status();
    let disk = output_dir.filter(|s| !s.trim().is_empty()).and_then(disk_free_space);
    Recommendation {
        machine: MachineInfo {
            cpu_threads: threads,
            ram_total_mb: ram_total,
            ram_available_mb: ram_avail,
            encoder: encoder.to_string(),
            disk_free_gb: disk.map(|d| d.0),
            disk_total_gb: disk.map(|d| d.1),
        },
        workers: recommend_workers(threads, ram_total, encoder),
        auto_hw_decoding: recommend_auto_hw_decoding(encoder),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workers_follow_encoder_and_threads() {
        assert_eq!(recommend_workers(4, 16384, "nvenc"), 2);
        assert_eq!(recommend_workers(8, 16384, "nvenc"), 4);
        assert_eq!(recommend_workers(16, 16384, "nvenc"), 8);
        assert_eq!(recommend_workers(32, 32768, "nvenc"), 8);
        assert_eq!(recommend_workers(16, 16384, "cpu"), 1);
        assert_eq!(recommend_workers(16, 16384, "unprobed"), 2);
        // low memory caps workers
        assert_eq!(recommend_workers(16, 4096, "nvenc"), 2);
    }

    #[test]
    fn hw_decoding_only_with_nvidia() {
        assert!(recommend_auto_hw_decoding("nvenc"));
        assert!(!recommend_auto_hw_decoding("cpu"));
        assert!(!recommend_auto_hw_decoding("unprobed"));
    }

    #[test]
    fn detection_returns_sane_values() {
        let rec = build_recommendation("nvenc", None);
        assert!(rec.machine.cpu_threads >= 1);
        assert!(rec.machine.encoder == "nvenc");
        assert!(rec.workers >= 2 && rec.workers <= 8);
        assert!(rec.machine.disk_free_gb.is_none());
    }

    #[test]
    fn disk_free_space_for_temp_dir() {
        let dir = tempfile::tempdir().unwrap();
        let (free, total) = disk_free_space(&dir.path().to_string_lossy()).unwrap();
        assert!(total > 0.0 && free >= 0.0 && free <= total);
        assert!(disk_free_space("").is_none());
    }
}
