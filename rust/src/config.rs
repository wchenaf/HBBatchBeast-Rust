use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Normalized view of the selected configuration slot (legacy `configs[selected_config]`).
/// Numeric fields are kept as strings to stay byte-compatible with legacy saved JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FormState {
    // tab_health
    pub corrupt_destination_path: String,
    pub move_corrupt_files_toggle: bool,
    pub repair_attempt: bool,
    pub crf_repair_value: String,
    // tab_batch
    pub source_path: String,
    pub destination_path: String,
    pub temp_destination_path: String,
    pub temp_toggle: bool,
    pub handbrake_mode: bool,
    pub ffmpeg_mode: bool,
    pub custom_preset_toggle: bool,
    pub preset: String,
    pub custom_preset_string: String,
    pub container: String,
    pub periodic_scanning_toggle: bool,
    pub daily_scanning_toggle: bool,
    pub periodic_scan_interval: String,
    pub daily_run_time: String,
    pub daily_run_time_end: String,
    pub file_name_suffix: String,
    pub file_name_suffix_toggle: bool,
    pub included_file_types: String,
    pub min_file_size_filter_toggle: bool,
    pub max_file_size_filter_toggle: bool,
    pub min_file_size_filter: String,
    pub max_file_size_filter: String,
    pub title_word_filter: String,
    pub included_property_filter: String,
    pub excluded_property_filter: String,
    pub included_property_filter_any_toggle: bool,
    pub included_property_filter_all_toggle: bool,
    pub excluded_property_filter_any_toggle: bool,
    pub excluded_property_filter_all_toggle: bool,
    pub copy_filtered_files_toggle: bool,
    pub delete_source_files_toggle: bool,
    pub replace_original_file_if_converted_is_smaller_toggle: bool,
    pub replace_original_file_always_toggle: bool,
    pub copy_srt_files_toggle: bool,
    pub auto_create_folders_toggle: bool,
    pub custom_bat_path: String,
    pub low_process_priority_toggle: bool,
    pub remove_filename_apostrophes: bool,
    pub reverse_file_queue: bool,
    pub auto_hw_decoding_toggle: bool,
    pub auto_deinterlace_toggle: bool,
    // tab_system
    pub worker_instance_number: String,
    pub max_queue_view_size: String,
    pub run_on_program_startup_toggle: bool,
    pub save_worker_logs_toggle: bool,
    pub auto_check_handbrake_updates_toggle: bool,
    // transient UI value (selected standard preset option text), not persisted
    pub preset_option_text: String,
}

impl Default for FormState {
    fn default() -> Self {
        FormState {
            corrupt_destination_path: String::new(),
            move_corrupt_files_toggle: false,
            repair_attempt: false,
            crf_repair_value: "23".into(),
            source_path: String::new(),
            destination_path: String::new(),
            temp_destination_path: String::new(),
            temp_toggle: false,
            handbrake_mode: true,
            ffmpeg_mode: false,
            custom_preset_toggle: false,
            preset: "0".into(),
            custom_preset_string: String::new(),
            container: ".mkv".into(),
            periodic_scanning_toggle: false,
            daily_scanning_toggle: false,
            periodic_scan_interval: "300".into(),
            daily_run_time: String::new(),
            daily_run_time_end: String::new(),
            file_name_suffix: String::new(),
            file_name_suffix_toggle: false,
            included_file_types: "mp4,mkv,mov,m4v,mpg,mpeg,avi,flv,webm,wmv,vob,evo,mts,m2ts,ts,iso,".into(),
            min_file_size_filter_toggle: false,
            max_file_size_filter_toggle: false,
            min_file_size_filter: String::new(),
            max_file_size_filter: String::new(),
            title_word_filter: String::new(),
            included_property_filter: String::new(),
            excluded_property_filter: String::new(),
            included_property_filter_any_toggle: false,
            included_property_filter_all_toggle: false,
            excluded_property_filter_any_toggle: false,
            excluded_property_filter_all_toggle: false,
            copy_filtered_files_toggle: false,
            delete_source_files_toggle: false,
            replace_original_file_if_converted_is_smaller_toggle: false,
            replace_original_file_always_toggle: false,
            copy_srt_files_toggle: false,
            auto_create_folders_toggle: true,
            custom_bat_path: String::new(),
            low_process_priority_toggle: false,
            remove_filename_apostrophes: false,
            reverse_file_queue: false,
            auto_hw_decoding_toggle: true,
            auto_deinterlace_toggle: true,
            worker_instance_number: "4".into(),
            max_queue_view_size: "1000".into(),
            run_on_program_startup_toggle: false,
            save_worker_logs_toggle: false,
            auto_check_handbrake_updates_toggle: false,
            preset_option_text: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigAlert {
    Corrupt,
}

pub struct Loaded {
    pub doc: Value,
    pub form: FormState,
    pub alert: Option<ConfigAlert>,
    /// True only when Configuration.json did not exist (fresh install / new user).
    pub first_run: bool,
}

// ---------- JSON helpers ----------

fn get_path<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = v;
    for k in path {
        cur = cur.get(*k)?;
    }
    Some(cur)
}

fn get_path_mut<'a>(v: &'a mut Value, path: &[&str]) -> Option<&'a mut Value> {
    let mut cur = v;
    for k in path {
        cur = cur.get_mut(*k)?;
    }
    Some(cur)
}

