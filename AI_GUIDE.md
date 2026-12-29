# AI Configuration & Deployment Guide / AI 配置与部署指南

This guide is for an AI assistant that deploys HBBatchBeast (Rust + Tauri v2 rewrite) for a
user and then adjusts its configuration to the customer's requirements. It describes every
configuration file, the exact JSON paths, preset format, per-file auto rules, safety rules
and common "customer asks for X → change Y" recipes.

> Keep this file and `README.md` in sync with the source. Source of truth for behavior:
> `rust/src/config.rs` (FormState ↔ JSON), `rust/src/validate.rs` (validation rules),
> `rust/src/autoparams.rs` (per-file rules), `rust/src/queue.rs` (scanning), `rust/presets/*.json`.

---

## 1. Deployment quick map (English)

| Step | Where / command |
|---|---|
| Build | `cd rust && cargo build --release` → `rust/target/release/hbbatchbeast.exe` |
| Ship zip | `powershell -File scripts/package-release.ps1` → `dist/HBBatchBeast-<ver>-win-x64.zip` (exe + HandBrakeCLI.exe + ffmpeg.exe + ffprobe.exe + licenses + README) |
| Helper binaries | `rust/bin/` for dev; next to the exe (or exe_dir\bin, or `HBB_BIN_DIR` env) for deployed app |
| Data directory | `%USERPROFILE%\Documents\HBBatchBeast` (always `USERPROFILE\Documents`, not OneDrive-redirected Known Folder); override with `HBB_DATA_DIR=<dir>` (tests/portable setups) |
| Config file | `<data>\Config\Configuration.json` (single-line JSON; 10 config slots, UI uses slot `selected_config`, default 0) |
| Presets | `<data>\Config\AV1.json` (NVENC) and `<data>\Config\AV1-CPU.json` (SVT-AV1 CPU fallback); written from bundled copies on first start, never overwritten |
| Logs | `<data>\Logs\MasterLog.txt`, `CommandList.txt`, `fileConversionLog.txt`, `ErrorLog.txt`, `Scans.txt`, `healthyFileList.txt`, `originalFileReplacedList.txt`, `skippedFileList.txt`, `failedFiles.json`, `conversionHistory.jsonl` |
| First run | `Configuration.json` missing → `first_run=true`, UI opens 3-step Quick start wizard, language follows Windows UI language (Chinese variants → `zh-CN`, others → `en`) |
| UI language | `Configuration.json` top-level `lang`: `"zh-CN"` or `"en"` |

### How to change the configuration safely (for an AI agent)

1. **Close HBBatchBeast** before hand-editing `Configuration.json`/preset JSON (the app reads
   config at startup and saves the form back on every scan/save action, which would overwrite
   your edits).
