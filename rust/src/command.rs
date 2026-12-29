use crate::probe::CREATE_NO_WINDOW;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl CommandSpec {
    /// Human readable legacy-style command string (for CommandList.txt / logs).
    /// The program path is always double-quoted, matching the legacy command strings.
    pub fn display(&self) -> String {
        let mut parts = vec![format!("\"{}\"", self.program.to_string_lossy().replace('"', "\\\""))];
        for a in &self.args {
            parts.push(quote(a));
        }
        parts.join(" ")
    }

    /// Build a tokio Command with stdout/stderr piped and no console window.
    pub fn to_command(&self) -> tokio::process::Command {
        let mut cmd = tokio::process::Command::new(&self.program);
        cmd.args(&self.args);
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.kill_on_drop(true);
        cmd
    }
}

/// Quote an argument for display: wrap in double quotes when it is empty or contains
/// whitespace or a double quote; internal quotes are escaped with a backslash.
pub fn quote(s: &str) -> String {
    let needs = s.is_empty() || s.chars().any(|c| c.is_whitespace() || c == '"');
    if needs {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

/// Shell-like tokenizer for preset command-line strings.
/// Whitespace splits tokens; double and single quotes group text; inside double quotes
/// `\"` and `\\` are unescaped; other backslashes are kept literally (Windows paths).
pub fn tokenize(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut in_double = false;
    let mut in_single = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if in_double {
            match c {
                '"' => in_double = false,
                '\\' => match chars.peek() {
                    Some('"') => {
                        cur.push('"');
                        chars.next();
                    }
                    Some('\\') => {
                        cur.push('\\');
                        chars.next();
                    }
                    _ => cur.push('\\'),
                },
                _ => cur.push(c),
            }
        } else if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                cur.push(c);
            }
        } else {
            match c {
                '"' => {
                    in_double = true;
                    in_token = true;
                }
                '\'' => {
                    in_single = true;
                    in_token = true;
                }
                c if c.is_whitespace() => {
                    if in_token {
                        out.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                }
                _ => {
                    cur.push(c);
                    in_token = true;
                }
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

fn p2s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// HandBrakeCLI: `-i <src> -o <dst> <preset tokens...> <auto args...>`.
pub fn handbrake(hb: &Path, src: &Path, dst: &Path, preset: &str, auto_args: &[String]) -> CommandSpec {
    let mut args = vec!["-i".to_string(), p2s(src), "-o".to_string(), p2s(dst)];
    args.extend(tokenize(preset));
    args.extend(auto_args.iter().cloned());
    CommandSpec { program: hb.to_path_buf(), args }
}

/// HandBrakeCLI with an explicit DVD/ISO title: `-i <src> -o <dst> -t <title> <preset...> <auto args...>`.
pub fn handbrake_title(hb: &Path, src: &Path, dst: &Path, preset: &str, auto_args: &[String], title: u32) -> CommandSpec {
    let mut args = vec!["-i".to_string(), p2s(src), "-o".to_string(), p2s(dst), "-t".to_string(), title.to_string()];
    args.extend(tokenize(preset));
    args.extend(auto_args.iter().cloned());
    CommandSpec { program: hb.to_path_buf(), args }
}

/// FFmpeg: `<pre> -i <src> <post> <dst>` where preset is split on the first comma.
pub fn ffmpeg(ff: &Path, src: &Path, dst: &Path, preset: &str) -> CommandSpec {
    let mut args = Vec::new();
    match preset.split_once(',') {
        Some((pre, post)) => {
            args.extend(tokenize(pre));
            args.push("-i".to_string());
            args.push(p2s(src));
            args.extend(tokenize(post));
            args.push(p2s(dst));
        }
        None => {
            args.extend(tokenize(preset));
            args.push("-i".to_string());
            args.push(p2s(src));
            args.push(p2s(dst));
        }
    }
    CommandSpec { program: ff.to_path_buf(), args }
}

/// Thorough health check: full decode with null output sink.
pub fn health_thorough(ff: &Path, src: &Path) -> CommandSpec {
    let args = vec![
        "-v".to_string(),
        "error".to_string(),
        "-i".to_string(),
        p2s(src),
        "-f".to_string(),
        "null".to_string(),
        "-".to_string(),
    ];
    CommandSpec { program: ff.to_path_buf(), args }
}

/// Repair attempt (legacy argument order): `-y -i <src> -c:v libx264 -crf <crf> -c:a aac ... <repaired>`.
pub fn repair(ff: &Path, src: &Path, repaired: &Path, crf: &str) -> CommandSpec {
    let args = vec![
        "-y".to_string(),
        "-i".to_string(),
        p2s(src),
        "-c:v".to_string(),
        "libx264".to_string(),
        "-crf".to_string(),
        crf.to_string(),
        "-c:a".to_string(),
        "aac".to_string(),
        "-q:a".to_string(),
        "100".to_string(),
        "-strict".to_string(),
        "-2".to_string(),
        "-movflags".to_string(),
        "faststart".to_string(),
        "-level".to_string(),
        "41".to_string(),
        p2s(repaired),
    ];
    CommandSpec { program: ff.to_path_buf(), args }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_plain() {
        assert_eq!(tokenize("--preset-import-file AV1.json -Z AV1"), vec!["--preset-import-file", "AV1.json", "-Z", "AV1"]);
    }

    #[test]
    fn tokenize_quoted_with_spaces_and_backslashes() {
        let t = tokenize(r#"--preset-import-file "C:\a b\AV1.json" -Z "AV1""#);
        assert_eq!(t, vec!["--preset-import-file", r"C:\a b\AV1.json", "-Z", "AV1"]);
    }

    #[test]
    fn tokenize_escaped_quote_and_empty_quotes() {
        assert_eq!(tokenize(r#"a "x\"y" b"#), vec!["a", "x\"y", "b"]);
        assert_eq!(tokenize(r#"a "" b"#), vec!["a", "", "b"]);
    }

    #[test]
    fn tokenize_single_quotes_and_unclosed() {
        assert_eq!(tokenize("a 'b c' d"), vec!["a", "b c", "d"]);
        assert_eq!(tokenize("a \"unclosed"), vec!["a", "unclosed"]);
    }

    #[test]
    fn handbrake_title_adds_title_arg() {
        let spec = handbrake_title(
            Path::new(r"C:\bin\HandBrakeCLI.exe"),
            Path::new(r"G:\in\x.iso"),
            Path::new(r"C:\out\x_av1.mkv"),
            "-Z AV1",
            &["--decomb".to_string()],
            4,
        );
        assert_eq!(
            spec.args,
            vec!["-i", r"G:\in\x.iso", "-o", r"C:\out\x_av1.mkv", "-t", "4", "-Z", "AV1", "--decomb"]
        );
    }

    #[test]
    fn handbrake_command_order_and_auto_args() {
        let spec = handbrake(
            Path::new(r"C:\bin\HandBrakeCLI.exe"),
            Path::new(r"G:\in\x.mp4"),
            Path::new(r"C:\out\x_av1.mkv"),
            r#"--preset-import-file "C:\a b\AV1.json" -Z "AV1""#,
            &["--enable-hw-decoding".to_string(), "nvdec".to_string()],
        );
        assert_eq!(spec.program, PathBuf::from(r"C:\bin\HandBrakeCLI.exe"));
        assert_eq!(
            spec.args,
            vec![
                "-i", r"G:\in\x.mp4", "-o", r"C:\out\x_av1.mkv",
                "--preset-import-file", r"C:\a b\AV1.json", "-Z", "AV1",
                "--enable-hw-decoding", "nvdec"
            ]
        );
        let disp = spec.display();
        assert!(disp.contains(r#""C:\bin\HandBrakeCLI.exe""#));
        assert!(disp.contains(r#"-i G:\in\x.mp4 -o C:\out\x_av1.mkv"#));
        assert!(disp.contains(r#"--preset-import-file "C:\a b\AV1.json""#));
    }

    #[test]
    fn ffmpeg_command_splits_preset_on_first_comma() {
        let spec = ffmpeg(
            Path::new("ffmpeg.exe"),
            Path::new(r"C:\in\a.mp4"),
            Path::new(r"C:\out\a.mkv"),
            "-v error, -f null",
        );
        assert_eq!(spec.args, vec!["-v", "error", "-i", r"C:\in\a.mp4", "-f", "null", r"C:\out\a.mkv"]);
    }

    #[test]
    fn ffmpeg_command_without_comma() {
        let spec = ffmpeg(Path::new("ffmpeg.exe"), Path::new("s"), Path::new("d"), "-y");
        assert_eq!(spec.args, vec!["-y", "-i", "s", "d"]);
    }

    #[test]
    fn health_thorough_args() {
        let spec = health_thorough(Path::new("ffmpeg.exe"), Path::new(r"C:\a.mp4"));
        assert_eq!(spec.args, vec!["-v", "error", "-i", r"C:\a.mp4", "-f", "null", "-"]);
    }

    #[test]
    fn repair_args_match_legacy_order() {
        let spec = repair(Path::new("ffmpeg.exe"), Path::new(r"C:\a.mp4"), Path::new(r"C:\a_repaired_file.mp4"), "23");
        assert_eq!(
            spec.args,
            vec![
                "-y", "-i", r"C:\a.mp4", "-c:v", "libx264", "-crf", "23", "-c:a", "aac", "-q:a", "100",
                "-strict", "-2", "-movflags", "faststart", "-level", "41", r"C:\a_repaired_file.mp4"
            ]
        );
    }
}