fn set_path(v: &mut Value, path: &[&str], new_val: Value) {
    if path.is_empty() {
        return;
    }
    if !v.is_object() {
        *v = json!({});
    }
    if path.len() == 1 {
        if let Some(m) = v.as_object_mut() {
            m.insert(path[0].to_string(), new_val);
        }
        return;
    }
    let key = path[0];
    let obj = v.as_object_mut().unwrap();
    let child = obj.entry(key.to_string()).or_insert_with(|| json!({}));
    if !child.is_object() {
        *child = json!({});
    }
    set_path(child, &path[1..], new_val);
}

fn js_string(v: Option<&Value>) -> Option<String> {
    match v {
        None => None,
        Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn str_or(v: &Value, path: &[&str], default: &str) -> String {
    js_string(get_path(v, path)).unwrap_or_else(|| default.to_string())
}

fn flag_or(v: &Value, path: &[&str], default: bool) -> bool {
    match get_path(v, path) {
        Some(Value::Number(n)) => n.as_f64().map(|x| x != 0.0).unwrap_or(default),
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "1" || s.eq_ignore_ascii_case("true"),
        _ => default,
    }
}

fn flag_num(b: bool) -> Value {
    Value::Number(if b { 1.into() } else { 0.into() })
}

fn str_val(s: &str) -> Value {
    Value::String(s.to_string())
}

/// Slot index clamped to 0..=9 from `selected_config` (number or numeric string).
pub fn slot_index(doc: &Value) -> usize {
    let idx = match doc.get("selected_config") {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as usize,
        Some(Value::String(s)) => s.trim().parse::<usize>().unwrap_or(0),
        _ => 0,
    };
    idx.min(9)
}

/// Ensure the 10-slot legacy structure exists for every slot.
pub fn ensure_config_shape(doc: &mut Value) {
    if !doc.is_object() {
        *doc = json!({});
    }
    {
        let obj = doc.as_object_mut().unwrap();
        if !obj.contains_key("lang") {
            obj.insert("lang".into(), json!("zh-CN"));
        }
        if !obj.contains_key("selected_config") {
            obj.insert("selected_config".into(), json!(0));
        }
        if !obj.get("configs").map(|c| c.is_array()).unwrap_or(false) {
            obj.insert("configs".into(), json!([{}, {}, {}, {}, {}, {}, {}, {}, {}, {}]));
        }
    }
    let configs = doc.get_mut("configs").unwrap().as_array_mut().unwrap();
    while configs.len() < 10 {
        configs.push(json!({}));
    }
    for slot in configs.iter_mut().take(10) {
        if !slot.is_object() {
            *slot = json!({});
        }
        for (k, _) in [("tab_health", 0), ("tab_batch", 0), ("tab_remote", 0), ("tab_system", 0)] {
            if !slot.get(k).map(|x| x.is_object()).unwrap_or(false) {
                set_path(slot, &[k], json!({}));
            }
        }
        for p in [
            &["tab_health", "path"][..],
            &["tab_batch", "path"][..],
            &["tab_batch", "advanced"][..],
        ] {
            if !get_path(slot, p).map(|x| x.is_object()).unwrap_or(false) {
                set_path(slot, p, json!({}));
            }
        }
    }
}

pub fn default_doc() -> Value {
    let mut doc = json!({
        "lang": "zh-CN",
        "selected_config": 0,
        "configs": [{}, {}, {}, {}, {}, {}, {}, {}, {}, {}],
        "version_message": "2.1.5",
        "api_key": ""
    });
    ensure_config_shape(&mut doc);
    doc
}

/// Default document with an explicit UI language (used for first runs).
pub fn default_doc_with_lang(lang: &str) -> Value {
    let mut doc = default_doc();
    let norm = normalize_lang(lang);
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("lang".into(), json!(norm));
    }
    doc
}

/// Default document for a brand-new user: bundled AV1 preset selected as a custom preset,
/// MKV output, HandBrakeCLI encoder, and nothing destructive enabled.
pub fn default_doc_for_first_run(paths: &Paths) -> Value {
    let mut doc = default_doc_with_lang(&detect_system_lang());
    let idx = slot_index(&doc);
    let cmd = crate::presets::default_preset_command(paths);
    let slot = {
        let configs = doc.get_mut("configs").unwrap().as_array_mut().unwrap();
        &mut configs[idx]
    };
    set_path(slot, &["tab_batch", "HandBrake_toggle"], flag_num(true));
    set_path(slot, &["tab_batch", "custom_preset_toggle"], flag_num(true));
    set_path(slot, &["tab_batch", "custom_preset_string"], str_val(&cmd));
    set_path(slot, &["tab_batch", "container"], str_val(".mkv"));
    doc
}

/// Map a Windows LANGID to a supported UI language.
/// Primary language 0x04 = Chinese (all zh variants) → zh-CN; 0 (unknown) → zh-CN; others → en.
pub fn lang_from_ui_langid(langid: u16) -> String {
    if langid == 0 || (langid & 0x03FF) == 0x04 {
        "zh-CN".to_string()
    } else {
        "en".to_string()
    }
}

/// UI language of the Windows system, used only when no configuration file exists yet.
#[cfg(windows)]
pub fn detect_system_lang() -> String {
    let langid = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    lang_from_ui_langid(langid)
}

#[cfg(not(windows))]
pub fn detect_system_lang() -> String {
    "zh-CN".to_string()
}

/// Normalize a language code to one of the supported UI languages (`zh-CN` or `en`).
pub fn normalize_lang(lang: &str) -> String {
    if lang.trim().to_lowercase().starts_with("zh") {
        "zh-CN".to_string()
    } else {
        "en".to_string()
    }
}

/// Supported UI language of a configuration document (defaults to `zh-CN` when absent).
pub fn lang(doc: &Value) -> String {
    match doc.get("lang").and_then(|v| v.as_str()) {
        Some(s) => normalize_lang(s),
        None => "zh-CN".to_string(),
    }
}

/// Persist the UI language into the configuration document and return the normalized code.
pub fn set_lang(doc: &mut Value, lang: &str) -> String {
    let norm = normalize_lang(lang);
    if let Some(obj) = doc.as_object_mut() {
        obj.insert("lang".into(), json!(norm.clone()));
    } else {
        *doc = default_doc();
        doc["lang"] = json!(norm.clone());
    }
    norm
}

/// Read the configured UI language without creating or modifying any files.
/// Falls back to the system UI language when the configuration is missing or unreadable.
pub fn peek_lang(paths: &Paths) -> String {
    match std::fs::read_to_string(&paths.config_file) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(doc) => lang(&doc),
            Err(_) => detect_system_lang(),
        },
        Err(_) => detect_system_lang(),
    }
}