2. Back up: copy `Config\Configuration.json` and presets to `Config\backup-YYYYMMDD\`.
3. Edit JSON (multi-line JSON is accepted on read; the app re-saves as single line).
   Keep the 10-slot `configs` array; edit the active slot `configs[selected_config]`.
   Booleans are `0`/`1` numbers; numeric fields are **strings** (legacy format).
4. Validate JSON: `python -c "import json,io;json.load(io.open(r'...Configuration.json',encoding='utf-8'))"`.
5. Start the app, trigger a scan, and verify `Logs\CommandList.txt` (actual encoder commands)
   and `Logs\MasterLog.txt` (events, `AutoParams`, errors).
6. For uninstalling/rollback: just restore the backup files.

---

## 2. `Configuration.json` reference (English)

Top level: `{"lang":"zh-CN","selected_config":0,"configs":[10 slots],"version_message":"...","api_key":"..."}`
`version_message` / `api_key` / `tab_remote` are legacy-preserved and ignored by the UI.
Each slot has `tab_health`, `tab_batch` (with `path`, `advanced`), `tab_remote`, `tab_system`.

### Slot: `tab_batch` (conversion settings)

| JSON path (inside slot) | Format | Meaning / notes |
|---|---|---|
| `tab_batch.path.source_path` | string, one folder per line | Source folders. Must exist. |
| `tab_batch.path.destination_path` | string, one per line | Output folders, paired by line order with `source_path`. Must NOT be inside its source folder. |
| `tab_batch.path.temp_toggle` | 0/1 | Write into temp folders first, then move to final destination. |
| `tab_batch.path.temp_destination_path` | string, one per line | Temp folders (one per source). |
| `tab_batch.HandBrake_toggle` | 0/1 | Encoder = HandBrakeCLI (default mode). |
| `tab_batch.FFmpeg_toggle` | 0/1 | Encoder = FFmpeg (mutually exclusive with HandBrake; UI forces custom preset). |
| `tab_batch.custom_preset_toggle` | 0/1 | 1 = use `custom_preset_string`; 0 = use `preset` (HandBrake standard preset index). Default new users: 1. |
| `tab_batch.preset` | string index | Standard HandBrake preset index (UI dropdown), only when `custom_preset_toggle=0`. |
| `tab_batch.custom_preset_string` | string, one line per source | HandBrake preset args or FFmpeg args, e.g. `--preset-import-file "C:\Users\me\Documents\HBBatchBeast\Config\AV1.json" -Z "AV1"`. HandBrake: `-i src -o dst <tokens...> <auto args>`; FFmpeg: `<tokens before first comma> -i src <tokens after first comma> dst`. |
| `tab_batch.container` | string with dot, e.g. `".mkv"` | Output extension used for scan/dedup; must contain `.`. |
| `tab_batch.periodic_scanning_toggle` / `daily_scanning_toggle` | 0/1 | Auto-rescan after interval / daily window. |
| `tab_batch.advanced.periodic_scan_interval` | string seconds (≥5) | Periodic rescan interval. |
| `tab_batch.advanced.daily_run_time` / `daily_run_time_end` | `"HH:MM"` | Daily window; supports cross-midnight. Pauses outside, continues inside. |
| `tab_batch.advanced.file_name_suffix_toggle` + `file_name_suffix` | 0/1 + string | Output suffix before extension, e.g. `_av1`. **Required in practice when replacing originals** (avoids overwriting the source file name). New-user wizard enables it automatically for replace mode. |
| `tab_batch.advanced.included_file_types` | comma string | Extensions scanned, case-insensitive. Default `mp4,mkv,mov,m4v,mpg,mpeg,avi,flv,webm,wmv,vob,evo,mts,m2ts,ts,iso,`. `srt` is auto-added when `copy_srt_files_toggle=1`. |
| `tab_batch.advanced.min_file_size_filter_toggle` + `min_file_size_filter` | 0/1 + string MB | Skip files smaller than N MB (1 MB = 1,000,000 bytes). |
| `tab_batch.advanced.max_file_size_filter_toggle` + `max_file_size_filter` | 0/1 + string MB | Skip files larger than N MB. |
| `tab_batch.advanced.title_word_filter` | comma string | If the filename stem contains any term: copy (if `copy_filtered_files_toggle=1`) else skip. |
| `tab_batch.advanced.included_property_filter` / `excluded_property_filter` | comma string | ffprobe stream properties, syntax `key: 'value'`, e.g. `codec_name: 'h264'`. |
| `tab_batch.advanced.*_property_filter_any_toggle` / `_all_toggle` | 0/1 | Any/all matching for include/exclude filters. |
| `tab_batch.advanced.copy_filtered_files_toggle` | 0/1 | Copy title-filtered files instead of skipping. |
| `tab_batch.advanced.copy_srt_files_toggle` | 0/1 | Copy `.srt` files found next to videos. |
| `tab_batch.advanced.delete_source_files_toggle` | 0/1 | **Destructive** — delete source after a verified successful conversion (not Recycle Bin). |
| `tab_batch.advanced.replace_original_file_if_converted_is_smaller_toggle` | 0/1 | Replace source file only when output is smaller; source is deleted and converted file moved back into source folder (with suffix). Output verified before replace. |
| `tab_batch.advanced.replace_original_file_always_toggle` | 0/1 | Replace source regardless of size (still verified). |
| `tab_batch.advanced.auto_create_folders_toggle` | 0/1, default 1 | Create missing destination roots and mirror source subfolders. |
| `tab_batch.advanced.custom_bat_path` | string | `.bat`/`.cmd` run after each successful conversion (`cmd /C "<path>"`). |
| `tab_batch.advanced.low_process_priority_toggle` | 0/1 | Lower encoder process priority. |
| `tab_batch.advanced.remove_filename_apostrophes` | 0/1 | Rename source files replacing `'` with space during scan. |
| `tab_batch.advanced.reverse_file_queue` | 0/1 | Reverse processing order. |
| `tab_batch.advanced.auto_hw_decoding_toggle` | 0/1, default 1 | Per-file rule: add `--enable-hw-decoding nvdec` for compatible codecs (skipped for RGB `color_space=gbr` or unknown codecs). **Turn off on non-NVIDIA machines** (recommendation does this). |
| `tab_batch.advanced.auto_deinterlace_toggle` | 0/1, default 1 | Per-file rule: add `--decomb --comb-detect` only when ffprobe reports interlaced field order. |

