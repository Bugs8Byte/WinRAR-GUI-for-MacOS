//! All user settings: model, load/save (key=value file) and the process-wide switches that
//! free functions need (temp folder, size format, extra archive extensions ...).

use crate::rar::{self, AddOptions};
use crate::style::UiStyle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::RwLock;

#[derive(Clone)]
pub struct Settings {
    // ---- Interface
    pub theme: u8, // 0 system, 1 light, 2 dark
    pub style: UiStyle,
    pub toolbar_small: bool,
    pub toolbar_text: bool,
    pub show_hidden: bool,
    pub wizard_on_start: bool,
    pub sound: bool,
    pub always_on_top: bool,
    pub full_title: bool,
    pub dock_progress: bool,
    pub history: bool,
    pub show_comment: bool,
    pub comment_wrap: bool,
    // ---- System
    pub low_priority: bool,
    pub threads: u32,
    pub log_errors: bool,
    pub log_limit_kb: u32,
    // ---- Compression
    pub profile: AddOptions,
    pub volume_sizes: String, // one per line
    pub open_as_archive: String,
    pub user_exts: String,
    // ---- Paths
    pub temp_dir: String,
    pub startup_dir: String,
    pub restore_last: bool,
    pub last_dir: String,
    pub default_archive_dir: String,
    pub default_extract_dir: String,
    pub append_name: bool,
    // ---- File list
    pub list_mode: bool,
    pub grid_lines: bool,
    pub single_click: bool,
    pub archives_first: bool,
    pub show_seconds: bool,
    pub exact_sizes: bool,
    pub columns: u32, // bit0 size, bit1 packed, bit2 type, bit3 modified, bit4 crc
    pub font_size: f32, // 0 = default
    // ---- Viewer
    pub viewer_type: u8, // 0 internal, 1 external, 2 associated, 3 ask
    pub viewer_wrap: bool,
    pub viewer_autodetect: bool,
    pub external_viewer: String,
    // ---- Security
    pub exclude_on: bool,
    pub exclude_types: String,
    pub quarantine_mode: u8, // 0 never, 1 executables and installers, 2 always
    pub quarantine_patterns: String,
    pub wipe_temp: bool,
    // ---- Integration
    pub qa_mask: u32,
    /// app that owned a file type before WinRAR took it over: "RAR=com.x;ZIP=com.y"
    pub assoc_prev: String,
    // ---- Themes
    pub theme_name: String,
    pub theme_archive_icons: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: 0, style: UiStyle::Classic, toolbar_small: false, toolbar_text: true, show_hidden: false,
            wizard_on_start: false, sound: true, always_on_top: false, full_title: false, dock_progress: true,
            history: true, show_comment: true, comment_wrap: false,
            low_priority: false, threads: 0, log_errors: false, log_limit_kb: 1000,
            profile: AddOptions::default(),
            volume_sizes: "1.44 MB\n100 MB\n650 MB\n700 MB\n4.7 GB".into(),
            open_as_archive: "*.sfx".into(), user_exts: String::new(),
            temp_dir: String::new(), startup_dir: String::new(), restore_last: true, last_dir: String::new(),
            default_archive_dir: String::new(), default_extract_dir: String::new(), append_name: true,
            list_mode: false, grid_lines: false, single_click: false, archives_first: true, show_seconds: false,
            exact_sizes: true, columns: 0b11111, font_size: 0.0,
            viewer_type: 0, viewer_wrap: true, viewer_autodetect: true, external_viewer: String::new(),
            exclude_on: false, exclude_types: "*.exe *.com *.pif *.scr *.bat *.cmd *.lnk".into(),
            quarantine_mode: 1,
            quarantine_patterns: "*.app *.command *.sh *.pkg *.dmg *.jar *.workflow *.terminal *.scpt *.exe *.bat *.cmd *.msi *.pif *.scr *.lnk *.doc *.docx *.docm *.xls *.xlsx *.xlsm *.ppt *.pptx *.pptm".into(),
            wipe_temp: false,
            qa_mask: 0b11111, assoc_prev: String::new(),
            theme_name: String::new(), theme_archive_icons: true,
        }
    }
}

pub fn config_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/winrar-rs")
}

fn file() -> PathBuf { config_dir().join("settings.txt") }