impl FormState {
    /// Read a FormState from the active slot of a Configuration.json document.
    pub fn from_config(doc: &Value) -> FormState {
        let idx = slot_index(doc);
        let empty = json!({});
        let slot = doc.get("configs").and_then(|c| c.get(idx)).unwrap_or(&empty);
        let d = FormState::default();
        FormState {
            corrupt_destination_path: str_or(slot, &["tab_health", "path", "corrupt_destination_path"], ""),
            move_corrupt_files_toggle: flag_or(slot, &["tab_health", "move_corrupt_files_toggle"], false),
            repair_attempt: flag_or(slot, &["tab_health", "thorough_health_check_repair_toggle"], false),
            crf_repair_value: str_or(slot, &["tab_health", "crf_repair_value"], &d.crf_repair_value),

            source_path: str_or(slot, &["tab_batch", "path", "source_path"], ""),
            destination_path: str_or(slot, &["tab_batch", "path", "destination_path"], ""),
            temp_destination_path: str_or(slot, &["tab_batch", "path", "temp_destination_path"], ""),
            temp_toggle: flag_or(slot, &["tab_batch", "path", "temp_toggle"], false),
            handbrake_mode: flag_or(slot, &["tab_batch", "HandBrake_toggle"], false),
            ffmpeg_mode: flag_or(slot, &["tab_batch", "FFmpeg_toggle"], false),
            custom_preset_toggle: flag_or(slot, &["tab_batch", "custom_preset_toggle"], false),
            preset: str_or(slot, &["tab_batch", "preset"], &d.preset),
            custom_preset_string: str_or(slot, &["tab_batch", "custom_preset_string"], ""),
            container: str_or(slot, &["tab_batch", "container"], ""),
            periodic_scanning_toggle: flag_or(slot, &["tab_batch", "periodic_scanning_toggle"], false),
            daily_scanning_toggle: flag_or(slot, &["tab_batch", "daily_scanning_toggle"], false),
            periodic_scan_interval: str_or(slot, &["tab_batch", "advanced", "periodic_scan_interval"], &d.periodic_scan_interval),
            daily_run_time: str_or(slot, &["tab_batch", "advanced", "daily_run_time"], ""),
            daily_run_time_end: str_or(slot, &["tab_batch", "advanced", "daily_run_time_end"], ""),
            file_name_suffix: str_or(slot, &["tab_batch", "advanced", "file_name_suffix"], ""),
            file_name_suffix_toggle: flag_or(slot, &["tab_batch", "advanced", "file_name_suffix_toggle"], false),
            included_file_types: str_or(slot, &["tab_batch", "advanced", "included_file_types"], &d.included_file_types),
            min_file_size_filter_toggle: flag_or(slot, &["tab_batch", "advanced", "min_file_size_filter_toggle"], false),
            max_file_size_filter_toggle: flag_or(slot, &["tab_batch", "advanced", "max_file_size_filter_toggle"], false),
            min_file_size_filter: str_or(slot, &["tab_batch", "advanced", "min_file_size_filter"], ""),
            max_file_size_filter: str_or(slot, &["tab_batch", "advanced", "max_file_size_filter"], ""),
            title_word_filter: str_or(slot, &["tab_batch", "advanced", "title_word_filter"], ""),
            included_property_filter: str_or(slot, &["tab_batch", "advanced", "included_property_filter"], ""),
            excluded_property_filter: str_or(slot, &["tab_batch", "advanced", "excluded_property_filter"], ""),
            included_property_filter_any_toggle: flag_or(slot, &["tab_batch", "advanced", "included_property_filter_any_toggle"], false),
            included_property_filter_all_toggle: flag_or(slot, &["tab_batch", "advanced", "included_property_filter_all_toggle"], false),
            excluded_property_filter_any_toggle: flag_or(slot, &["tab_batch", "advanced", "excluded_property_filter_any_toggle"], false),
            excluded_property_filter_all_toggle: flag_or(slot, &["tab_batch", "advanced", "excluded_property_filter_all_toggle"], false),
            copy_filtered_files_toggle: flag_or(slot, &["tab_batch", "advanced", "copy_filtered_files_toggle"], false),
            delete_source_files_toggle: flag_or(slot, &["tab_batch", "advanced", "delete_source_files_toggle"], false),
            replace_original_file_if_converted_is_smaller_toggle: flag_or(
                slot,
                &["tab_batch", "advanced", "replace_original_file_if_converted_is_smaller_toggle"],
                false,
            ),
            replace_original_file_always_toggle: flag_or(slot, &["tab_batch", "advanced", "replace_original_file_always_toggle"], false),
            copy_srt_files_toggle: flag_or(slot, &["tab_batch", "advanced", "copy_srt_files_toggle"], false),
            auto_create_folders_toggle: flag_or(slot, &["tab_batch", "advanced", "auto_create_folders_toggle"], true),
            custom_bat_path: str_or(slot, &["tab_batch", "advanced", "custom_bat_path"], ""),
            low_process_priority_toggle: flag_or(slot, &["tab_batch", "advanced", "low_process_priority_toggle"], false),
            remove_filename_apostrophes: flag_or(slot, &["tab_batch", "advanced", "remove_filename_apostrophes"], false),
            reverse_file_queue: flag_or(slot, &["tab_batch", "advanced", "reverse_file_queue"], false),
            auto_hw_decoding_toggle: flag_or(slot, &["tab_batch", "advanced", "auto_hw_decoding_toggle"], true),
            auto_deinterlace_toggle: flag_or(slot, &["tab_batch", "advanced", "auto_deinterlace_toggle"], true),

            worker_instance_number: str_or(slot, &["tab_system", "worker_instance_number"], &d.worker_instance_number),
            max_queue_view_size: str_or(slot, &["tab_system", "max_queue_view_size"], &d.max_queue_view_size),
            run_on_program_startup_toggle: flag_or(slot, &["tab_system", "run_on_program_startup_toggle"], false),
            save_worker_logs_toggle: flag_or(slot, &["tab_system", "save_worker_logs_toggle"], false),
            auto_check_handbrake_updates_toggle: flag_or(slot, &["tab_system", "auto_check_handbrake_updates_toggle"], false),
            preset_option_text: String::new(),
        }
    }