### Slot: `tab_health` (video health check)

| JSON path | Format | Meaning |
|---|---|---|
| `tab_health.path.corrupt_destination_path` | string | Where corrupt files are moved when moving is enabled. |
| `tab_health.move_corrupt_files_toggle` | 0/1 | Move corrupt files to the folder above. |
| `tab_health.thorough_health_check_repair_toggle` | 0/1 | Attempt repair (FFmpeg libx264 re-encode; kept only if duration matches; `*_repaired_file.ext`). |
| `tab_health.crf_repair_value` | string, default `"23"` | Repair CRF. |

Health check uses FFmpeg full decode (`-v error -f null`), reuses `worker_instance_number`,
`save_worker_logs_toggle`, `auto_deinterlace_toggle`, scheduling and `source_path`;
healthy files are cached in `Logs\healthyFileList.txt`.

### Slot: `tab_system`

| JSON path | Format | Meaning |
|---|---|---|
| `tab_system.worker_instance_number` | string int | Parallel encoder workers (default 4). Recommended: NVENC ≈ half CPU threads (clamp 2..8); CPU SVT-AV1 = 1. |
| `tab_system.max_queue_view_size` | string int | Hide queue table when it exceeds this (default 1000). |
| `tab_system.run_on_program_startup_toggle` | 0/1 | Auto start Scan & convert on launch (only when config existed). |
| `tab_system.save_worker_logs_toggle` | 0/1 | Write worker stdout/stderr logs (`WorkerNConsoleOutput(.Error).txt`) and detailed ErrorLog. |
| `tab_system.auto_check_handbrake_updates_toggle` | 0/1 | Check official HandBrake GitHub release at startup (notify only). |

---

## 3. Presets (`Config/AV1.json` and `Config/AV1-CPU.json`) (English)

HandBrake preset JSON: `{"PresetList":[{ ... }], "VersionMajor": 72, "VersionMinor": 0, "VersionMicro": 0}`.
The `-Z "<PresetName>"` in `custom_preset_string` must match `PresetList[0].PresetName`.

Key fields (bundled defaults — tuned for saving disk space for film collectors):