fn esc(s: &str) -> String { s.replace('\\', "\\\\").replace('\n', "\\n") }
fn unesc(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() { Some('n') => out.push('\n'), Some(o) => out.push(o), None => {} }
        } else { out.push(c); }
    }
    out
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings::default();
        let Ok(text) = std::fs::read_to_string(file()) else { return s };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = unesc(v);
            let b = |v: &str| v.trim() == "1";
            let n = |v: &str| v.trim().parse::<u32>().unwrap_or(0);
            let p = &mut s.profile;
            match k.trim() {
                "theme" => s.theme = n(&v) as u8,
                "style" => s.style = UiStyle::from_key(&v),
                "toolbar_small" => s.toolbar_small = b(&v),
                "toolbar_text" => s.toolbar_text = b(&v),
                "hidden" => s.show_hidden = b(&v),
                "wizard_on_start" => s.wizard_on_start = b(&v),
                "sound" => s.sound = b(&v),
                "always_on_top" => s.always_on_top = b(&v),
                "full_title" => s.full_title = b(&v),
                "dock_progress" => s.dock_progress = b(&v),
                "history" => s.history = b(&v),
                "show_comment" => s.show_comment = b(&v),
                "comment_wrap" => s.comment_wrap = b(&v),
                "low_priority" => s.low_priority = b(&v),
                "threads" => s.threads = n(&v),
                "log_errors" => s.log_errors = b(&v),
                "log_limit_kb" => s.log_limit_kb = n(&v).max(10),
                "volume_sizes" => s.volume_sizes = v.clone(),
                "open_as_archive" => s.open_as_archive = v.clone(),
                "user_exts" => s.user_exts = v.clone(),
                "temp_dir" => s.temp_dir = v.clone(),
                "startup_dir" => s.startup_dir = v.clone(),
                "restore_last" => s.restore_last = b(&v),
                "last_dir" => s.last_dir = v.clone(),
                "default_archive_dir" => s.default_archive_dir = v.clone(),
                "default_extract_dir" => s.default_extract_dir = v.clone(),
                "append_name" => s.append_name = b(&v),
                "list_mode" => s.list_mode = b(&v),
                "grid_lines" => s.grid_lines = b(&v),
                "single_click" => s.single_click = b(&v),
                "archives_first" => s.archives_first = b(&v),
                "show_seconds" => s.show_seconds = b(&v),
                "exact_sizes" => s.exact_sizes = b(&v),
                "columns" => s.columns = n(&v),
                "font_size" => s.font_size = v.trim().parse().unwrap_or(0.0),
                "viewer_type" => s.viewer_type = n(&v) as u8,
                "viewer_wrap" => s.viewer_wrap = b(&v),
                "viewer_autodetect" => s.viewer_autodetect = b(&v),
                "external_viewer" => s.external_viewer = v.clone(),
                "exclude_on" => s.exclude_on = b(&v),
                "exclude_types" => s.exclude_types = v.clone(),
                "quarantine_mode" => s.quarantine_mode = n(&v) as u8,
                "quarantine_patterns" => s.quarantine_patterns = v.clone(),
                "wipe_temp" => s.wipe_temp = b(&v),
                "qa_mask" => s.qa_mask = n(&v),
                "assoc_prev" => s.assoc_prev = v.clone(),
                "theme_name" => s.theme_name = v.clone(),
                "theme_archive_icons" => s.theme_archive_icons = b(&v),
                "p.format" => p.format = n(&v) as usize,
                "p.method" => p.method = (n(&v) as usize).min(5),
                "p.dict" => p.dict = (n(&v) as usize).min(rar::DICTS.len()),
                "p.mode" => p.mode = (n(&v) as usize).min(3),
                "p.solid" => p.solid = b(&v),
                "p.recovery" => p.recovery = b(&v),
                "p.recovery_pct" => p.recovery_pct = v.clone(),
                "p.lock" => p.lock = b(&v),
                "p.test" => p.test = b(&v),
                "p.sym_links" => p.sym_links = b(&v),
                "p.owner" => p.owner = b(&v),
                "p.keep_time" => p.keep_time = b(&v),
                "p.latest_time" => p.latest_time = b(&v),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let p = file();
        if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
        let b = |x: bool| if x { 1 } else { 0 };
        let o = &self.profile;
        let lines: Vec<(String, String)> = vec![
            ("theme".into(), self.theme.to_string()), ("style".into(), self.style.key().into()),
            ("toolbar_small".into(), b(self.toolbar_small).to_string()), ("toolbar_text".into(), b(self.toolbar_text).to_string()),
            ("hidden".into(), b(self.show_hidden).to_string()), ("wizard_on_start".into(), b(self.wizard_on_start).to_string()),
            ("sound".into(), b(self.sound).to_string()), ("always_on_top".into(), b(self.always_on_top).to_string()),
            ("full_title".into(), b(self.full_title).to_string()), ("dock_progress".into(), b(self.dock_progress).to_string()),
            ("history".into(), b(self.history).to_string()), ("show_comment".into(), b(self.show_comment).to_string()),
            ("comment_wrap".into(), b(self.comment_wrap).to_string()), ("low_priority".into(), b(self.low_priority).to_string()),
            ("threads".into(), self.threads.to_string()), ("log_errors".into(), b(self.log_errors).to_string()),
            ("log_limit_kb".into(), self.log_limit_kb.to_string()), ("volume_sizes".into(), self.volume_sizes.clone()),
            ("open_as_archive".into(), self.open_as_archive.clone()), ("user_exts".into(), self.user_exts.clone()),
            ("temp_dir".into(), self.temp_dir.clone()), ("startup_dir".into(), self.startup_dir.clone()),
            ("restore_last".into(), b(self.restore_last).to_string()), ("last_dir".into(), self.last_dir.clone()),
            ("default_archive_dir".into(), self.default_archive_dir.clone()),
            ("default_extract_dir".into(), self.default_extract_dir.clone()),
            ("append_name".into(), b(self.append_name).to_string()), ("list_mode".into(), b(self.list_mode).to_string()),
            ("grid_lines".into(), b(self.grid_lines).to_string()), ("single_click".into(), b(self.single_click).to_string()),
            ("archives_first".into(), b(self.archives_first).to_string()), ("show_seconds".into(), b(self.show_seconds).to_string()),
            ("exact_sizes".into(), b(self.exact_sizes).to_string()), ("columns".into(), self.columns.to_string()),
            ("font_size".into(), self.font_size.to_string()), ("viewer_type".into(), self.viewer_type.to_string()),
            ("viewer_wrap".into(), b(self.viewer_wrap).to_string()), ("viewer_autodetect".into(), b(self.viewer_autodetect).to_string()),
            ("external_viewer".into(), self.external_viewer.clone()), ("exclude_on".into(), b(self.exclude_on).to_string()),
            ("exclude_types".into(), self.exclude_types.clone()), ("quarantine_mode".into(), self.quarantine_mode.to_string()),
            ("quarantine_patterns".into(), self.quarantine_patterns.clone()), ("wipe_temp".into(), b(self.wipe_temp).to_string()),
            ("qa_mask".into(), self.qa_mask.to_string()), ("assoc_prev".into(), self.assoc_prev.clone()), ("theme_name".into(), self.theme_name.clone()),
            ("theme_archive_icons".into(), b(self.theme_archive_icons).to_string()),
            ("p.format".into(), o.format.to_string()), ("p.method".into(), o.method.to_string()),
            ("p.dict".into(), o.dict.to_string()), ("p.mode".into(), o.mode.to_string()),
            ("p.solid".into(), b(o.solid).to_string()), ("p.recovery".into(), b(o.recovery).to_string()),
            ("p.recovery_pct".into(), o.recovery_pct.clone()), ("p.lock".into(), b(o.lock).to_string()),
            ("p.test".into(), b(o.test).to_string()), ("p.sym_links".into(), b(o.sym_links).to_string()),
            ("p.owner".into(), b(o.owner).to_string()), ("p.keep_time".into(), b(o.keep_time).to_string()),
            ("p.latest_time".into(), b(o.latest_time).to_string()),
        ];
        let text: String = lines.iter().map(|(k, v)| format!("{k}={}\n", esc(v))).collect();
        let _ = std::fs::write(p, text);
    }

    /// Pushes everything that free functions read into process-wide switches.
    pub fn apply_globals(&self) {
        ARCHIVES_FIRST.store(self.archives_first, Ordering::Relaxed);
        EXACT_SIZES.store(self.exact_sizes, Ordering::Relaxed);
        FONT_BITS.store(self.font_size.to_bits(), Ordering::Relaxed);
        rar::SHOW_SECONDS.store(self.show_seconds, Ordering::Relaxed);
        rar::LOW_PRIORITY.store(self.low_priority, Ordering::Relaxed);
        rar::THREADS.store(self.threads, Ordering::Relaxed);
        *rar::EXCLUDES.write().unwrap() = if self.exclude_on { words(&self.exclude_types) } else { vec![] };
        *TEMP.write().unwrap() = self.temp_dir.clone();
        *EXTRA_EXTS.write().unwrap() = words(&format!("{} {}", self.open_as_archive, self.user_exts))
            .into_iter().map(|w| w.trim_start_matches("*.").trim_start_matches('.').to_lowercase()).filter(|w| !w.is_empty()).collect();
        *VOLUMES.write().unwrap() = self.volume_sizes.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    }
}

