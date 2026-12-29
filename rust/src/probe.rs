use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Single source of truth for a media file's probed characteristics.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MediaFacts {
    pub probe_ok: bool,
    pub codec_name: Option<String>,
    pub codec_tag_string: Option<String>,
    pub profile: Option<String>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub pix_fmt: Option<String>,
    pub bit_depth: u8,
    pub field_order: Option<String>,
    pub is_interlaced: bool,
    pub color_space: Option<String>,
    pub color_range: Option<String>,
    pub color_transfer: Option<String>,
    pub color_primaries: Option<String>,
    pub is_hdr: bool,
    pub fps: f64,
    pub duration_secs: Option<f64>,
    pub bit_rate_bps: Option<u64>,
    pub audio_codecs: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ProbeResult {
    pub facts: MediaFacts,
    pub raw: Value,
    /// `streams[0].nb_frames` as JS would stringify it (progress percentage base).
    pub frame_count_raw: Option<String>,
    /// `streams[0].duration` as JS would stringify it (repair length check).
    pub duration_raw: Option<String>,
}

/// Mimic JS string conversion of a JSON value for legacy property-filter matching.
pub fn js_to_string(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(js_to_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

fn as_f64(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn as_u64(v: Option<&Value>) -> Option<u64> {
    match v {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().map(|x| x.max(0.0) as u64)),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok().or_else(|| s.trim().parse::<f64>().ok().map(|x| x.max(0.0) as u64)),
        _ => None,
    }
}

fn as_str(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_rate(v: Option<&Value>) -> f64 {
    match as_str(v) {
        Some(s) => {
            if let Some((a, b)) = s.split_once('/') {
                let num: f64 = a.trim().parse().unwrap_or(0.0);
                let den: f64 = b.trim().parse().unwrap_or(0.0);
                if den > 0.0 {
                    num / den
                } else {
                    0.0
                }
            } else {
                s.trim().parse::<f64>().unwrap_or(0.0)
            }
        }
        None => 0.0,
    }
}

fn bit_depth_from(pix_fmt: Option<&str>, bits_per_raw_sample: Option<&Value>) -> u8 {
    if let Some(v) = as_u64(bits_per_raw_sample) {
        if v > 0 {
            return v.min(16) as u8;
        }
    }
    if let Some(p) = pix_fmt {
        // e.g. yuv420p10le, p010le, gbrp12le, yuv420p (8)
        let lower = p.to_ascii_lowercase();
        for n in [16u8, 14, 12, 10, 9] {
            if lower.contains(&format!("{}le", n)) || lower.contains(&format!("{}be", n)) {
                return n;
            }
        }
    }
    8
}

pub fn parse_ffprobe_json(raw: &Value) -> ProbeResult {
    let streams = raw.get("streams").and_then(|s| s.as_array());
    let mut facts = MediaFacts { probe_ok: true, bit_depth: 8, ..Default::default() };

    let format = raw.get("format");
    facts.duration_secs = as_f64(format.and_then(|f| f.get("duration")));
    facts.bit_rate_bps = as_u64(format.and_then(|f| f.get("bit_rate")));

    let frame_count_raw = streams
        .and_then(|s| s.get(0))
        .and_then(|s0| s0.get("nb_frames"))
        .filter(|v| !v.is_null())
        .map(js_to_string);
    let duration_raw = streams
        .and_then(|s| s.get(0))
        .and_then(|s0| s0.get("duration"))
        .filter(|v| !v.is_null())
        .map(js_to_string);

    if let Some(streams) = streams {
        let mut video: Option<&Value> = None;
        for s in streams {
            if s.get("codec_type").and_then(|v| v.as_str()) == Some("video") {
                let is_pic = s
                    .get("disposition")
                    .and_then(|d| d.get("attached_pic"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0)
                    == 1;
                if !is_pic {
                    video = Some(s);
                    break;
                }
            }
        }
        if video.is_none() {
            video = streams.iter().find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("video"));
        }

        for s in streams {
            if s.get("codec_type").and_then(|v| v.as_str()) == Some("audio") {
                if let Some(c) = as_str(s.get("codec_name")) {
                    facts.audio_codecs.push(c);
                }
            }
        }

        if let Some(v) = video {
            facts.codec_name = as_str(v.get("codec_name"));
            facts.codec_tag_string = as_str(v.get("codec_tag_string"));
            facts.profile = as_str(v.get("profile"));
            facts.width = as_u64(v.get("width"));
            facts.height = as_u64(v.get("height"));
            facts.pix_fmt = as_str(v.get("pix_fmt"));
            facts.bit_depth = bit_depth_from(facts.pix_fmt.as_deref(), v.get("bits_per_raw_sample"));
            facts.field_order = as_str(v.get("field_order"));
            facts.is_interlaced = matches!(
                facts.field_order.as_deref().unwrap_or("").to_ascii_lowercase().as_str(),
                "tt" | "bb" | "tb" | "bt"
            );
            facts.color_space = as_str(v.get("color_space"));
            facts.color_range = as_str(v.get("color_range"));
            facts.color_transfer = as_str(v.get("color_transfer"));
            facts.color_primaries = as_str(v.get("color_primaries"));
            facts.is_hdr = matches!(
                facts.color_transfer.as_deref().unwrap_or("").to_ascii_lowercase().as_str(),
                "smpte2084" | "arib-std-b67"
            );
            facts.fps = parse_rate(v.get("avg_frame_rate"));
            if let Some(d) = as_f64(v.get("duration")) {
                facts.duration_secs = Some(d);
            }
            if let Some(br) = as_u64(v.get("bit_rate")) {
                facts.bit_rate_bps = Some(br);
            }
        }
    }

    ProbeResult { facts, raw: raw.clone(), frame_count_raw, duration_raw }
}

fn failed_result() -> ProbeResult {
    ProbeResult { facts: MediaFacts { probe_ok: false, bit_depth: 8, ..Default::default() }, raw: Value::Null, frame_count_raw: None, duration_raw: None }
}

/// Synchronous ffprobe for blocking scan threads. Same args/parsing as `probe`, with a
/// 30s timeout; never fails (`probe_ok=false` on error/timeout).
pub fn probe_blocking(ffprobe: &Path, file: &Path) -> ProbeResult {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(ffprobe);
    cmd.args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "--"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => return failed_result(),
    };
    fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut r) = pipe {
                let _ = r.read_to_end(&mut buf);
            }
            buf
        })
    }
    let out_handle = drain(child.stdout.take());
    let err_handle = drain(child.stderr.take());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let _ = err_handle.join();
    let ok = matches!(status, Some(st) if st.success() || !stdout.is_empty());
    if !ok {
        return failed_result();
    }
    let text = String::from_utf8_lossy(&stdout);
    match serde_json::from_str::<Value>(&text) {
        Ok(v) => parse_ffprobe_json(&v),
        Err(_) => failed_result(),
    }
}