| Field | Value | Meaning / how to adjust |
|---|---|---|
| `PresetName` | `"AV1"` / `"AV1-CPU"` | Must match `-Z` name. Use a different file + name for a second preset (e.g. `AV1-HQ.json`, `PresetName: "AV1-HQ"`). |
| `FileFormat` | `"av_mkv"` | Output format inside HandBrake. Keep consistent with `container=".mkv"`. |
| `VideoEncoder` | `"nvenc_av1_10bit"` (AV1.json) / `"svt_av1_10bit"` (AV1-CPU.json) | NVIDIA AV1 hardware vs CPU SVT-AV1 10-bit. For 8-bit remove `_10bit`. |
| `VideoQualityType` + `VideoQualitySlider` | `2` + `38.0` | Constant quality (CQ/CRF). **Lower = better quality & larger file; higher = smaller.** Typical recipes: 36 higher quality, 38 default (~-60%), 40 smaller, 42 very small. |
| `VideoPreset` | `"medium"` (NVENC) / `"8"` (SVT-AV1) | Speed/efficiency tradeoff. SVT-AV1 accepts `0`..`10` (lower slower/better). NVENC `medium` is the tuned default (keep `medium`; `slowest` barely helps). |
| `VideoTune` | `""` | Leave empty (`uhq` raises quality ~+1 VMAF for +20% size and ~1.7× time; rejected by owner). |
| `VideoFramerateMode` | `"vfr"` | Keep source frame rate (same as source). |
| `PictureWidth` / `PictureHeight` + `PictureUseMaximumSize` + `PictureAllowUpscaling` | `3840`/`2160` + `true` + `false` | Do not downscale; keep original resolution (no upscaling). To cap resolution (e.g. 1080p), set `PictureWidth: 1920`, `PictureHeight: 1080`. |
| `PictureCropMode` | `0` | Auto-crop black bars (tuned to keep). `2` = none. |
| `AudioList[0]` | `AudioEncoder: "copy:aac"`, `AudioBitrate: 160`, `AudioMixdown: "stereo"` | Pass AAC through; other codecs fall back to `AudioEncoderFallback: "av_aac"` 160 kb/s. |
| `VideoColorMatrixCodeOverride` | `3` | BT.709 override — fixes `color_space=gbr` sources failing NVENC AV1. |
| `PictureDeinterlaceFilter`, `PictureCombDetectPreset`, `PictureDeinterlacePreset` | `"off"` | Decomb is handled per-file by `auto_deinterlace_toggle` (`--decomb --comb-detect`) for interlaced sources only. |

How to switch what the app uses: edit `tab_batch.custom_preset_string` to point at your preset
file and `-Z "<PresetName>"`, e.g. `--preset-import-file "D:\Presets\AV1-HQ.json" -Z "AV1-HQ"`.
For HandBrake built-in presets, set `custom_preset_toggle=0` and `preset` to the dropdown index
(or simply use custom mode with a standard name: `-Z "H.265 MKV 1080p30"`).
FFmpeg mode: `handbrake` off/`FFmpeg_toggle=1` and `custom_preset_string` like
`-y, -c:v libx265 -crf 28 -c:a copy -f matroska` (part before first comma = pre-input args,
after = post-input args; no `-i`/output in the string).

---

## 4. Scan/dedup rules the AI must know (English)

- Grouping and history are by **immediate parent folder name** (case-insensitive). Videos
  directly inside a source root are "unfoldered". No filename code/番号 extraction exists.
- A scanned video is treated as already converted if: it is in `originalFileReplacedList.txt`
  and replace mode is on; or history matches (exact output path → output name + size →
  folder name + size, the latter two only for `original_replaced`/`backfilled` outputs); or
  its name ends with `_av1` (permanent fallback); or the computed destination file exists.
- Failed files (`Logs\failedFiles.json`) and excluded files (`Logs\skippedFileList.txt`) are
  skipped on later scans; retry/exclude management lives on the Logs & tools page.
- A failed encode or a non-smaller result with replace-original marks the source with `_av1x`
  (scan bucket `av1xMarked`); retry removes the suffix. Originals are never deleted unless
  `delete_source_files_toggle` or replace mode is enabled, and replace/delete only happens
  after `verify_generated_output` passes (ffprobe duration match ±max(2s,2%) + ffmpeg decode
  sampling head/middle/tail 5s).
- Same-stem siblings (e.g. `x.mp4` + `x.wmv`): with replace/delete enabled and durations equal
  (≤2s) only the highest-quality source (resolution→bitrate→size) is encoded and the others
  are deleted after a successful replace; otherwise outputs get the source extension tag
  (`x_mp4_av1.mkv`).
- ISO/DVD: all valid titles (≥10s with audio) are encoded per `-t N` and merged with
  `ffmpeg concat -c copy`.
- During the encoding loop: cancellation is `/PID /T /F`; 180s without progress auto-cancels;
  partial outputs are cleaned on stop/cancel or at next scan.

---

## 5. Customer-requirement recipes (English)