/// "*.exe *.com" -> ["*.exe", "*.com"]
pub fn words(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|w| !w.is_empty()).map(|w| w.to_string()).collect()
}

/// Simple `*.ext` / `name*` matcher used for the security patterns.
pub fn pattern_match(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_lowercase(), name.to_lowercase());
    if let Some(ext) = p.strip_prefix("*.") { return n.ends_with(&format!(".{ext}")); }
    if let Some(prefix) = p.strip_suffix('*') { return n.starts_with(prefix); }
    p == n
}

// ---------------------------------------------------------------- process-wide switches

pub static ARCHIVES_FIRST: AtomicBool = AtomicBool::new(true);
pub static EXACT_SIZES: AtomicBool = AtomicBool::new(true);
pub static FONT_BITS: AtomicU32 = AtomicU32::new(0);
static TEMP: RwLock<String> = RwLock::new(String::new());
static EXTRA_EXTS: RwLock<Vec<String>> = RwLock::new(Vec::new());
static VOLUMES: RwLock<Vec<String>> = RwLock::new(Vec::new());

pub fn font_size() -> f32 { f32::from_bits(FONT_BITS.load(Ordering::Relaxed)) }

/// Folder for temporary files (view / drag and drop / new folder).
pub fn temp_root() -> PathBuf {
    let t = TEMP.read().unwrap().clone();
    if !t.trim().is_empty() && Path::new(&t).is_dir() { PathBuf::from(t) } else { std::env::temp_dir() }
}

