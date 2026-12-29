# HBBatchBeast (Rust + Tauri v2 rewrite)

A Windows desktop GUI for batch-converting videos with **HandBrakeCLI** (and FFmpeg),
rewritten in Rust + Tauri v2 from the original
[HBBatchBeast](https://github.com/HaveAGitGat/HBBatchBeast) (by HaveAGitGat, GPL-3.0).

> **Inherited from:** this project is a fork / full rewrite of
> [HaveAGitGat/HBBatchBeast](https://github.com/HaveAGitGat/HBBatchBeast) (original Electron
> version v2.1.5, GPL-3.0, by HaveAGitGat). Unofficial fork — not affiliated with or endorsed
> by the original author.
>
> **Default use: AV1 transcoding to save disk space, built for film collectors.**
> Out of the box it re-encodes videos with AV1 while keeping their original resolution and
> frame rate, shrinking a library dramatically (typically ~60% smaller) with AAC audio
> passed through — designed for collectors managing large movie/video libraries.
>
> Licensed under GPL-3.0 — see [LICENSE](LICENSE) and [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).

---

## English

> **Deploying or configuring with an AI assistant?** [AI_GUIDE.md](AI_GUIDE.md) documents every configuration field, preset option, per-file rule and common customer-request recipes.

### Inherited from / default purpose

- **Inherited from:** [HaveAGitGat/HBBatchBeast](https://github.com/HaveAGitGat/HBBatchBeast)
  (GPL-3.0). Original author: HaveAGitGat. This repository is an unofficial Rust + Tauri v2
  rewrite; it keeps the same batch-conversion idea but is a separate codebase and not
  affiliated with the original author.
- **Default purpose: save disk space for film collectors.** New users get an AV1 preset by
  default: original resolution and frame rate, CQ 38, AAC passthrough, typically ~60% smaller
  files. No HandBrake knowledge required — pick two folders and press Start.

### What it does

- Scans source folders and builds a queue of videos that still need converting; several
  encoder workers run in parallel.
- Ships an **AV1 preset** that keeps the original resolution and frame rate and makes files
  much smaller (CQ 38, AAC audio passthrough). Uses NVIDIA NVENC AV1 when available and
  falls back to CPU SVT-AV1 automatically.
- Groups videos and conversion records by **parent folder name** (no special filename rules
  required).
- Keeps original files untouched by default; optionally replaces originals only when the
  converted file is smaller (with `_av1` suffix), after verifying the output.
- Also includes a thorough video health check (FFmpeg full decode), corrupt-file move/repair,
  skip/exclude/failed lists with retry, conversion history, logs, tray icon and English /
  Chinese UI.

### Quick start (no HandBrake experience needed)

1. Download the release zip and extract it to any folder (e.g. `D:\HBBatchBeast`).
2. Run **`hbbatchbeast.exe`**. On first launch:
   - the UI language follows your Windows display language (English or Chinese);
   - a **Quick start** wizard opens: choose a source folder (your videos) and an output
     folder, review the detected hardware (CPU threads, RAM, output drive free space, AV1
     encoder) and the recommended settings (parallel workers, NVDEC hardware decoding),
     check the default AV1 quality, and choose whether originals are kept (default) or
     replaced when the result is smaller.
3. Click **Start scanning & converting**. The results page shows progress, per-file and
   overall ETA, and an **Open folder** button for the output location.

The release zip bundles `HandBrakeCLI.exe`, `ffmpeg.exe` and `ffprobe.exe` next to the app.
If any helper tool is missing, the app offers **Download missing tools** (official HandBrake
GitHub release + gyan.dev FFmpeg build, SHA-256 verified).

### Output & data

- Converted files go to the output folder (or back into the source folder with `_av1` when
  replacing originals). Files already converted in the same parent folder are skipped.
- Configuration, presets and logs live in `Documents\HBBatchBeast`
  (`Config\Configuration.json`, `Config\AV1.json`, `Config\AV1-CPU.json`, `Logs\...`).

### Build from source

Requirements: Windows 10/11 x64, Rust stable (MSVC toolchain) and MSVC Build Tools.

```bash
cd rust
cargo test                              # unit + integration tests
cargo test -- --ignored                 # optional network / real-sample tests
cargo build --release                   # -> rust/target/release/hbbatchbeast.exe
```

Place `HandBrakeCLI.exe`, `ffmpeg.exe` and `ffprobe.exe` into `rust/bin/` (or next to the
exe / in `HBB_BIN_DIR`, see `paths::resolve_binaries`) for local runs.
`scripts/package-release.ps1` builds a ready-to-ship zip under `dist/`.

### Differences from the original Electron version

- Rust + Tauri v2 backend with a re-designed static UI (no Electron/Node).
- Windows only; default workflow is the bundled AV1 preset instead of HandBrake standard
  presets (standard presets are still available).
- Removed: remote monitoring web UI / API key, benchmark, email alerts, quick health scan,
  multi-config slots UI, version-check prompts.
- Video grouping and history use parent folder names (the original had no such concept).

### License

GPL-3.0. Bundled HandBrakeCLI (GPL-2.0), FFmpeg/FFprobe (GPL-3.0) and Rust crates are
described in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).

---

## 中文

> **用 AI 部署或调整配置？** 见 [AI_GUIDE.md](AI_GUIDE.md)：逐项说明全部配置字段、预设参数、逐文件规则与常见客户需求改法。

### 从哪继承 / 默认用途

- **从哪继承：** 继承自 [HaveAGitGat/HBBatchBeast](https://github.com/HaveAGitGat/HBBatchBeast)
  （原版 Electron v2.1.5，GPL-3.0，作者 HaveAGitGat）。本项目是 Rust + Tauri v2 独立重写版，
  非官方版本，与原版作者无关。
- **默认用途：AV1 转码，节省硬盘空间，服务影片收藏家。** 开箱即用的默认预设就是 AV1：
  保持原始分辨率和帧率，CQ 38、AAC 音轨直通，通常约减小 60% 体积；不需要懂 HandBrake，
  选两个文件夹点开始即可，专为管理大容量影片库的收藏家设计。

### 这是什么

用 Rust + Tauri v2 重写的 **HBBatchBeast**（原版由 HaveAGitGat 开发，GPL-3.0）：HandBrakeCLI /
FFmpeg 批量转换桌面工具。**非官方版本，与原版作者无关。**

- 扫描源文件夹，把需要转换的视频排入队列，多个编码进程并行处理。
- 内置 **AV1 预设**：保持原始分辨率和帧率、大幅减小体积（CQ 38、AAC 音轨直通）；
  有 NVIDIA 显卡时优先用 NVENC AV1，否则自动回退 CPU 的 SVT-AV1。
- 扫描统计与转换记录按视频的**上一级文件夹名**分组，不需要文件名里有任何特殊编号。
- 默认**不动原文件**；可选「仅当转换结果更小时替换原文件」（带 `_av1` 后缀），
  替换前会先校验输出。
- 另有彻底视频健康检查（FFmpeg 全解码）、损坏文件移动/修复、排除/失败清单与重试、
  转换历史、日志、托盘图标，以及中英双语界面。

### 三步上手（没用过 HandBrake 也能直接用）

1. 下载 release 压缩包，解压到任意文件夹（如 `D:\HBBatchBeast`）。
2. 双击 **`hbbatchbeast.exe`**。首次启动：
   - 界面语言跟随 Windows 显示语言（中文 / English）；
   - 自动弹出**快速开始**向导：选源文件夹和输出文件夹，查看检测到的本机配置（CPU 线程、
     内存、输出盘剩余空间、AV1 编码器）和推荐设置（并行任务数、NVDEC 硬件解码），查看默认
     AV1 画质，选择保留原文件（默认）或转换结果更小时替换原文件。
3. 点**开始扫描并转换**。结果页显示进度、单任务与整体剩余时间，顶部有**打开文件夹**按钮
   直达输出位置。

发布包已内置 `HandBrakeCLI.exe`、`ffmpeg.exe`、`ffprobe.exe`。若缺少任一工具，程序会提示
**自动下载缺失工具**（HandBrake 官方 GitHub release + gyan.dev FFmpeg 构建，SHA-256 校验）。

### 输出与数据

- 转换结果写入输出文件夹（替换原文件模式下写回源文件夹，带 `_av1` 后缀）；同一文件夹下
  已转换过的文件会被跳过。
- 配置、预设和日志在 `Documents\HBBatchBeast`（`Config\Configuration.json`、
  `Config\AV1.json`、`Config\AV1-CPU.json`、`Logs\...`）。

### 从源码构建

需要 Windows 10/11 x64、Rust stable（MSVC 工具链）和 MSVC Build Tools。

```bash
cd rust
cargo test                              # 单元/集成测试
cargo test -- --ignored                 # 可选：联网/真实样本测试
cargo build --release                   # 产物 rust/target/release/hbbatchbeast.exe
```

本地运行需把 `HandBrakeCLI.exe`、`ffmpeg.exe`、`ffprobe.exe` 放到 `rust/bin/`
（或 exe 同目录 / `HBB_BIN_DIR`）。`scripts/package-release.ps1` 可生成发布 zip（`dist/`）。

### 与原版 Electron 版的差异

- 后端改为 Rust + Tauri v2，界面完全重做（不再依赖 Electron/Node）。
- 仅支持 Windows；默认工作流是内置 AV1 预设（HandBrake 标准预设仍可在高级选项中选用）。
- 移除：远程监控网页 / API key、跑分、邮件告警、快速健康检查、多配置槽界面、版本检查提示。
- 分组与历史记录按上一级文件夹名（原版没有此概念）。

### 许可

GPL-3.0。随包的 HandBrakeCLI（GPL-2.0）、FFmpeg/FFprobe（GPL-3.0）以及 Rust 依赖见
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md)。

## Credits

Original HBBatchBeast by [HaveAGitGat](https://github.com/HaveAGitGat/HBBatchBeast) (GPL-3.0).
HandBrakeCLI is part of the [HandBrake](https://handbrake.fr/) project (GPL-2.0).
FFmpeg/FFprobe are part of the [FFmpeg](https://ffmpeg.org/) project (GPL-3.0 builds).