| Customer asks | Change |
|---|---|
| "Smaller files, I have lots of disk pressure" | Edit preset `VideoQualitySlider` 38 → 40 (or 42); keep resolution. Check `queuedBytes` in scan summary for expected total. |
| "Higher quality, size is fine" | `VideoQualitySlider` → 36 (or 34). |
| "Cap output to 1080p / 720p" | In preset: `PictureWidth/Height` → 1920/1080 (or 1280/720), keep `PictureUseMaximumSize=true`, `PictureAllowUpscaling=false`. |
| "Use CPU only / no NVIDIA GPU" | Use `AV1-CPU.json` (`svt_av1_10bit`) in `custom_preset_string`; set `worker_instance_number` to `1` or `2`; set `auto_hw_decoding_toggle=0`. |
| "Replace originals automatically" | `replace_original_file_if_converted_is_smaller_toggle=1` (or `..._always_toggle=1`), `file_name_suffix_toggle=1`, `file_name_suffix="_av1"`. Recommend keeping a backup of the library first — replacement deletes sources. |
| "Output to a different drive, keep originals" | Fill `destination_path` with a folder on the other drive (not inside `source_path`), leave replace/delete toggles 0. |
| "Only convert certain extensions/sizes" | `included_file_types`, `min/max_file_size_filter_*`. |
| "Skip/copy files with a word in the name" | `title_word_filter` (+ `copy_filtered_files_toggle`). |
| "Only H.264 sources" / "exclude HEVC" | `included_property_filter: "codec_name: 'h264'"` / `excluded_property_filter: "codec_name: 'hevc'"` (with any/all toggles). |
| "Run overnight only" | `daily_scanning_toggle=1`, `daily_run_time="23:00"`, `daily_run_time_end="07:00"` (cross-midnight supported). |
| "Watch a download folder" | `periodic_scanning_toggle=1`, `periodic_scan_interval="300"` (≥5). |
| "Nothing on desktop lag" | `low_process_priority_toggle=1`, lower `worker_instance_number`. |
| "English UI" / "中文界面" | Top-level `"lang":"en"` / `"zh-CN"` (or the top-right dropdown; also rebuilds tray menu). |
| "Multiple libraries with different settings" | Put each source/dest pair on its own line in the paired fields; or create a second slot in `configs[]` and change `selected_config` (UI only shows the selected slot, keep it simple: one slot is safest). |

---

## 6. Verification & troubleshooting (English)

- `Logs\MasterLog.txt`: main event stream. Look for `First run: default configuration`,
  `AutoPreset nvenc|cpu`, `AutoParams <file>: ...`, `Merged duplicate sources:`, `Tools download`,
  error lines.
- `Logs\CommandList.txt`: the exact `HandBrakeCLI.exe`/`ffmpeg.exe` commands actually run.
  Verify preset path, `-Z` name, output path and auto args here after changing config.
- `Logs\fileConversionLog.txt` (one line per file), `Logs\ErrorLog.txt` (health errors),
  `Logs\failedFiles.json` (failed archive with `reason`/`error`), `Logs\conversionHistory.jsonl`
  (one JSON record per conversion/backfill with `folder`, `original_path`, `output_path`,
  sizes, fingerprints, `reason`/`error`).
- Common problems:
  - `Binaries error: ... missing HandBrakeCLI.exe ...` → helper tools not next to exe; use the
    in-app download dialog / Logs & tools → Helper tools, or set `HBB_BIN_DIR`.
  - `AV1 encode fails` → check `VideoEncoder` support (`nvenc_av1_10bit` needs NVIDIA RTX 40/50);
    switch to `AV1-CPU.json` / `svt_av1_10bit`.
  - Output not produced / failed → source gets `_av1x`; inspect `failedFiles.json`, fix, then
    Retry in Logs & tools.
  - Configuration corrupted → app backs up to `Config\Configuration.corrupt.bak` and starts with
    defaults + alert message.
- Automated checks for development: `cd rust && cargo test` (unit + integration, needs helper
  binaries in `rust/bin` or `HBB_BIN_DIR`); `node --check rust/frontend/app.js`.

---

## 7. 中文版（AI 配置与部署指南）

### 7.1 部署速查