pub fn is_extra_archive_ext(ext: &str) -> bool {
    let e = ext.to_lowercase();
    EXTRA_EXTS.read().unwrap().iter().any(|x| *x == e)
}

pub fn volume_sizes() -> Vec<String> { VOLUMES.read().unwrap().clone() }

/// Human readable size: "1.2 MB".
pub fn human_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 { v /= 1024.0; u += 1; }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", UNITS[u]) }
}

/// Appends a failed job's output to ~/Library/Logs/winrar-rs.log (trimmed to the configured size).
pub fn log_error(limit_kb: u32, title: &str, text: &str) {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let path = home.join("Library/Logs/winrar-rs.log");
    if let Some(d) = path.parent() { let _ = std::fs::create_dir_all(d); }
    let mut content = std::fs::read_to_string(&path).unwrap_or_default();
    content.push_str(&format!("=== {title} ===\n{}\n\n", text.trim()));
    let limit = (limit_kb.max(10) as usize) * 1024;
    if content.len() > limit {
        let mut cut = content.len() - limit;
        while !content.is_char_boundary(cut) { cut += 1; }
        content = content[cut..].to_string();
    }
    let _ = std::fs::write(path, content);
}

pub fn log_path() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Library/Logs/winrar-rs.log")
}


impl Settings {
    pub fn assoc_prev_get(&self, ext: &str) -> Option<String> {
        self.assoc_prev.split(';').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == ext).map(|(_, v)| v.to_string())
    }
    pub fn assoc_prev_set(&mut self, ext: &str, bundle: &str) {
        self.assoc_prev_remove(ext);
        if !self.assoc_prev.is_empty() { self.assoc_prev.push(';'); }
        self.assoc_prev.push_str(&format!("{ext}={bundle}"));
    }
    pub fn assoc_prev_remove(&mut self, ext: &str) {
        self.assoc_prev = self.assoc_prev.split(';').filter(|kv| !kv.starts_with(&format!("{ext}="))).collect::<Vec<_>>().join(";");
    }
}