    /// Write this FormState into the active slot; other slots and unknown fields are preserved.
    pub fn apply_to_config(&self, doc: &mut Value) {
        ensure_config_shape(doc);
        let idx = slot_index(doc);
        let slot = {
            let configs = doc.get_mut("configs").unwrap().as_array_mut().unwrap();
            &mut configs[idx]
        };

        set_path(slot, &["tab_health", "path", "corrupt_destination_path"], str_val(&self.corrupt_destination_path));
        set_path(slot, &["tab_health", "move_corrupt_files_toggle"], flag_num(self.move_corrupt_files_toggle));
        set_path(slot, &["tab_health", "thorough_health_check_repair_toggle"], flag_num(self.repair_attempt));
        set_path(slot, &["tab_health", "crf_repair_value"], str_val(&self.crf_repair_value));

        set_path(slot, &["tab_batch", "path", "source_path"], str_val(&self.source_path));
        set_path(slot, &["tab_batch", "path", "temp_toggle"], flag_num(self.temp_toggle));
        set_path(slot, &["tab_batch", "path", "destination_path"], str_val(&self.destination_path));
        set_path(slot, &["tab_batch", "path", "temp_destination_path"], str_val(&self.temp_destination_path));
        set_path(slot, &["tab_batch", "HandBrake_toggle"], flag_num(self.handbrake_mode));
        set_path(slot, &["tab_batch", "FFmpeg_toggle"], flag_num(self.ffmpeg_mode));
        set_path(slot, &["tab_batch", "custom_preset_toggle"], flag_num(self.custom_preset_toggle));
        set_path(slot, &["tab_batch", "preset"], str_val(&self.preset));
        set_path(slot, &["tab_batch", "custom_preset_string"], str_val(&self.custom_preset_string));
        set_path(slot, &["tab_batch", "container"], str_val(&self.container));
        set_path(slot, &["tab_batch", "periodic_scanning_toggle"], flag_num(self.periodic_scanning_toggle));
        set_path(slot, &["tab_batch", "daily_scanning_toggle"], flag_num(self.daily_scanning_toggle));

        let adv = &[
            "tab_batch",
            "advanced",
        ];
        let set_adv_str = |slot: &mut Value, key: &str, val: &str| {
            let mut path = adv.to_vec();
            path.push(key);
            set_path(slot, &path, str_val(val));
        };
        let set_adv_flag = |slot: &mut Value, key: &str, val: bool| {
            let mut path = adv.to_vec();
            path.push(key);
            set_path(slot, &path, flag_num(val));
        };

        set_adv_str(slot, "periodic_scan_interval", &self.periodic_scan_interval);
        set_adv_str(slot, "daily_run_time", &self.daily_run_time);
        set_adv_str(slot, "daily_run_time_end", &self.daily_run_time_end);
        set_adv_str(slot, "file_name_suffix", &self.file_name_suffix);
        set_adv_flag(slot, "file_name_suffix_toggle", self.file_name_suffix_toggle);
        set_adv_str(slot, "included_file_types", &self.included_file_types);
        set_adv_flag(slot, "min_file_size_filter_toggle", self.min_file_size_filter_toggle);
        set_adv_flag(slot, "max_file_size_filter_toggle", self.max_file_size_filter_toggle);
        set_adv_str(slot, "min_file_size_filter", &self.min_file_size_filter);
        set_adv_str(slot, "max_file_size_filter", &self.max_file_size_filter);
        set_adv_str(slot, "title_word_filter", &self.title_word_filter);
        set_adv_str(slot, "included_property_filter", &self.included_property_filter);
        set_adv_str(slot, "excluded_property_filter", &self.excluded_property_filter);
        set_adv_flag(slot, "included_property_filter_any_toggle", self.included_property_filter_any_toggle);
        set_adv_flag(slot, "included_property_filter_all_toggle", self.included_property_filter_all_toggle);
        set_adv_flag(slot, "excluded_property_filter_any_toggle", self.excluded_property_filter_any_toggle);
        set_adv_flag(slot, "excluded_property_filter_all_toggle", self.excluded_property_filter_all_toggle);
        set_adv_flag(slot, "copy_filtered_files_toggle", self.copy_filtered_files_toggle);
        set_adv_flag(slot, "delete_source_files_toggle", self.delete_source_files_toggle);
        set_adv_flag(
            slot,
            "replace_original_file_if_converted_is_smaller_toggle",
            self.replace_original_file_if_converted_is_smaller_toggle,
        );
        set_adv_flag(slot, "replace_original_file_always_toggle", self.replace_original_file_always_toggle);
        set_adv_flag(slot, "copy_srt_files_toggle", self.copy_srt_files_toggle);
        set_adv_flag(slot, "auto_create_folders_toggle", self.auto_create_folders_toggle);
        set_adv_str(slot, "custom_bat_path", &self.custom_bat_path);
        set_adv_flag(slot, "low_process_priority_toggle", self.low_process_priority_toggle);
        set_adv_flag(slot, "remove_filename_apostrophes", self.remove_filename_apostrophes);
        set_adv_flag(slot, "reverse_file_queue", self.reverse_file_queue);
        set_adv_flag(slot, "auto_hw_decoding_toggle", self.auto_hw_decoding_toggle);
        set_adv_flag(slot, "auto_deinterlace_toggle", self.auto_deinterlace_toggle);

        set_path(slot, &["tab_system", "worker_instance_number"], str_val(&self.worker_instance_number));
        set_path(slot, &["tab_system", "max_queue_view_size"], str_val(&self.max_queue_view_size));
        set_path(slot, &["tab_system", "run_on_program_startup_toggle"], flag_num(self.run_on_program_startup_toggle));
        set_path(slot, &["tab_system", "save_worker_logs_toggle"], flag_num(self.save_worker_logs_toggle));
        set_path(slot, &["tab_system", "auto_check_handbrake_updates_toggle"], flag_num(self.auto_check_handbrake_updates_toggle));
    }
}