| 步骤 | 位置 / 命令 |
|---|---|
| 构建 | `cd rust && cargo build --release` → `rust/target/release/hbbatchbeast.exe` |
| 打发布包 | `powershell -File scripts/package-release.ps1` → `dist/HBBatchBeast-<ver>-win-x64.zip`（exe + HandBrakeCLI + ffmpeg + ffprobe + 许可 + README） |
| 辅助工具 | 开发时放 `rust/bin/`；部署版放 exe 同目录（或 exe 同目录 `bin\`，或环境变量 `HBB_BIN_DIR`） |
| 数据目录 | `%USERPROFILE%\Documents\HBBatchBeast`（固定用 `USERPROFILE\Documents`，不用 OneDrive 重定向目录）；可用 `HBB_DATA_DIR=<目录>` 覆盖 |
| 配置文件 | `<数据目录>\Config\Configuration.json`（单行 JSON；10 个配置槽，界面只用 `selected_config` 槽，默认 0） |
| 预设 | `<数据目录>\Config\AV1.json`（NVENC）与 `AV1-CPU.json`（SVT-AV1 CPU 回退）；首次启动从内置写入，不覆盖已有文件 |
| 日志 | `Logs\MasterLog.txt`、`CommandList.txt`、`fileConversionLog.txt`、`ErrorLog.txt`、`Scans.txt`、`healthyFileList.txt`、`originalFileReplacedList.txt`、`skippedFileList.txt`、`failedFiles.json`、`conversionHistory.jsonl` |
| 首次运行 | 无 `Configuration.json` → `first_run=true`，界面语言跟随 Windows 显示语言（中文变体→`zh-CN`，其它→`en`），自动弹出三步快速开始向导 |
| 界面语言 | `Configuration.json` 顶层 `lang`：`"zh-CN"` / `"en"` |

**AI 改配置安全流程**：
1. **先关闭 HBBatchBeast**（程序启动时读配置，扫描/保存时会用界面表单回写，运行中手改会被覆盖）。
2. 备份 `Config\Configuration.json` 和预设到 `Config\backup-YYYYMMDD\`。
3. 编辑 JSON（读取支持多行；程序保存时会压缩成单行）。保留 10 槽 `configs` 数组，改 `configs[selected_config]` 这一槽。布尔用 `0`/`1`，数值字段是**字符串**。
4. 校验：`python -c "import json,io;json.load(io.open(r'...Configuration.json',encoding='utf-8'))"`。
5. 启动程序跑一次扫描，核对 `Logs\CommandList.txt`（实际命令）和 `Logs\MasterLog.txt`（`AutoParams`、错误）。
6. 回滚：恢复备份文件即可。

### 7.2 `Configuration.json` 字段说明（槽内路径）

- `tab_batch.path.source_path`：源文件夹，每行一个（必须存在）。
- `tab_batch.path.destination_path`：输出文件夹，每行一个，按行与源配对；**不能位于对应源文件夹内**。
- `tab_batch.path.temp_toggle` + `temp_destination_path`：先写临时目录再移到最终目标。
- `tab_batch.HandBrake_toggle` / `FFmpeg_toggle`：编码器二选一（0/1）。
- `tab_batch.custom_preset_toggle`：1=用 `custom_preset_string`，0=用 `preset`（标准预设）。
- `tab_batch.custom_preset_string`：每源一行。HandBrake：`-i src -o dst <预设参数> <自动参数>`；FFmpeg：首个逗号前=输入前参数、后=输入后参数。
- `tab_batch.preset`：标准 HandBrake 预设索引。
- `tab_batch.container`：输出容器（带点，如 `".mkv"`）。
- `tab_batch.periodic_scanning_toggle` / `daily_scanning_toggle`：周期/每日窗口自动扫描；`advanced.periodic_scan_interval`（秒，≥5）、`daily_run_time`/`daily_run_time_end`（`HH:MM`，支持跨午夜）。
- `advanced.file_name_suffix_toggle` + `file_name_suffix`：输出文件名后缀（如 `_av1`）；**替换原文件时务必开启**避免同名覆盖（向导会自动开启）。
- `advanced.included_file_types`：扫描的扩展名（逗号分隔，大小写不敏感）。
- `advanced.min/max_file_size_filter_toggle` + `min/max_file_size_filter`：大小过滤（MB，1MB=1,000,000 字节）。
- `advanced.title_word_filter` + `copy_filtered_files_toggle`：文件名包含关键词 → 复制（开）或跳过（关）。
- `advanced.included_property_filter` / `excluded_property_filter`（+ any/all 开关）：ffprobe 属性过滤，语法 `key: 'value'`。
- `advanced.delete_source_files_toggle`：**危险**，转换校验通过后删除源文件（不进回收站）。
- `advanced.replace_original_file_if_converted_is_smaller_toggle` / `replace_original_file_always_toggle`：校验通过后替换原文件（更小才替换 / 总是替换；替换时源文件被删、成果移回源目录并加后缀）。
- `advanced.auto_create_folders_toggle`（默认 1）：自动建目标目录并镜像子目录结构。
- `advanced.custom_bat_path`：每次成功转换后执行 `cmd /C "<path>"`。
- `advanced.low_process_priority_toggle`：降低编码进程优先级。
- `advanced.remove_filename_apostrophes`：扫描时把文件名里的 `'` 换成空格。
- `advanced.reverse_file_queue`：反转队列顺序。
- `advanced.auto_hw_decoding_toggle`（默认 1）：逐文件规则，对兼容编码追加 `--enable-hw-decoding nvdec`（gbr 源/未知编码自动跳过）；**非 NVIDIA 机器建议关**。
- `advanced.auto_deinterlace_toggle`（默认 1）：逐文件规则，仅隔行源追加 `--decomb --comb-detect`。
- `tab_health.path.corrupt_destination_path`、`move_corrupt_files_toggle`、`thorough_health_check_repair_toggle`、`crf_repair_value`（默认 `"23"`）：健康检查/移动损坏/修复尝试。
- `tab_system.worker_instance_number`（默认 `"4"`）：并行编码数；NVENC 推荐 CPU 线程一半（2~8），CPU SVT-AV1 推荐 1。
- `tab_system.max_queue_view_size`（默认 `"1000"`）、`run_on_program_startup_toggle`、`save_worker_logs_toggle`、`auto_check_handbrake_updates_toggle`。