/// Run ffprobe on a file. Never fails: returns `probe_ok=false` on error/timeout.
pub async fn probe(ffprobe: &Path, file: &Path) -> ProbeResult {
    let mut cmd = tokio::process::Command::new(ffprobe);
    cmd.args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "--"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.kill_on_drop(true);

    let fut = async {
        let out = cmd.output().await.ok()?;
        if !out.status.success() && out.stdout.is_empty() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        serde_json::from_str::<Value>(&text).ok()
    };

    match tokio::time::timeout(std::time::Duration::from_secs(30), fut).await {
        Ok(Some(v)) => parse_ffprobe_json(&v),
        _ => failed_result(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn js_to_string_matches_js_semantics() {
        assert_eq!(js_to_string(&json!(null)), "null");
        assert_eq!(js_to_string(&json!(true)), "true");
        assert_eq!(js_to_string(&json!(1920)), "1920");
        assert_eq!(js_to_string(&json!("h264")), "h264");
        assert_eq!(js_to_string(&json!([1, "a", true])), "1,a,true");
        assert_eq!(js_to_string(&json!({"a": 1})), "[object Object]");
    }

    #[test]
    fn parse_gbr_interlaced_source() {
        let raw = json!({
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "h264", "codec_tag_string": "avc1",
                 "profile": "High", "width": 1920, "height": 1080, "pix_fmt": "yuv420p",
                 "field_order": "tt", "color_space": "gbr", "color_range": "tv",
                 "color_transfer": "bt709", "color_primaries": "bt709",
                 "avg_frame_rate": "30000/1001", "duration": "30.500000", "bit_rate": "2000000",
                 "nb_frames": "915"},
                {"index": 1, "codec_type": "audio", "codec_name": "aac"}
            ],
            "format": {"duration": "30.55", "bit_rate": "2100000"}
        });
        let r = parse_ffprobe_json(&raw);
        assert!(r.facts.probe_ok);
        assert_eq!(r.facts.codec_name.as_deref(), Some("h264"));
        assert_eq!(r.facts.width, Some(1920));
        assert_eq!(r.facts.bit_depth, 8);
        assert!(r.facts.is_interlaced);
        assert_eq!(r.facts.color_space.as_deref(), Some("gbr"));
        assert!(!r.facts.is_hdr);
        assert!((r.facts.fps - 29.97).abs() < 0.01);
        assert_eq!(r.facts.audio_codecs, vec!["aac".to_string()]);
        assert_eq!(r.frame_count_raw.as_deref(), Some("915"));
        assert_eq!(r.duration_raw.as_deref(), Some("30.500000"));
    }

    #[test]
    fn parse_progressive_10bit_hdr() {
        let raw = json!({
            "streams": [
                {"codec_type": "video", "codec_name": "hevc", "pix_fmt": "yuv420p10le",
                 "field_order": "progressive", "color_space": "bt2020nc",
                 "color_transfer": "smpte2084", "avg_frame_rate": "24000/1001"},
                {"disposition": {"attached_pic": 1}, "codec_type": "video", "codec_name": "mjpeg"}
            ],
            "format": {"duration": "120", "bit_rate": "8000000"}
        });
        let r = parse_ffprobe_json(&raw);
        assert_eq!(r.facts.codec_name.as_deref(), Some("hevc"));
        assert_eq!(r.facts.bit_depth, 10);
        assert!(!r.facts.is_interlaced);
        assert!(r.facts.is_hdr);
        assert_eq!(r.facts.duration_secs, Some(120.0));
    }

    #[test]
    fn parse_empty_streams_does_not_panic() {
        let r = parse_ffprobe_json(&json!({"streams": []}));
        assert!(r.facts.probe_ok);
        assert_eq!(r.facts.codec_name, None);
        assert!(!r.facts.is_interlaced);
        assert_eq!(r.facts.bit_depth, 8);
    }

    #[test]
    fn failed_probe_marks_not_ok() {
        let r = failed_result();
        assert!(!r.facts.probe_ok);
    }

    #[tokio::test]
    #[ignore]
    async fn probe_real_media_samples() {
        let ffprobe = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("bin").join("ffprobe.exe");
        let test_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("electron-legacy")
            .join("TestInputFolder")
            .join("Test file 1.mp4");
        let r = probe(&ffprobe, &test_file).await;
        assert!(r.facts.probe_ok);
        assert_eq!(r.facts.codec_name.as_deref(), Some("h264"));
        assert_eq!(r.facts.width, Some(560));

        let gbr = std::path::Path::new(r"D:\Videos\sample_gbr.mp4");
        if gbr.exists() {
            let rg = probe(&ffprobe, gbr).await;
            assert!(rg.facts.probe_ok);
            assert_eq!(rg.facts.color_space.as_deref(), Some("gbr"));
        }
    }
}