fn backup_corrupt_config(paths: &Paths) {
    if let Ok(bytes) = std::fs::read(&paths.config_file) {
        let _ = std::fs::write(paths.config_dir.join("Configuration.corrupt.bak"), bytes);
    }
}

/// Load Configuration.json.
/// - missing file → first_run=true, default document in the system UI language, no alert;
/// - unreadable/unparseable file → alert Corrupt + backup to `Configuration.corrupt.bak`;
/// - valid file → normal load.
pub fn load(paths: &Paths) -> Loaded {
    let fresh = || {
        let doc = default_doc_for_first_run(paths);
        let form = FormState::from_config(&doc);
        Loaded { doc, form, alert: None, first_run: true }
    };
    let text = match std::fs::read_to_string(&paths.config_file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return fresh(),
        Err(_) => {
            let doc = default_doc_with_lang(&detect_system_lang());
            let form = FormState::from_config(&doc);
            return Loaded { doc, form, alert: Some(ConfigAlert::Corrupt), first_run: false };
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(mut doc) => {
            ensure_config_shape(&mut doc);
            let form = FormState::from_config(&doc);
            Loaded { doc, form, alert: None, first_run: false }
        }
        Err(_) => {
            backup_corrupt_config(paths);
            let doc = default_doc_with_lang(&detect_system_lang());
            let form = FormState::from_config(&doc);
            Loaded { doc, form, alert: Some(ConfigAlert::Corrupt), first_run: false }
        }
    }
}

/// Save the configuration document as single-line JSON (legacy format).
pub fn save(paths: &Paths, doc: &Value) -> Result<(), String> {
    if let Some(parent) = paths.config_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = serde_json::to_string(doc).map_err(|e| e.to_string())?;
    std::fs::write(&paths.config_file, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Paths;

    fn temp_paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_data_dir(dir.path().join("HBBatchBeast"));
        (dir, paths)
    }

    #[test]
    fn missing_config_is_first_run_with_system_language() {
        let (_d, paths) = temp_paths();
        let loaded = load(&paths);
        assert_eq!(loaded.alert, None);
        assert!(loaded.first_run);
        assert_eq!(loaded.doc["lang"], json!(detect_system_lang()));
        assert_eq!(loaded.doc["configs"].as_array().unwrap().len(), 10);
        assert_eq!(loaded.form.included_file_types.starts_with("mp4,mkv"), true);
        assert_eq!(loaded.form.worker_instance_number, "4");
        assert_eq!(loaded.form.max_queue_view_size, "1000");
        assert_eq!(loaded.form.crf_repair_value, "23");
        assert_eq!(loaded.form.periodic_scan_interval, "300");
        assert!(loaded.form.auto_hw_decoding_toggle);
        assert!(loaded.form.auto_deinterlace_toggle);
    }

    #[test]
    fn corrupt_config_returns_default_alert_and_backup() {
        let (_d, paths) = temp_paths();
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(&paths.config_file, "{not json").unwrap();
        let loaded = load(&paths);
        assert_eq!(loaded.alert, Some(ConfigAlert::Corrupt));
        assert!(!loaded.first_run);
        assert_eq!(loaded.form.preset, "0");
        let backup = paths.config_dir.join("Configuration.corrupt.bak");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "{not json");
    }

    #[test]
    fn existing_config_is_not_first_run() {
        let (_d, paths) = temp_paths();
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        save(&paths, &default_doc()).unwrap();
        let loaded = load(&paths);
        assert!(!loaded.first_run);
        assert_eq!(loaded.alert, None);
    }

    #[test]
    fn first_run_default_document_uses_bundled_av1_preset() {
        let (_d, paths) = temp_paths();
        let loaded = load(&paths);
        assert!(loaded.first_run);
        assert!(loaded.form.handbrake_mode);
        assert!(loaded.form.custom_preset_toggle);
        assert_eq!(loaded.form.container, ".mkv");
        assert_eq!(loaded.form.custom_preset_string, crate::presets::default_preset_command(&paths));
        assert!(!loaded.form.replace_original_file_if_converted_is_smaller_toggle);
        assert!(!loaded.form.replace_original_file_always_toggle);
        assert!(!loaded.form.delete_source_files_toggle);
        assert!(!loaded.form.file_name_suffix_toggle);
    }

    #[test]
    fn ui_langid_maps_chinese_variants_to_zh_and_others_to_en() {
        assert_eq!(lang_from_ui_langid(0x0804), "zh-CN"); // zh-CN
        assert_eq!(lang_from_ui_langid(0x0404), "zh-CN"); // zh-TW
        assert_eq!(lang_from_ui_langid(0x0C04), "zh-CN"); // zh-HK
        assert_eq!(lang_from_ui_langid(0x0409), "en"); // en-US
        assert_eq!(lang_from_ui_langid(0x0411), "en"); // ja-JP
        assert_eq!(lang_from_ui_langid(0), "zh-CN"); // unknown
    }

    #[test]
    fn round_trip_preserves_unknown_fields_and_other_slots() {
        let (_d, paths) = temp_paths();
        let mut doc = default_doc();
        doc["selected_config"] = json!(2);
        doc["api_key"] = json!("KEEP_ME");
        doc["configs"][2]["tab_batch"]["unknown_extra"] = json!({"x": 1});
        doc["configs"][2]["tab_remote"]["remote_view_toggle"] = json!(1);
        doc["configs"][5] = json!({"tab_batch": {"container": ".mp4"}});
        ensure_config_shape(&mut doc);
        let mut form = FormState::from_config(&doc);
        assert_eq!(form.worker_instance_number, "4");
        form.source_path = "D:\\Videos".into();
        form.move_corrupt_files_toggle = true;
        form.worker_instance_number = "8".into();
        form.preset_option_text = "ignored".into();
        form.apply_to_config(&mut doc);
        save(&paths, &doc).unwrap();

        let text = std::fs::read_to_string(&paths.config_file).unwrap();
        assert!(!text.contains('\n'), "config must stay single-line JSON");

        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back["selected_config"], json!(2));
        assert_eq!(back["api_key"], json!("KEEP_ME"));
        assert_eq!(back["configs"][2]["tab_batch"]["unknown_extra"]["x"], json!(1));
        assert_eq!(back["configs"][2]["tab_remote"]["remote_view_toggle"], json!(1));
        assert_eq!(back["configs"][2]["tab_batch"]["path"]["source_path"], json!("D:\\Videos"));
        assert_eq!(back["configs"][2]["tab_health"]["move_corrupt_files_toggle"], json!(1));
        assert_eq!(back["configs"][2]["tab_system"]["worker_instance_number"], json!("8"));
        assert_eq!(back["configs"][5]["tab_batch"]["container"], json!(".mp4"));
        let loaded = load(&paths);
        assert!(loaded.alert.is_none());
        assert_eq!(loaded.form.source_path, "D:\\Videos");
        assert_eq!(loaded.form.worker_instance_number, "8");
        assert!(loaded.form.move_corrupt_files_toggle);
    }

    #[test]
    fn auto_toggle_defaults_true_when_absent_and_persists_when_set() {
        let mut doc = default_doc();
        let slot = &mut doc["configs"][0]["tab_batch"]["advanced"];
        slot.as_object_mut().unwrap().remove("auto_hw_decoding_toggle");
        slot["auto_deinterlace_toggle"] = json!(0);
        let mut form = FormState::from_config(&doc);
        assert!(form.auto_hw_decoding_toggle);
        assert!(!form.auto_deinterlace_toggle);
        form.auto_hw_decoding_toggle = false;
        form.apply_to_config(&mut doc);
        assert_eq!(doc["configs"][0]["tab_batch"]["advanced"]["auto_hw_decoding_toggle"], json!(0));
    }

    #[test]
    fn auto_handbrake_update_check_defaults_false_and_persists() {
        let mut doc = default_doc();
        assert!(!FormState::from_config(&doc).auto_check_handbrake_updates_toggle);
        let mut form = FormState::from_config(&doc);
        form.auto_check_handbrake_updates_toggle = true;
        form.apply_to_config(&mut doc);
        assert_eq!(doc["configs"][0]["tab_system"]["auto_check_handbrake_updates_toggle"], json!(1));
        assert!(FormState::from_config(&doc).auto_check_handbrake_updates_toggle);
    }

    #[test]
    fn slot_index_accepts_number_and_string_and_clamps() {
        assert_eq!(slot_index(&json!({"selected_config": 3})), 3);
        assert_eq!(slot_index(&json!({"selected_config": "7"})), 7);
        assert_eq!(slot_index(&json!({"selected_config": 99})), 9);
        assert_eq!(slot_index(&json!({})), 0);
    }

    #[test]
    fn empty_configs_are_padded_to_ten_slots_with_shape() {
        let mut doc = json!({"selected_config": 0, "configs": [{}]});
        ensure_config_shape(&mut doc);
        let configs = doc["configs"].as_array().unwrap();
        assert_eq!(configs.len(), 10);
        assert!(configs[9]["tab_batch"]["advanced"].is_object());
        assert!(configs[0]["tab_remote"].is_object());
        assert_eq!(doc["lang"], json!("zh-CN"));
    }

    #[test]
    fn language_normalization_and_update_preserve_other_fields() {
        assert_eq!(normalize_lang("zh-CN"), "zh-CN");
        assert_eq!(normalize_lang("zh"), "zh-CN");
        assert_eq!(normalize_lang("zh-TW"), "zh-CN");
        assert_eq!(normalize_lang("en"), "en");
        assert_eq!(normalize_lang("fr"), "en");
        let mut doc = default_doc();
        doc["api_key"] = json!("KEEP");
        assert_eq!(lang(&doc), "zh-CN");
        assert_eq!(set_lang(&mut doc, "en"), "en");
        assert_eq!(doc["lang"], json!("en"));
        assert_eq!(doc["api_key"], json!("KEEP"));
        assert_eq!(lang(&doc), "en");
        assert_eq!(set_lang(&mut doc, "zh-CN"), "zh-CN");
        assert_eq!(doc["lang"], json!("zh-CN"));
    }

    #[test]
    fn peek_lang_reads_existing_file_and_defaults_when_missing() {
        let (_d, paths) = temp_paths();
        assert_eq!(peek_lang(&paths), detect_system_lang());
        let mut doc = default_doc();
        doc["lang"] = json!("en");
        save(&paths, &doc).unwrap();
        assert_eq!(peek_lang(&paths), "en");
    }
}
