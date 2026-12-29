# Third-party licenses

HBBatchBeast (Rust + Tauri v2 rewrite) is licensed under the **GNU General Public License v3.0**
(see [LICENSE](LICENSE)). It is based on the original
[HBBatchBeast](https://github.com/HaveAGitGat/HBBatchBeast) by HaveAGitGat (GPL-3.0).
This fork is not affiliated with or endorsed by the original author.

Release packages bundle the following helper programs:

| Component | Version | License | License text | Source |
|---|---|---|---|---|
| HandBrakeCLI.exe | HandBrake 1.12.0 (or current official release) | GPL-2.0 | [licenses/GPL-2.0.txt](licenses/GPL-2.0.txt), [licenses/HandBrake-LICENSE.txt](licenses/HandBrake-LICENSE.txt) | https://github.com/HandBrake/HandBrake (tag 1.12.0) |
| ffmpeg.exe | FFmpeg 8.1.2 / gyan.dev essentials (current release when downloaded) | GPL-3.0 (build configured with `--enable-gpl --enable-version3`) | [LICENSE](LICENSE), [licenses/FFmpeg-LICENSE.txt](licenses/FFmpeg-LICENSE.txt) | https://ffmpeg.org/download.html |
| ffprobe.exe | FFmpeg 8.1.2 / gyan.dev essentials (current release when downloaded) | GPL-3.0 | [LICENSE](LICENSE), [licenses/FFmpeg-LICENSE.txt](licenses/FFmpeg-LICENSE.txt) | https://ffmpeg.org/download.html |

The bundled helper programs are unmodified official/upstream binaries. Their source code is
available from the links above; the HandBrake CLI archive is used as published by the HandBrake
project, and FFmpeg binaries come from the gyan.dev release builds.

The Rust dependencies listed in `rust/Cargo.lock` (Tauri, tokio, serde, chrono, dirs, rfd,
opener, regex, windows-sys, etc.) are distributed under permissive licenses (MIT / Apache-2.0 /
BSD-style); their license texts are available in the respective crates on crates.io.

The application's own source code is licensed under GPL-3.0 (see [LICENSE](LICENSE)).
