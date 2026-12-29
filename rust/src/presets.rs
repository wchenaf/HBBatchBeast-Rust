//! Bundled AV1 presets (NVENC hardware + SVT-AV1 CPU fallback) and default-preset resolution
//! for first-time users. Source resolution / frame rate are kept; only file size is reduced.

use crate::hbupdate;
use crate::logging::Logger;
use crate::paths::{Binaries, Paths};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const NVENC_PRESET_NAME: &str = "AV1";
pub const CPU_PRESET_NAME: &str = "AV1-CPU";
pub const NVENC_FILE: &str = "AV1.json";
pub const CPU_FILE: &str = "AV1-CPU.json";

const NVENC_PRESET_JSON: &str = include_str!("../presets/AV1.json");
const CPU_PRESET_JSON: &str = include_str!("../presets/AV1-CPU.json");

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DefaultPreset {
    pub command: String,
    /// "nvenc" | "cpu" | "unprobed"
    pub encoder: String,
    pub preset_path: String,
}

/// Write the bundled presets into `Config/` when missing. Existing files are never overwritten
/// (the owner's tuned `AV1.json` or a user's own edits stay intact).
pub fn ensure_bundled_presets(paths: &Paths) {
    let _ = std::fs::create_dir_all(&paths.config_dir);
    for (name, content) in [(NVENC_FILE, NVENC_PRESET_JSON), (CPU_FILE, CPU_PRESET_JSON)] {
        let target = paths.config_dir.join(name);
        if !target.exists() {
            let _ = std::fs::write(&target, content);
        }
    }
}

fn preset_command(path: &Path, preset_name: &str) -> String {
    format!("--preset-import-file \"{}\" -Z \"{}\"", path.display(), preset_name)
}

pub fn nvenc_preset_path(paths: &Paths) -> PathBuf {
    paths.config_dir.join(NVENC_FILE)
}

pub fn cpu_preset_path(paths: &Paths) -> PathBuf {
    paths.config_dir.join(CPU_FILE)
}

/// Default command for a new user: the bundled NVENC AV1 preset.
pub fn default_preset_command(paths: &Paths) -> String {
    preset_command(&nvenc_preset_path(paths), NVENC_PRESET_NAME)
}

/// Probe whether the NVENC AV1 preset actually encodes on this machine; fall back to the
/// bundled CPU SVT-AV1 preset otherwise. When binaries are unavailable the NVENC command is
/// returned unprobed (the frontend retries once the tools are installed).
pub fn resolve_default_preset(paths: &Paths, bins: Result<Binaries, String>, logger: &Logger) -> DefaultPreset {
    let nvenc_path = nvenc_preset_path(paths);
    let cpu_path = cpu_preset_path(paths);
    let nvenc_cmd = preset_command(&nvenc_path, NVENC_PRESET_NAME);
    let cpu_cmd = preset_command(&cpu_path, CPU_PRESET_NAME);
    let bins = match bins {
        Ok(b) => b,
        Err(_) => {
            return DefaultPreset {
                command: nvenc_cmd,
                encoder: "unprobed".into(),
                preset_path: nvenc_path.to_string_lossy().to_string(),
            };
        }
    };
    let workdir = hbupdate::make_workdir("hbbatchbeast-preset-probe");
    let probe = hbupdate::test_encode(&bins.handbrake, &bins.ffmpeg, &bins.ffprobe, &nvenc_cmd, ".mkv", &workdir);
    let _ = std::fs::remove_dir_all(&workdir);
    match probe {
        Ok(()) => {
            logger.console(&format!("AutoPreset nvenc: {}", NVENC_FILE));
            DefaultPreset {
                command: nvenc_cmd,
                encoder: "nvenc".into(),
                preset_path: nvenc_path.to_string_lossy().to_string(),
            }
        }
        Err(e) => {
            let first_line = e.lines().next().unwrap_or("");
            logger.console(&format!("AutoPreset cpu: NVENC AV1 unavailable ({}); using {}", first_line, CPU_FILE));
            DefaultPreset {
                command: cpu_cmd,
                encoder: "cpu".into(),
                preset_path: cpu_path.to_string_lossy().to_string(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn temp_paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        (dir, paths)
    }

    fn preset_entry(raw: &str) -> Value {
        let v: Value = serde_json::from_str(raw).unwrap();
        v["PresetList"][0].clone()
    }

    #[test]
    fn bundled_presets_parse_with_expected_encoders_and_names() {
        let nv = preset_entry(NVENC_PRESET_JSON);
        let cpu = preset_entry(CPU_PRESET_JSON);
        assert_eq!(nv["PresetName"], "AV1");
        assert_eq!(nv["VideoEncoder"], "nvenc_av1_10bit");
        assert_eq!(cpu["PresetName"], "AV1-CPU");
        assert_eq!(cpu["VideoEncoder"], "svt_av1_10bit");
        assert!(cpu["VideoPreset"].as_str().map(|s| !s.is_empty()).unwrap_or(false));
        // keep source resolution/frame rate and reduce size (CRF style quality)
        for p in [&nv, &cpu] {
            assert_eq!(p["VideoQualityType"], 2);
            assert_eq!(p["VideoFramerateMode"], "vfr");
            assert_eq!(p["PictureUseMaximumSize"], true);
            assert_eq!(p["PictureAllowUpscaling"], false);
            assert_eq!(p["AudioList"][0]["AudioEncoder"], "copy:aac");
            assert_eq!(p["VideoColorMatrixCodeOverride"], 3);
        }
    }

    #[test]
    fn presets_differ_only_in_name_and_encoder_fields() {
        let mut nv = preset_entry(NVENC_PRESET_JSON);
        let mut cpu = preset_entry(CPU_PRESET_JSON);
        for key in ["PresetName", "VideoEncoder", "VideoPreset"] {
            nv.as_object_mut().unwrap().remove(key);
            cpu.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(nv, cpu);
    }

    #[test]
    fn ensure_writes_missing_presets_and_never_overwrites() {
        let (_d, paths) = temp_paths();
        ensure_bundled_presets(&paths);
        assert!(paths.config_dir.join(NVENC_FILE).is_file());
        assert!(paths.config_dir.join(CPU_FILE).is_file());
        // existing user preset stays untouched
        let custom = "{\"mine\":true}";
        std::fs::write(paths.config_dir.join(NVENC_FILE), custom).unwrap();
        ensure_bundled_presets(&paths);
        assert_eq!(std::fs::read_to_string(paths.config_dir.join(NVENC_FILE)).unwrap(), custom);
    }

    #[test]
    fn default_command_points_at_config_dir_with_quotes() {
        let (_d, paths) = temp_paths();
        let cmd = default_preset_command(&paths);
        let expected_path = paths.config_dir.join(NVENC_FILE).to_string_lossy().to_string();
        assert_eq!(cmd, format!("--preset-import-file \"{}\" -Z \"AV1\"", expected_path));
    }

    #[test]
    fn resolve_without_binaries_is_unprobed_nvenc() {
        let (_d, paths) = temp_paths();
        let logger = Logger::new(paths.clone(), None);
        let res = resolve_default_preset(&paths, Err("missing".into()), &logger);
        assert_eq!(res.encoder, "unprobed");
        assert_eq!(res.command, default_preset_command(&paths));
    }
}