### 7.3 预设文件（`AV1.json` / `AV1-CPU.json`）

- `PresetList[0].PresetName` 必须与 `-Z "<名字>"` 一致；做第二个预设另存新文件并改 `PresetName`，再把 `custom_preset_string` 指过去。
- `FileFormat: "av_mkv"` 与 `container: ".mkv"` 对应。
- `VideoEncoder`：`nvenc_av1_10bit`（NVIDIA RTX 40/50 系）/ `svt_av1_10bit`（CPU，通用但慢）；去掉 `_10bit` 为 8-bit。
- `VideoQualityType: 2` + `VideoQualitySlider`（CQ，默认 38.0）：**越低画质越好体积越大，越高越省空间**；36 更高画质 / 38 默认（约省 60%）/ 40 更省空间 / 42 极小体积。
- `VideoPreset`：NVENC `"medium"`（调优结论保持 medium，`uhq`/`slowest` 性价比差）；SVT-AV1 为 `0`~`10`（默认 `"8"`，越小越慢越好）。
- `VideoFramerateMode: "vfr"` = 保持源帧率；`PictureWidth/Height 3840/2160` + `PictureUseMaximumSize: true` + `PictureAllowUpscaling: false` = 不降分辨率不放大（要限制 1080p 改 1920/1080）。
- `PictureCropMode: 0` = 自动裁黑边（保留）；`AudioEncoder: "copy:aac"` 音轨直通、其它回退 `av_aac` 160k；`VideoColorMatrixCodeOverride: 3`（BT.709，修 gbr 源 NVENC 失败）。
- `PictureDeinterlaceFilter`/`PictureCombDetectPreset`/`PictureDeinterlacePreset` = `"off"`，隔行由逐文件规则处理。

### 7.4 扫描/去重/安全规则

- 按**上一级文件夹名**分组与记录（不区分大小写），源根目录下的视频归「未分组」；没有番号解析。
- 已转换判定：替换清单（仅替换模式）；历史（精确输出路径 → 输出名+大小 → 文件夹名+大小，后两者仅 `original_replaced`/`backfilled`）；`_av1` 后缀永久兜底；目标文件已存在。
- 失败档案 `failedFiles.json` 与排除清单 `skippedFileList.txt` 会被跳过，可在「日志与工具」重试/恢复。
- 失败或未替换时源文件自动加 `_av1x`（重试时去掉）；**替换/删源前必过 `verify_generated_output`**（ffprobe 时长 ±max(2s,2%) + ffmpeg 抽检 head/middle/tail 5s 解码），失败绝不删源、只删坏输出。
- 同目录同 stem 兄弟源（如 `x.mp4` + `x.wmv`）：开替换/删源且时长差 ≤2s 时只转质量最高者，替换成功后删其余；否则输出名带源扩展名（`x_mp4_av1.mkv`）。
- ISO/DVD：逐个有效 title（≥10s 且有音轨）`-t N` 编码后 `ffmpeg concat -c copy` 合并。

### 7.5 常见「客户要求 → 改动」速查

| 客户要求 | 改动 |
|---|---|
| 更省空间 | 预设 `VideoQualitySlider` 38→40（或 42） |
| 画质优先 | `VideoQualitySlider`→36（或 34） |
| 限制 1080p/720p | 预设 `PictureWidth/Height`→1920/1080（或 1280/720），保留 `PictureUseMaximumSize=true`、`PictureAllowUpscaling=false` |
| 纯 CPU / 无 N 卡 | 用 `AV1-CPU.json`（`svt_av1_10bit`）；`worker_instance_number` 设 1~2；`auto_hw_decoding_toggle=0` |
| 自动替换原文件 | `replace_original_file_if_converted_is_smaller_toggle=1`（或 always）、`file_name_suffix_toggle=1`、`file_name_suffix="_av1"`（提醒客户先备份，替换会删源） |
| 输出到另一块盘、保留原片 | 填 `destination_path`（不能在源内），替换/删源开关保持 0 |
| 只处理特定类型/大小 | `included_file_types`、`min/max_file_size_filter_*` |
| 跳过或复制含关键词文件 | `title_word_filter`（+ `copy_filtered_files_toggle`） |
| 只转 H.264 / 排除 HEVC | `included_property_filter: "codec_name: 'h264'"` / `excluded_property_filter: "codec_name: 'hevc'"` |
| 夜间空闲才跑 | `daily_scanning_toggle=1`，`daily_run_time="23:00"`，`daily_run_time_end="07:00"` |
| 监控下载目录 | `periodic_scanning_toggle=1`，`periodic_scan_interval="300"` |
| 电脑不卡 | `low_process_priority_toggle=1` + 降低 `worker_instance_number` |
| 英文界面 / 中文界面 | 顶层 `lang` = `"en"` / `"zh-CN"` |
| 多个片库不同设置 | 源/目标同槽内按行配对；或用 `configs[]` 另一槽并改 `selected_config`（界面只显示选中槽） |

### 7.6 验证与排障

- 看 `MasterLog.txt`：`First run: default configuration`、`AutoPreset nvenc|cpu`、`AutoParams <文件>: ...`、`Merged duplicate sources:`、`Tools download`、错误行。
- 看 `CommandList.txt`：实际执行的 HandBrakeCLI/ffmpeg 命令（核对预设路径、`-Z`、输出路径、自动参数）。
- `failedFiles.json` 有 `reason`/`error`；`conversionHistory.jsonl` 每条含 `folder`、`original_path`、`output_path`、大小、特征值、`reason`/`error`。
- 常见故障：`Binaries error: ... missing HandBrakeCLI.exe ...` → 工具不在 exe 旁（用应用内「自动下载缺失工具」或设 `HBB_BIN_DIR`）；AV1 编码失败 → 显卡不支持 NVENC AV1，换 `AV1-CPU.json`；输出异常 → 源被标 `_av1x`，修好后在「日志与工具」重试；配置损坏 → 自动备份到 `Config\Configuration.corrupt.bak` 并载入默认。
