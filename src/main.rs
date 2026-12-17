mod drag_out;
mod open_files;
mod macos;
mod rar;
mod rtl;
mod settings;
mod settings_ui;
mod theme;
mod style;
mod wizard;

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use settings::Settings;
use style::UiStyle;

const MISSING_TOOLS: &str = "The RARLAB command-line tools were not found.\n\n\
Download \"RAR for macOS\" from https://www.rarlab.com/download.htm and copy `rar` and `unrar` \
to /usr/local/bin (or /opt/homebrew/bin, ~/rar, or next to this app).\n\n\
You can also point to them with the WINRAR_RS_RAR / WINRAR_RS_UNRAR environment variables.";

// ------------------------------------------------------------------ data

#[derive(Clone)]
struct Row {
    name: String,
    full: String,
    is_dir: bool,
    size: u64,
    packed: u64,
    kind: String,
    modified: String,
    crc: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Col { Name, Size, Packed, Kind, Modified, Crc }

impl Col {
    fn title(self) -> &'static str {
        match self {
            Col::Name => "Name", Col::Size => "Size", Col::Packed => "Packed", Col::Kind => "Type",
            Col::Modified => "Modified", Col::Crc => "CRC32",
        }
    }
}

struct OpenArchive {
    path: PathBuf,
    entries: Vec<rar::Entry>,
    inner: String,
    password: Option<String>,
    comment: Option<String>,
}

enum Post { ReloadFs, ReloadArchive, OpenFile(PathBuf) }

#[derive(Clone, Default)]
struct JobInfo {
    verb: String,
    subject: String,
    dest: String,
    /// number of files expected (0 = unknown)
    expected: usize,
    /// download-quarantine value + extracted paths to flag after a successful extraction
    quarantine: Option<(String, Vec<PathBuf>)>,
}

impl JobInfo {
    fn plain(title: &str) -> Self { JobInfo { verb: title.into(), ..Default::default() } }
}

struct Queued {
    title: String,
    cmd: rar::Cmd,
    post: Post,
    show_output: bool,
    info: JobInfo,
}

struct Job {
    title: String,
    running: rar::Running,
    post: Post,
    show_output: bool,
    info: JobInfo,
    started: Instant,
    paused_since: Option<Instant>,
    paused_total: Duration,
    pct: u8,
    file: String,
    done: usize,
    background: bool,
}

impl Job {
    fn elapsed(&self) -> Duration {
        let mut e = self.started.elapsed().saturating_sub(self.paused_total);
        if let Some(t) = self.paused_since { e = e.saturating_sub(t.elapsed()); }
        e
    }
    fn total_frac(&self) -> f32 {
        let f = self.pct as f32 / 100.0;
        if self.info.expected > 0 { ((self.done.saturating_sub(0)) as f32 + f).min(self.info.expected as f32) / self.info.expected as f32 } else { f }
    }
}

enum Cli { Add, AddNamed, Extract, ExtractHere, ExtractTo }
struct Startup { cli: Cli, paths: Vec<PathBuf> }

fn parse_cli() -> Option<Startup> {
    let mut a = std::env::args().skip(1);
    let cli = match a.next()?.as_str() {
        "--add" => Cli::Add,
        "--add-named" => Cli::AddNamed,
        "--extract" => Cli::Extract,
        "--extract-here" => Cli::ExtractHere,
        "--extract-to" => Cli::ExtractTo,
        _ => return None,
    };
    Some(Startup { cli, paths: a.map(PathBuf::from).collect() })
}

fn count_files(cwd: &Path, names: &[String]) -> usize {
    fn walk(p: &Path, n: &mut usize) {
        if *n > 200_000 { return; }
        if p.is_dir() {
            if let Ok(rd) = std::fs::read_dir(p) { for e in rd.flatten() { walk(&e.path(), n); } }
        } else { *n += 1; }
    }
    let mut n = 0;
    for name in names { walk(&cwd.join(name), &mut n); }
    n
}

/// Plans how items from arbitrary folders are stored. Items are grouped per source folder and stored by
/// name at the archive root; when a name is already taken by an item from an earlier folder, the clashing
/// items are stored in a subfolder named after their source folder ("Documents", "Documents (2)", ...),
/// so nothing is ever overwritten.
fn plan_groups(paths: &[PathBuf]) -> Vec<AddGroup> {
    // 1. per-folder lists, in order of first appearance
    let mut folders: Vec<(PathBuf, Vec<String>)> = vec![];
    for p in paths {
        let parent = p.parent().unwrap_or(Path::new("/")).to_path_buf();
        let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_string()) else { continue };
        match folders.iter_mut().find(|(d, _)| *d == parent) {
            Some((_, names)) => { if !names.contains(&name) { names.push(name) } }
            None => folders.push((parent, vec![name])),
        }
    }
    // 2. resolve clashes (case-insensitive, like the default macOS file system)
    let mut taken: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out: Vec<AddGroup> = vec![];
    for (cwd, names) in folders {
        let (ok, clash): (Vec<String>, Vec<String>) = names.into_iter().partition(|n| !taken.contains(&n.to_lowercase()));
        if !ok.is_empty() {
            for n in &ok { taken.insert(n.to_lowercase()); }
            out.push(AddGroup { cwd: cwd.clone(), names: ok, prefix: String::new() });
        }
        if !clash.is_empty() {
            let base = cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Folder".into());
            let mut prefix = base.clone();
            let mut n = 1;
            while taken.contains(&prefix.to_lowercase()) {
                n += 1;
                prefix = format!("{base} ({n})");
            }
            taken.insert(prefix.to_lowercase());
            out.push(AddGroup { cwd, names: clash, prefix });
        }
    }
    out
}

fn is_rar_file(name: &str) -> bool {
    let e = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    e == "rar" || e == "rev" || (e.len() == 3 && e.starts_with('r') && e[1..].chars().all(|c| c.is_ascii_digit()))
}

/// Windows-style default icons: folder, generic file, RAR archive, ZIP/7z/other archive.
fn icon_for(is_dir: bool, name: &str) -> egui::ImageSource<'static> {
    if is_dir {
        theme::image("Folder.png", egui::include_image!("../assets/icons/folder.png"))
    } else if is_rar_file(name) {
        theme::archive_image("RAR.png", egui::include_image!("../assets/icons/archive.png"))
    } else if is_archive(Path::new(name)) {
        egui::include_image!("../assets/icons/zip.png")
    } else {
        theme::image("File.png", egui::include_image!("../assets/icons/file.png"))
    }
}

/// Width (points) of the context menu currently being drawn, shared by `menu_entry`.
static MENU_W: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x4380_0000); // 256.0

fn menu_width() -> f32 { f32::from_bits(MENU_W.load(std::sync::atomic::Ordering::Relaxed)) }
fn set_menu_width(w: f32) { MENU_W.store(w.to_bits(), std::sync::atomic::Ordering::Relaxed); }

#[derive(Clone, Copy, PartialEq)]
enum RowKind { ArchiveFile, PlainFile, Folder, InArcFile, InArcFolder }

/// One row of a WinRAR-style context menu: label (accelerator letter underlined), shortcut text on the right.
/// Pressing the underlined letter while the menu is open also triggers the entry.
fn menu_entry(ui: &mut egui::Ui, label: &str, shortcut: &str, mn: Option<usize>, enabled: bool, checked: bool, show_ul: bool) -> bool {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(menu_width(), 24.0),
        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
    );
    if ui.is_rect_visible(rect) {
        if enabled && resp.hovered() {
            ui.painter().rect_filled(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        if checked {
            ui.painter().text(egui::pos2(rect.left() + 10.0, rect.center().y), egui::Align2::LEFT_CENTER, "✓", font.clone(), color);
        }
        let mut job = egui::text::LayoutJob::default();
        for (i, c) in label.chars().enumerate() {
            let underline = if show_ul && Some(i) == mn { egui::Stroke::new(1.0, color) } else { egui::Stroke::NONE };
            job.append(&c.to_string(), 0.0, egui::TextFormat { font_id: font.clone(), color, underline, ..Default::default() });
        }
        let galley = ui.painter().layout_job(job);
        let pos = egui::pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, color);
        if !shortcut.is_empty() {
            ui.painter().text(egui::pos2(rect.right() - 12.0, rect.center().y), egui::Align2::RIGHT_CENTER, shortcut, font, color);
        }
    }
    let mut hit = enabled && resp.clicked();
    if enabled {
        if let Some(ch) = mn.and_then(|i| label.chars().nth(i)) {
            if let Some(k) = egui::Key::from_name(&ch.to_uppercase().to_string()) {
                if ui.input(|inp| inp.key_pressed(k) && !inp.modifiers.any()) { hit = true; }
            }
        }
    }
    if hit { ui.close_menu(); }
    hit
}

/// The right-click menu of the original WinRAR. Returns the id of the chosen command (handled by `App::handle`).
fn row_context_menu(ui: &mut egui::Ui, kind: RowKind, single: bool, sort: (Col, bool), list_mode: bool, ul: bool) -> Option<&'static str> {
    let in_arc = matches!(kind, RowKind::InArcFile | RowKind::InArcFolder);
    // archive menus have the long "Extract without confirmation  Alt+W" row; the others can be narrower
    let main_w = if matches!(kind, RowKind::ArchiveFile) || in_arc { 292.0 } else { 262.0 };
    set_menu_width(main_w);
    ui.set_min_width(main_w);
    let mut act: Option<&'static str> = None;

    // --- group 1: how to open the item
    match kind {
        RowKind::ArchiveFile => {
            if menu_entry(ui, "Show archive contents", "Ctrl+PgDn", None, single, false, ul) { act = Some("ctx_show"); }
            if menu_entry(ui, "Open in internal viewer", "Ctrl+Q", None, single, false, ul) { act = Some("ctx_internal"); }
        }
        RowKind::PlainFile | RowKind::InArcFile => {
            if menu_entry(ui, "Open in associated application", "", None, single, false, ul) { act = Some("ctx_open"); }
        }
        RowKind::Folder | RowKind::InArcFolder => {
            if menu_entry(ui, "Open", "", None, single, false, ul) { act = Some("ctx_open"); }
        }
    }
    ui.separator();

    // --- group 2: selection and clipboard
    if menu_entry(ui, "Select all", "Ctrl+A", Some(7), true, false, ul) { act = Some("select_all"); }
    if menu_entry(ui, "Copy files to clipboard", "Ctrl+C", Some(0), true, false, ul) { act = Some("copy_files"); }
    if menu_entry(ui, "Copy full names to clipboard", "", Some(10), true, false, ul) { act = Some("copy_path"); }
    ui.separator();

    // --- group 3: archiving commands
    if menu_entry(ui, "Add files to archive", "Alt+A", Some(1), true, false, ul) { act = Some("add"); }
    if matches!(kind, RowKind::ArchiveFile) || in_arc {
        if menu_entry(ui, "Extract to a specified folder", "Alt+E", Some(0), true, false, ul) { act = Some("extract_to"); }
        if menu_entry(ui, "Extract without confirmation", "Alt+W", Some(8), true, false, ul) { act = Some("extract_here"); }
    }
    if menu_entry(ui, "Delete files", "Del", Some(2), true, false, ul) { act = Some("delete"); }
    let can_view = single && matches!(kind, RowKind::PlainFile | RowKind::ArchiveFile | RowKind::InArcFile);
    if menu_entry(ui, "View file", "Alt+V", Some(0), can_view, false, ul) { act = Some("view_file"); }
    ui.separator();

    // --- group 4: folder, rename, view, sort
    if menu_entry(ui, "Create a new folder", "", Some(1), true, false, ul) { act = Some("new_folder"); }
    if menu_entry(ui, "Rename", "", Some(4), single, false, ul) { act = Some("rename"); }
    let sub_font = egui::TextStyle::Body.resolve(ui.style());
    let sub_color = ui.visuals().text_color();
    let sub_label = |text: &str, idx: usize| {
        let (font, color) = (sub_font.clone(), sub_color);
        let mut job = egui::text::LayoutJob::default();
        for (i, c) in text.chars().enumerate() {
            let underline = if ul && i == idx { egui::Stroke::new(1.0, color) } else { egui::Stroke::NONE };
            job.append(&c.to_string(), 0.0, egui::TextFormat { font_id: font.clone(), color, underline, ..Default::default() });
        }
        job
    };
    ui.scope(|ui| {
        // same left indent / row height as the other entries
        ui.spacing_mut().button_padding = egui::vec2(30.0, 4.0);
        ui.spacing_mut().interact_size.y = 24.0;
    let view_label = sub_label("View as", 1);
    ui.menu_button(view_label, |ui| {
        set_menu_width(150.0);
        ui.set_min_width(150.0);
        if menu_entry(ui, "Details", "", Some(0), true, !list_mode, ul) { act = Some("view_details"); }
        if menu_entry(ui, "List", "", Some(0), true, list_mode, ul) { act = Some("view_list"); }
    });
    let sort_label = sub_label("Sort by", 0);
    ui.menu_button(sort_label, |ui| {
        set_menu_width(170.0);
        ui.set_min_width(170.0);
        let (col, asc) = sort;
        let arrow = |c: Col| if col == c { if asc { "  ▲" } else { "  ▼" } } else { "" };
        if menu_entry(ui, &format!("Name{}", arrow(Col::Name)), "", Some(0), true, col == Col::Name, ul) { act = Some("sort_name"); }
        if menu_entry(ui, &format!("Type{}", arrow(Col::Kind)), "", Some(0), true, col == Col::Kind, ul) { act = Some("sort_kind"); }
        if menu_entry(ui, &format!("Size{}", arrow(Col::Size)), "", Some(0), true, col == Col::Size, ul) { act = Some("sort_size"); }
        if in_arc && menu_entry(ui, &format!("Packed size{}", arrow(Col::Packed)), "", Some(0), true, col == Col::Packed, ul) { act = Some("sort_packed"); }
        if menu_entry(ui, &format!("Modified{}", arrow(Col::Modified)), "", Some(0), true, col == Col::Modified, ul) { act = Some("sort_mod"); }
        if in_arc && menu_entry(ui, &format!("CRC32{}", arrow(Col::Crc)), "", Some(0), true, col == Col::Crc, ul) { act = Some("sort_crc"); }
    });
    });
    act
}

/// Default archive name (without extension) for "Add to ...": the item's name, or the current folder's name.
fn default_stem(target: &[&Row], cwd_name: &str) -> String {
    if target.len() == 1 {
        let t = target[0];
        if t.is_dir { t.name.clone() } else {
            Path::new(&t.name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| t.name.clone())
        }
    } else {
        cwd_name.to_string()
    }
}

/// Shows `content` in its own native OS window (separate from the main window: it can be moved anywhere,
/// even to another screen). Call it every frame while the window should stay open.
/// Returns true when the user closed the window with its close button.
/// Like `native_window`, with a footer that is always visible at the bottom (OK / Cancel / Help rows).
/// `state` is handed to both closures, so they can share mutable data.
pub fn native_window_footer<T>(
    ctx: &egui::Context, id: &str, title: &str, size: [f32; 2], state: &mut T,
    mut footer: impl FnMut(&mut egui::Ui, &mut T), mut content: impl FnMut(&mut egui::Ui, &mut T),
) -> bool {
    if EMBED_DIALOGS.load(std::sync::atomic::Ordering::Relaxed) {
        egui::Window::new(title).id(egui::Id::new(id)).pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center()).collapsible(false).default_size(size)
            .show(ctx, |ui| { content(ui, state); ui.separator(); footer(ui, state); });
        return false;
    }
    let mut close = false;
    let builder = egui::ViewportBuilder::default().with_title(title).with_inner_size(size).with_min_inner_size([480.0, 300.0]);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(id), builder, |ctx, class| {
        if class == egui::ViewportClass::Embedded {
            egui::Window::new(title).id(egui::Id::new(id)).collapsible(false).default_size(size)
                .show(ctx, |ui| { content(ui, state); ui.separator(); footer(ui, state); });
        } else {
            // fixed height: a footer with a right-to-left layout would otherwise grow to fill the whole window
            egui::TopBottomPanel::bottom(egui::Id::new(id).with("footer")).exact_height(50.0).show(ctx, |ui| {
                ui.add_space(6.0);
                footer(ui, state);
            });
            egui::CentralPanel::default().show(ctx, |ui| content(ui, state));
            if ctx.input(|i| i.viewport().close_requested()) { close = true; }
        }
    });
    close
}

pub static EMBED_DIALOGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn native_window(ctx: &egui::Context, id: &str, title: &str, size: [f32; 2], mut content: impl FnMut(&mut egui::Ui)) -> bool {
    let is_about = id == "about_window";
    
    if EMBED_DIALOGS.load(std::sync::atomic::Ordering::Relaxed) {
        egui::Window::new(title)
            .id(egui::Id::new(id))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .collapsible(false)
            .resizable(!is_about)
            .default_size(size)
            .show(ctx, |ui| content(ui));
        return false;
    }
    
    let mut close = false;
    let mut builder = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_resizable(!is_about);
        
    if is_about {
        builder = builder.with_min_inner_size(size);
    } else {
        builder = builder.with_min_inner_size([480.0, 300.0]);
    }

    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(id), builder, |ctx, class| {
        if class == egui::ViewportClass::Embedded {
            egui::Window::new(title)
                .id(egui::Id::new(id))
                .collapsible(false)
                .resizable(!is_about)
                .default_size(size)
                .show(ctx, |ui| content(ui));
        } else {
            egui::CentralPanel::default().show(ctx, |ui| content(ui));
            if ctx.input(|i| i.viewport().close_requested()) { close = true; }
        }
    });
    close
}

fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

#[derive(Clone)]
struct AddDlg {
    name: String,
    base: PathBuf,
    cwd: PathBuf,
    files: Vec<String>,
    opts: rar::AddOptions,
    comment: String,
    tab: usize,
    fixed: bool,
    /// further groups, for items that live in different folders
    extra: Vec<AddGroup>,
}

/// Items taken from one source folder, stored under `prefix` inside the archive ("" = archive root).
#[derive(Clone)]
struct AddGroup {
    cwd: PathBuf,
    names: Vec<String>,
    prefix: String,
}

#[derive(Clone)]
struct ExtractDlg {
    archive: PathBuf,
    pw: Option<String>,
    opts: rar::ExtractOpts,
}

struct ThemesState {
    list: Vec<String>,
    sel: usize, // 0 = default theme, i = list[i-1]
    apply_icons: bool,
    msg: String,
}

enum Confirm { DeleteArchive(Vec<String>), DeleteFs(Vec<PathBuf>) }

enum Dlg {
    None,
    Error(String),
    Message(String),
    Output(String, String),
    About,
    Add(AddDlg),
    Extract(ExtractDlg),
    Password { path: PathBuf, pw: String },
    Confirm { msg: String, act: Confirm },
    Rename { old: String, new: String },
    Comment(String),
    Find(String),
    Settings(Box<settings_ui::SettingsState>),
    AskViewer(PathBuf),
    Favorites,
    Wizard(wizard::Wiz),
    NewFolder(String),
    Viewer(ViewerDlg),
}

enum Act { Keep, Ok, Cancel }

/// Internal viewer (Ctrl+Q / View file): text and hex views of the first megabyte of a file.
struct ViewerDlg {
    title: String,
    text_joined: String,
    wrap: bool,
    text_lines: Vec<String>,
    hex_lines: Vec<String>,
    hex: bool,
    truncated: bool,
}

fn decode_text(bytes: &[u8], auto: bool) -> String {
    if !auto { return String::from_utf8_lossy(bytes).to_string(); }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(), // legacy 8-bit text
    }
}

fn build_viewer(title: &str, bytes: &[u8], total: u64, auto: bool, wrap: bool) -> ViewerDlg {
    let text = decode_text(bytes, auto);
    let text_lines: Vec<String> = text
        .lines()
        .take(60_000)
        .map(|l| l.chars().map(|c| if c == '\t' { ' ' } else if c.is_control() { '·' } else { c }).collect())
        .collect();
    let text_joined = text_lines.join("\n");
    let hex_lines: Vec<String> = bytes
        .chunks(16)
        .enumerate()
        .map(|(i, ch)| {
            let hex: Vec<String> = ch.iter().map(|b| format!("{b:02X}")).collect();
            let ascii: String = ch.iter().map(|&b| if (32..127).contains(&b) { b as char } else { '.' }).collect();
            format!("{:08X}  {:<47}  {}", i * 16, hex.join(" "), ascii)
        })
        .collect();
    ViewerDlg { title: title.into(), text_joined, wrap, text_lines, hex_lines, hex: false, truncated: total > bytes.len() as u64 }
}

// ------------------------------------------------------------------ helpers

/// File size as exact bytes (1,234,567) or human readable (1.2 MB), per Settings > File list.
fn fmt_size(n: u64) -> String {
    if settings::EXACT_SIZES.load(std::sync::atomic::Ordering::Relaxed) { fmt_num(n) } else { settings::human_size(n) }
}

fn apply_quarantine(q: &(String, Vec<PathBuf>)) {
    for chunk in q.1.chunks(100) {
        let mut c = Command::new("/usr/bin/xattr");
        c.arg("-w").arg("com.apple.quarantine").arg(&q.0);
        for p in chunk { c.arg(p); }
        let _ = c.output();
    }
}

fn fmt_num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(c);
    }
    out
}

fn kind_of(name: &str, is_dir: bool) -> String {
    if is_dir { return "Folder".into(); }
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some(e) if !e.is_empty() => format!("{} File", e.to_uppercase()),
        _ => "File".into(),
    }
}

fn is_archive(p: &Path) -> bool {
    let e = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    matches!(e.as_str(), "rar" | "zip" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "iso" | "cab" | "arj" | "lzh" | "z" | "zst" | "rev")
        || settings::is_extra_archive_ext(&e)
        || (e.len() == 3 && e.starts_with('r') && e[1..].chars().all(|c| c.is_ascii_digit()))
}

fn fmt_time(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t)
        .format(if rar::SHOW_SECONDS.load(std::sync::atomic::Ordering::Relaxed) { "%d/%m/%Y %H:%M:%S" } else { "%d/%m/%Y %H:%M" })
        .to_string()
}

fn fs_rows(dir: &Path, hidden: bool, find: &str) -> Vec<Row> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !hidden && name.starts_with('.') { continue; }
            if !find.is_empty() && !name.to_lowercase().contains(&find.to_lowercase()) { continue; }
            let Ok(md) = e.metadata() else { continue };
            v.push(Row {
                full: e.path().to_string_lossy().to_string(),
                is_dir: md.is_dir(),
                size: if md.is_dir() { 0 } else { md.len() },
                packed: 0,
                kind: kind_of(&name, md.is_dir()),
                modified: md.modified().map(fmt_time).unwrap_or_default(),
                crc: String::new(),
                name,
            });
        }
    }
    v
}

fn archive_rows(a: &OpenArchive, find: &str) -> Vec<Row> {
    let mut dirs: BTreeMap<String, Row> = BTreeMap::new();
    let mut files = vec![];
    let prefix = if a.inner.is_empty() { String::new() } else { format!("{}/", a.inner) };
    let mk_dir = |name: &str, full: String| Row {
        name: name.into(), full, is_dir: true, size: 0, packed: 0, kind: "Folder".into(),
        modified: String::new(), crc: String::new(),
    };
    let needle = find.to_lowercase();
    for e in &a.entries {
        let name = e.name.trim_end_matches('/');
        let mk_file = |disp: &str| Row {
            name: disp.into(), full: name.into(), is_dir: false, size: e.size, packed: e.packed,
            kind: kind_of(disp, false), modified: e.modified.clone(), crc: e.crc.clone(),
        };
        if !needle.is_empty() {
            if !e.is_dir && name.to_lowercase().contains(&needle) { files.push(mk_file(name)); }
            continue;
        }
        let Some(rest) = name.strip_prefix(&prefix) else { continue };
        if rest.is_empty() { continue; }
        if let Some((first, _)) = rest.split_once('/') {
            dirs.entry(first.to_string()).or_insert_with(|| mk_dir(first, format!("{prefix}{first}")));
        } else if e.is_dir {
            dirs.entry(rest.to_string()).or_insert_with(|| mk_dir(rest, name.to_string()));
        } else {
            files.push(mk_file(rest));
        }
    }
    dirs.into_values().chain(files).collect()
}

fn sort_rows(rows: &mut [Row], col: Col, asc: bool) {
    rows.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            if settings::ARCHIVES_FIRST.load(std::sync::atomic::Ordering::Relaxed) && !a.is_dir {
                is_archive(Path::new(&b.name)).cmp(&is_archive(Path::new(&a.name)))
            } else {
                std::cmp::Ordering::Equal
            }
        }).then_with(|| {
            let o = match col {
                Col::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                Col::Size => a.size.cmp(&b.size),
                Col::Packed => a.packed.cmp(&b.packed),
                Col::Kind => a.kind.cmp(&b.kind),
                Col::Modified => a.modified.cmp(&b.modified),
                Col::Crc => a.crc.cmp(&b.crc),
            };
            if asc { o } else { o.reverse() }
        })
    });
}

fn config_file() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/winrar-rs/favorites.txt")
}

// ------------------------------------------------------------------ native menu

fn item(id: &str, text: &str, acc: Option<(Modifiers, Code)>) -> MenuItem {
    MenuItem::with_id(id, text, true, acc.map(|(m, c)| Accelerator::new(if m.is_empty() { None } else { Some(m) }, c)))
}
fn check(id: &str, text: &str, on: bool) -> CheckMenuItem {
    CheckMenuItem::with_id(id, text, true, on, None::<Accelerator>)
}
fn sep() -> PredefinedMenuItem { PredefinedMenuItem::separator() }
fn sub(title: &str, items: &[&dyn IsMenuItem]) -> Submenu { Submenu::with_items(title, true, items).unwrap() }

fn build_menu(classic_on: bool) -> (Menu, CheckMenuItem, CheckMenuItem, CheckMenuItem, CheckMenuItem) {
    let cmd = Modifiers::SUPER;
    let ca = Modifiers::SUPER | Modifiers::ALT;
    let cs = Modifiers::SUPER | Modifiers::SHIFT;
    let none = Modifiers::empty();
    let menu = Menu::new();
    let mi_toolbar = check("v_toolbar", "Toolbar", true);
    let mi_status = check("v_status", "Status Bar", true);
    let mi_classic = check("style_classic", "Classic (Windows look)", classic_on);
    let mi_macos = check("style_macos", "macOS", !classic_on);
    let style_menu = sub("Style", &[&mi_classic, &mi_macos]);

    let app = sub("WinRAR", &[
        &item("about", "About WinRAR", None), &sep(),
        &item("settings", "Settings…", Some((cmd, Code::Comma))), &sep(),
        &PredefinedMenuItem::services(None), &sep(),
        &PredefinedMenuItem::hide(None), &PredefinedMenuItem::hide_others(None),
        &PredefinedMenuItem::show_all(None), &sep(), &PredefinedMenuItem::quit(None),
    ]);
    let file = sub("File", &[
        &item("open", "Open Archive…", Some((cmd, Code::KeyO))),
        &item("close", "Close Archive", Some((cmd, Code::KeyW))),
        &sep(),
        &item("reveal", "Reveal in Finder", None),
    ]);
    let edit = sub("Edit", &[
        &item("select_all", "Select All", Some((cmd, Code::KeyA))),
        &item("deselect", "Deselect All", Some((cs, Code::KeyA))),
        &item("invert", "Invert Selection", Some((cmd, Code::KeyI))),
        &sep(),
        &item("find", "Find Files…", Some((cmd, Code::KeyF))),
        &item("clear_find", "Clear Filter", None),
    ]);
    let view = sub("View", &[
        &mi_toolbar, &mi_status, &sep(),
        &item("sort_name", "Sort by Name", None), &item("sort_size", "Sort by Size", None),
        &item("sort_kind", "Sort by Type", None), &item("sort_mod", "Sort by Modified", None), &sep(),
        &style_menu, &sep(),
        &item("up", "Go Up One Level", Some((cmd, Code::ArrowUp))),
        &item("refresh", "Refresh", Some((cmd, Code::KeyR))),
    ]);
    let commands = sub("Commands", &[
        &item("add", "Add Files to Archive…", Some((ca, Code::KeyA))),
        &item("extract_to", "Extract to Specified Folder…", Some((ca, Code::KeyE))),
        &item("extract_here", "Extract Here", None),
        &item("test", "Test Archived Files", Some((ca, Code::KeyT))),
        &item("view_file", "View File", Some((ca, Code::KeyV))),
        &item("delete", "Delete Files", Some((cmd, Code::Backspace))),
        &item("rename", "Rename File", Some((none, Code::F2))),
        &sep(),
        &item("info", "Show Information", Some((ca, Code::KeyI))),
        &item("comment", "Add Archive Comment…", Some((ca, Code::KeyM))),
        &item("protect", "Protect Archive from Damage", Some((ca, Code::KeyP))),
        &item("lock", "Lock Archive", Some((ca, Code::KeyL))),
        &item("repair", "Repair Archive", Some((ca, Code::KeyR))),
        &item("sfx", "Convert Archive to SFX", Some((ca, Code::KeyX))),
    ]);
    let tools = sub("Tools", &[
        &item("wizard", "Wizard…", Some((ca, Code::KeyW))),
        &item("bench", "Benchmark…", None),
        &item("tools_loc", "Locate RAR Tools…", None),
    ]);
    let favorites = sub("Favorites", &[
        &item("fav_add", "Add to Favorites…", Some((cmd, Code::KeyD))),
        &item("fav_org", "Organize Favorites…", None),
    ]);
    let options = sub("Options", &[&item("settings2", "Settings…", None), &item("themes", "Themes…", None)]);
    let window = sub("Window", &[&PredefinedMenuItem::minimize(None), &PredefinedMenuItem::maximize(None)]);
    let help = sub("Help", &[&item("help", "Help Topics", None), &item("web", "WinRAR Web Site", None)]);

    for s in [&app, &file, &edit, &view, &commands, &tools, &favorites, &options, &window, &help] {
        menu.append(s).unwrap();
    }
    #[cfg(target_os = "macos")]
    {
        window.set_as_windows_menu_for_nsapp();
        help.set_as_help_menu_for_nsapp();
    }
    (menu, mi_toolbar, mi_status, mi_classic, mi_macos)
}

// ------------------------------------------------------------------ app

struct App {
    tools: rar::Tools,
    cwd: PathBuf,
    archive: Option<OpenArchive>,
    rows: Vec<Row>,
    sel: BTreeSet<usize>,
    anchor: Option<usize>,
    sort: (Col, bool),
    addr: String,
    find: String,
    show_hidden: bool,
    show_toolbar: bool,
    show_status: bool,
    theme: u8,
    favorites: Vec<PathBuf>,
    dialog: Dlg,
    job: Option<Job>,
    queue: VecDeque<Queued>,
    style: UiStyle,
    applied: Option<(UiStyle, bool)>,
    cli_mode: bool,
    list_mode: bool,
    menu_rx: Receiver<String>,
    _menu: Menu,
    mi_toolbar: CheckMenuItem,
    mi_status: CheckMenuItem,
    mi_classic: CheckMenuItem,
    mi_macos: CheckMenuItem,
    cfg: Settings,
    profile_editor: Option<AddDlg>,
    themes_dlg: Option<ThemesState>,
    last_top: Option<bool>,
    last_badge: Option<String>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, startup: Option<Startup>) -> Self {
        cc.egui_ctx.set_theme(egui::ThemePreference::System); // automatic dark mode
        egui_extras::install_image_loaders(&cc.egui_ctx);
        open_files::set_ctx(&cc.egui_ctx);
        drag_out::set_ctx(&cc.egui_ctx);
        let (menu, mi_toolbar, mi_status, mi_classic, mi_macos) = build_menu(true);
        #[cfg(target_os = "macos")]
        menu.init_for_nsapp();
        let (tx, menu_rx) = channel();
        let ctx = cc.egui_ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let _ = tx.send(e.id.0.clone());
            ctx.request_repaint();
        }));
        let favorites = std::fs::read_to_string(config_file())
            .map(|s| s.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect())
            .unwrap_or_default();
        let cwd = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into());
        let mut app = App {
            tools: rar::Tools::locate(), cwd, archive: None, rows: vec![], sel: BTreeSet::new(), anchor: None,
            sort: (Col::Name, true), addr: String::new(), find: String::new(), show_hidden: false,
            show_toolbar: true, show_status: true, theme: 0, favorites, dialog: Dlg::None, job: None,
            queue: VecDeque::new(), style: UiStyle::Classic, applied: None, cli_mode: false, list_mode: false,
            menu_rx, _menu: menu, mi_toolbar, mi_status, mi_classic, mi_macos,
            cfg: Settings::default(), profile_editor: None, themes_dlg: None, last_top: None, last_badge: None,
        };
        app.load_settings(&cc.egui_ctx);
        app.sync_style_checks();
        if app.tools.rar.is_none() && app.tools.unrar.is_none() {
            app.dialog = Dlg::Error(MISSING_TOOLS.into());
        }
        // start-up folder / last working folder
        let start = [app.cfg.startup_dir.clone(), if app.cfg.restore_last { app.cfg.last_dir.clone() } else { String::new() }]
            .into_iter().map(PathBuf::from).find(|p| !p.as_os_str().is_empty() && p.is_dir());
        if let Some(p) = start { app.cwd = p; }
        app.refresh_rows();
        if let Some(st) = startup {
            app.run_startup(&cc.egui_ctx, st);
        } else if app.cfg.wizard_on_start && matches!(app.dialog, Dlg::None) {
            app.dialog = Dlg::Wizard(wizard::Wiz::default());
        }
        app
    }

    // ---------------------------------------------------------- navigation / state

    fn refresh_rows(&mut self) {
        let mut rows = match &self.archive {
            Some(a) => archive_rows(a, &self.find),
            None => fs_rows(&self.cwd, self.show_hidden, &self.find),
        };
        sort_rows(&mut rows, self.sort.0, self.sort.1);
        self.rows = rows;
        self.sel.clear();
        self.anchor = None;
        self.addr = match &self.archive {
            Some(a) if a.inner.is_empty() => a.path.to_string_lossy().to_string(),
            Some(a) => format!("{}/{}", a.path.to_string_lossy(), a.inner),
            None => self.cwd.to_string_lossy().to_string(),
        };
    }

    fn cd(&mut self, p: PathBuf) {
        if p.is_dir() {
            self.cfg.last_dir = p.to_string_lossy().to_string();
            self.cfg.save();
            self.cwd = p;
            self.find.clear();
            self.refresh_rows();
        }
    }

    fn up(&mut self) {
        if let Some(a) = &mut self.archive {
            if a.inner.is_empty() {
                self.close_archive();
            } else {
                a.inner = a.inner.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
                self.find.clear();
                self.refresh_rows();
            }
        } else if let Some(p) = self.cwd.parent() {
            self.cd(p.to_path_buf());
        }
    }

    fn close_archive(&mut self) {
        if let Some(a) = self.archive.take() {
            if let Some(p) = a.path.parent() { self.cwd = p.to_path_buf(); }
        }
        self.find.clear();
        self.refresh_rows();
    }

    fn open_path(&mut self, p: PathBuf) {
        if p.is_dir() { self.cd(p); } else { self.open_archive(p, None); }
    }

    fn open_archive(&mut self, path: PathBuf, pw: Option<String>) {
        let Some(bin) = self.tools.reader_for(&path).cloned() else {
            self.dialog = Dlg::Error(MISSING_TOOLS.into());
            return;
        };
        match rar::list(&bin, &path, &pw) {
            Ok(entries) => {
                if self.cfg.history { macos::note_recent(&path); }
                let comment = self.read_comment(&path, &pw);
                self.archive = Some(OpenArchive { path, entries, inner: String::new(), password: pw, comment });
                self.find.clear();
                self.refresh_rows();
            }
            Err(e) => {
                let l = e.to_lowercase();
                if l.contains("password") || l.contains("encrypted") {
                    self.dialog = Dlg::Password { path, pw: String::new() };
                } else {
                    self.dialog = Dlg::Error(if e.is_empty() { "Cannot open the file as archive.".into() } else { e });
                }
            }
        }
    }

    fn reload_archive(&mut self) {
        let Some(a) = &self.archive else { return };
        let (path, pw, inner) = (a.path.clone(), a.password.clone(), a.inner.clone());
        let Some(bin) = self.tools.reader_for(&path).cloned() else { return };
        match rar::list(&bin, &path, &pw) {
            Ok(entries) => {
                let comment = self.read_comment(&path, &pw);
                let a = self.archive.as_mut().unwrap();
                a.entries = entries;
                a.comment = comment;
                a.inner = inner;
                self.refresh_rows();
            }
            Err(e) => {
                self.archive = None;
                self.refresh_rows();
                self.dialog = Dlg::Error(e);
            }
        }
    }

    fn open_row(&mut self, i: usize, ctx: &egui::Context) {
        let Some(r) = self.rows.get(i).cloned() else { return };
        if let Some(a) = &mut self.archive {
            if r.is_dir {
                a.inner = r.full;
                self.find.clear();
                self.refresh_rows();
            } else {
                self.view_archive_file(&r.full, ctx);
            }
        } else if r.is_dir {
            self.cd(PathBuf::from(r.full));
        } else if is_archive(Path::new(&r.full)) {
            self.open_archive(PathBuf::from(r.full), None);
        } else {
            let _ = Command::new("open").arg(&r.full).spawn();
        }
    }

    fn selected(&self) -> Vec<Row> {
        self.sel.iter().filter_map(|&i| self.rows.get(i).cloned()).collect()
    }

    fn target_archive(&self) -> Option<(PathBuf, Option<String>)> {
        if let Some(a) = &self.archive { return Some((a.path.clone(), a.password.clone())); }
        let s = self.selected();
        if s.len() == 1 && !s[0].is_dir && is_archive(Path::new(&s[0].full)) {
            return Some((PathBuf::from(&s[0].full), None));
        }
        None
    }

    fn need_rar(&mut self) -> Option<PathBuf> {
        let r = self.tools.rar.clone();
        if r.is_none() {
            self.dialog = Dlg::Error("This operation needs the `rar` binary (unrar is read-only).\n\n".to_string() + MISSING_TOOLS);
        }
        r
    }

    // ---------------------------------------------------------- settings / style / wizard / CLI

    fn load_settings(&mut self, ctx: &egui::Context) {
        self.cfg = Settings::load();
        self.apply_cfg(ctx);
    }

    /// Copies the live view state into `cfg` and writes the settings file.
    fn save_settings(&mut self) {
        self.cfg.style = self.style;
        self.cfg.theme = self.theme;
        self.cfg.show_hidden = self.show_hidden;
        self.cfg.list_mode = self.list_mode;
        self.cfg.save();
    }

    /// Makes `cfg` take effect everywhere (look, theme images, switches used by helpers).
    fn apply_cfg(&mut self, ctx: &egui::Context) {
        self.style = self.cfg.style;
        self.theme = self.cfg.theme;
        self.show_hidden = self.cfg.show_hidden;
        self.list_mode = self.cfg.list_mode;
        self.cfg.apply_globals();
        theme::set_current(&self.cfg.theme_name, self.cfg.theme_archive_icons);
        ctx.forget_all_images();
        ctx.set_theme(match self.cfg.theme { 1 => egui::ThemePreference::Light, 2 => egui::ThemePreference::Dark, _ => egui::ThemePreference::System });
        self.applied = None;
        self.last_top = None;
        self.sync_style_checks();
        ctx.request_repaint();
    }

    fn default_extract_dest(&self, archive: &Path) -> PathBuf {
        let c = &self.cfg;
        if !c.default_extract_dir.trim().is_empty() {
            let base = PathBuf::from(c.default_extract_dir.trim());
            if c.append_name { base.join(archive.file_stem().unwrap_or_default()) } else { base }
        } else {
            archive.parent().unwrap_or(Path::new("/")).to_path_buf()
        }
    }

    /// Archive comment (`rar cw`), shown in the comment panel.
    fn read_comment(&self, path: &Path, pw: &Option<String>) -> Option<String> {
        let bin = self.tools.reader_for(path)?;
        if rar::is_tar(bin) { return None; }
        let bin = self.tools.rar.as_ref().unwrap_or(bin).clone();
        let tmp = settings::temp_root().join("winrar-rs-comment-read.txt");
        let _ = std::fs::remove_file(&tmp);
        let args = vec!["cw".to_string(), rar::pw_flag(pw), "-y".into(), "--".into(), path.to_string_lossy().to_string(), tmp.to_string_lossy().to_string()];
        let _ = rar::run(&rar::Cmd { bin, args, cwd: None });
        let text = std::fs::read(&tmp).ok().map(|b| String::from_utf8_lossy(&b).to_string());
        let _ = std::fs::remove_file(&tmp);
        text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    }

    /// Download-quarantine flag to copy onto extracted files (Settings > Security).
    fn quarantine_plan(&self, d: &ExtractDlg, entries: &[rar::Entry]) -> Option<(String, Vec<PathBuf>)> {
        let mode = self.cfg.quarantine_mode;
        if mode == 0 { return None; }
        let out = Command::new("/usr/bin/xattr").args(["-p", "com.apple.quarantine"]).arg(&d.archive).output().ok()?;
        if !out.status.success() { return None; }
        let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if val.is_empty() { return None; }
        let pats = settings::words(&self.cfg.quarantine_patterns);
        let dest = PathBuf::from(&d.opts.dest);
        let mut paths: Vec<PathBuf> = vec![];
        for e in entries {
            if !d.opts.names.is_empty() && !d.opts.names.iter().any(|n| e.name == *n || e.name.starts_with(&format!("{n}/"))) { continue; }
            let rel = if d.opts.full_paths { e.name.clone() } else { Path::new(&e.name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() };
            // an app bundle is flagged as a whole
            let comps: Vec<&str> = rel.split('/').collect();
            let target = match comps.iter().position(|c| c.to_lowercase().ends_with(".app")) {
                Some(i) => comps[..=i].join("/"),
                None => { if e.is_dir { continue; } rel.clone() }
            };
            let fname = Path::new(&target).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if mode == 2 || pats.iter().any(|p| settings::pattern_match(p, &fname)) {
                let p = dest.join(&target);
                if !paths.contains(&p) { paths.push(p); }
            }
        }
        if paths.is_empty() { None } else { Some((val, paths)) }
    }

    fn open_themes(&mut self) {
        let list = theme::list();
        let sel = list.iter().position(|n| *n == self.cfg.theme_name).map(|i| i + 1).unwrap_or(0);
        self.themes_dlg = Some(ThemesState { list, sel, apply_icons: self.cfg.theme_archive_icons, msg: String::new() });
    }

    fn sync_style_checks(&self) {
        self.mi_classic.set_checked(self.style == UiStyle::Classic);
        self.mi_macos.set_checked(self.style == UiStyle::MacOs);
    }

    fn set_style(&mut self, st: UiStyle, ctx: &egui::Context) {
        self.style = st;
        self.sync_style_checks();
        self.applied = None;
        self.save_settings();
        ctx.request_repaint();
    }

    fn finish_wizard(&mut self, ctx: &egui::Context, w: &mut wizard::Wiz) {
        match w.op {
            0 => {
                let archive = PathBuf::from(w.archive.trim());
                let mut dest = PathBuf::from(w.dest.trim());
                if w.subfolder {
                    if let Some(stem) = archive.file_stem() { dest = dest.join(stem); }
                }
                let mut opts = rar::ExtractOpts::default();
                opts.dest = dest.to_string_lossy().to_string();
                self.run_extract(ctx, ExtractDlg { archive, pw: None, opts });
            }
            1 | 2 => {
                let mut groups = plan_groups(&w.files);
                if groups.is_empty() { return; }
                let first = groups.remove(0);
                let (parent, names) = (first.cwd, first.names);
                let mut opts = self.cfg.profile.clone();
                let (name, base) = if w.op == 2 {
                    let a = PathBuf::from(w.archive.trim());
                    opts.format = if a.extension().map_or(false, |e| e.eq_ignore_ascii_case("zip")) { 2 } else { 0 };
                    (a.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                     a.parent().unwrap_or(Path::new("/")).to_path_buf())
                } else {
                    opts.format = w.format;
                    opts.method = w.method;
                    opts.sfx = w.sfx;
                    opts.recovery = w.recovery;
                    opts.password = w.password.clone();
                    (w.name.trim().to_string(), parent.clone())
                };
                self.run_add(ctx, AddDlg { name, base, cwd: parent, files: names, opts, comment: String::new(), tab: 0, fixed: false, extra: groups });
            }
            _ => {}
        }
    }

    /// Finder Quick Action entry points (`--add`, `--add-named`, `--extract`, `--extract-here`, `--extract-to`).
    fn run_startup(&mut self, ctx: &egui::Context, st: Startup) {
        self.cli_mode = true;
        EMBED_DIALOGS.store(true, std::sync::atomic::Ordering::Relaxed);
        let paths: Vec<PathBuf> = st.paths.into_iter().filter(|p| p.exists()).collect();
        let Some(first) = paths.first().cloned() else { return };
        match st.cli {
            Cli::Add | Cli::AddNamed => {
                let mut groups = plan_groups(&paths);
                if groups.is_empty() { return; }
                let total: usize = groups.iter().map(|g| g.names.len()).sum();
                let first = groups.remove(0);
                let (parent, names) = (first.cwd, first.names);
                let stem = if total == 1 {
                    Path::new(&names[0]).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                } else {
                    parent.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Archive".into())
                };
                let d = AddDlg {
                    name: format!("{stem}.rar"), base: parent.clone(), cwd: parent, files: names,
                    opts: self.cfg.profile.clone(), comment: String::new(), tab: 0, fixed: false, extra: groups,
                };
                if matches!(st.cli, Cli::AddNamed) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(560.0, 240.0)));
                    self.run_add(ctx, d);
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(640.0, 620.0)));
                    self.dialog = Dlg::Add(d);
                }
            }
            Cli::Extract => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(640.0, 420.0)));
                let mut opts = rar::ExtractOpts::default();
                opts.dest = first.parent().unwrap_or(Path::new("/")).to_string_lossy().to_string();
                self.dialog = Dlg::Extract(ExtractDlg { archive: first, pw: None, opts });
            }
            Cli::ExtractHere | Cli::ExtractTo => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(560.0, 240.0)));
                for a in paths {
                    let parent = a.parent().unwrap_or(Path::new("/")).to_path_buf();
                    let dest = if matches!(st.cli, Cli::ExtractTo) {
                        parent.join(a.file_stem().unwrap_or_default())
                    } else { parent };
                    let mut opts = rar::ExtractOpts::default();
                    opts.dest = dest.to_string_lossy().to_string();
                    self.run_extract(ctx, ExtractDlg { archive: a, pw: None, opts });
                }
            }
        }
    }

    // ---------------------------------------------------------- jobs

    fn start(&mut self, ctx: &egui::Context, title: &str, cmd: rar::Cmd, post: Post, show_output: bool) {
        self.start_ex(ctx, title, cmd, post, show_output, JobInfo::plain(title));
    }

    fn start_ex(&mut self, ctx: &egui::Context, title: &str, cmd: rar::Cmd, post: Post, show_output: bool, info: JobInfo) {
        let q = Queued { title: title.into(), cmd, post, show_output, info };
        if self.job.is_some() { self.queue.push_back(q); } else { self.begin(ctx, q); }
    }

    fn begin(&mut self, ctx: &egui::Context, q: Queued) {
        let c = ctx.clone();
        let running = rar::spawn(q.cmd, move || c.request_repaint());
        self.job = Some(Job {
            title: q.title, running, post: q.post, show_output: q.show_output, info: q.info,
            started: Instant::now(), paused_since: None, paused_total: Duration::ZERO,
            pct: 0, file: String::new(), done: 0, background: false,
        });
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let mut finished = None;
        if let Some(j) = &mut self.job {
            while let Ok(m) = j.running.rx.try_recv() {
                match m {
                    rar::Msg::Progress { pct, file, done } => {
                        j.pct = pct;
                        if !file.is_empty() { j.file = file; }
                        j.done = done;
                    }
                    rar::Msg::Done { ok, out, cancelled } => { finished = Some((ok, out, cancelled)); break; }
                }
            }
        }
        let Some((ok, out, cancelled)) = finished else { return };
        let job = self.job.take().unwrap();
        let elapsed_secs = job.elapsed().as_secs();
        if cancelled {
            self.queue.clear();
            match job.post { Post::ReloadFs => self.refresh_rows_fs(), Post::ReloadArchive => self.reload_archive(), _ => {} }
            return;
        }
        if !ok {
            self.queue.clear();
            if self.cfg.log_errors { settings::log_error(self.cfg.log_limit_kb, &job.title, &out); }
            self.dialog = Dlg::Output(format!("{} — failed", job.title), out);
            return;
        }
        match job.post {
            Post::ReloadFs => self.refresh_rows_fs(),
            Post::ReloadArchive => self.reload_archive(),
            Post::OpenFile(p) => { let _ = Command::new("open").arg(p).spawn(); }
        }
        if let Some(q) = &job.info.quarantine { apply_quarantine(q); }
        if self.cfg.sound && elapsed_secs >= 3 {
            let _ = Command::new("afplay").arg("/System/Library/Sounds/Glass.aiff").spawn();
        }
        if job.show_output {
            self.dialog = Dlg::Output(job.title, out);
        }
        if let Some(q) = self.queue.pop_front() { self.begin(ctx, q); }
    }

    /// WinRAR-style progress window. Returns true while it is on screen (it is modal).
    fn ui_progress(&mut self, ctx: &egui::Context) -> bool {
        let dark = ctx.theme() == egui::Theme::Dark;
        let st = self.style;
        let cli = self.cli_mode;
        let Some(j) = self.job.as_ref() else { return false };
        if j.background { return false; }
        let (mut bg, mut toggle_pause, mut cancel) = (false, false, false);
        let paused = j.paused_since.is_some();
        let total = j.total_frac();
        let title = format!("{}%  {} {}", (total * 100.0) as u32, j.info.verb, j.info.subject);
        let closed = native_window(ctx, "progress_window", title.trim(), [520.0, 250.0], |ui| {
                ui.set_width(470.0);
                ui.label(RichText::new(format!("{} {}", j.info.verb, j.info.subject)).strong());
                if !j.info.dest.is_empty() {
                    ui.label(format!("Destination folder  {}", j.info.dest));
                }
                ui.add_space(4.0);
                let mut f = j.file.clone();
                if f.chars().count() > 70 { f = format!("…{}", f.chars().skip(f.chars().count() - 69).collect::<String>()); }
                ui.label(if f.is_empty() { " ".to_string() } else { rtl::display(&f) });
                ui.horizontal(|ui| {
                    ui.label("Elapsed time");
                    ui.label(mmss(j.elapsed()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!("Processed  {}%", (total * 100.0) as u32));
                    });
                });
                if j.info.expected > 1 {
                    style::progress_bar(ui, st, dark, j.pct as f32 / 100.0);
                    ui.add_space(2.0);
                }
                style::progress_bar(ui, st, dark, total);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if !cli && ui.add(style::button(st, dark, "Background")).clicked() { bg = true; }
                    if ui.add(style::button(st, dark, if paused { "Continue" } else { "Pause" })).clicked() { toggle_pause = true; }
                    if ui.add(style::button(st, dark, "Cancel")).clicked() { cancel = true; }
                });
            });
        if closed && !cli { bg = true; } // closing the progress window = Background
        let j = self.job.as_mut().unwrap();
        if bg { j.background = true; }
        if toggle_pause {
            if let Some(t) = j.paused_since.take() { j.paused_total += t.elapsed(); j.running.resume(); }
            else { j.paused_since = Some(Instant::now()); j.running.pause(); }
        }
        if cancel { j.running.cancel(); }
        true
    }

    fn refresh_rows_fs(&mut self) {
        if self.archive.is_none() { self.refresh_rows(); }
    }

    // ---------------------------------------------------------- commands

    fn run_extract(&mut self, ctx: &egui::Context, d: ExtractDlg) {
        let Some(bin) = self.tools.reader_for(&d.archive).cloned() else {
            self.dialog = Dlg::Error(MISSING_TOOLS.into());
            return;
        };
        let _ = std::fs::create_dir_all(&d.opts.dest);
        let args = rar::extract_args(&bin, &d.opts, &d.archive, &d.pw);
        let listing = rar::list(&bin, &d.archive, &d.pw).unwrap_or_default();
        let expected = if d.opts.names.is_empty() { listing.iter().filter(|x| !x.is_dir).count() } else { 0 };
        let quarantine = self.quarantine_plan(&d, &listing);
        let info = JobInfo {
            verb: "Extracting from".into(),
            subject: d.archive.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            dest: d.opts.dest.clone(),
            expected,
            quarantine,
        };
        self.start_ex(ctx, "Extracting", rar::Cmd { bin, args, cwd: None }, Post::ReloadFs, false, info);
    }

    fn cmd_extract_to(&mut self, here: bool, ctx: &egui::Context) {
        let Some((archive, pw)) = self.target_archive() else {
            self.dialog = Dlg::Message("Open an archive (or select one) first.".into());
            return;
        };
        let mut opts = rar::ExtractOpts::default();
        opts.dest = self.default_extract_dest(&archive).to_string_lossy().to_string();
        if self.archive.is_some() {
            opts.names = self.selected().into_iter().map(|r| r.full).collect();
        }
        let d = ExtractDlg { archive, pw, opts };
        if here { self.run_extract(ctx, d) } else { self.dialog = Dlg::Extract(d) }
    }

    /// "Add to <name>.rar": no dialog, default options.
    fn cmd_add_named(&mut self, ctx: &egui::Context) {
        if self.archive.is_some() { return; }
        let sel = self.selected();
        if sel.is_empty() { return; }
        let paths: Vec<PathBuf> = sel.iter().map(|r| PathBuf::from(&r.full)).collect();
        let mut groups = plan_groups(&paths);
        if groups.is_empty() { return; }
        let refs: Vec<&Row> = sel.iter().collect();
        let cwd_name = self.cwd.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Archive".into());
        let stem = default_stem(&refs, &cwd_name);
        let first = groups.remove(0);
        self.run_add(ctx, AddDlg {
            name: format!("{stem}.rar"), base: first.cwd.clone(), cwd: first.cwd, files: first.names,
            opts: self.cfg.profile.clone(), comment: String::new(), tab: 0, fixed: false, extra: groups,
        });
    }

    /// "Extract to <archive name>/": into a new folder next to the archive.
    fn cmd_extract_named(&mut self, ctx: &egui::Context) {
        let Some((archive, pw)) = self.target_archive() else {
            self.dialog = Dlg::Message("Open an archive (or select one) first.".into());
            return;
        };
        let parent = archive.parent().unwrap_or(Path::new("/")).to_path_buf();
        let mut opts = rar::ExtractOpts::default();
        opts.dest = parent.join(archive.file_stem().unwrap_or_default()).to_string_lossy().to_string();
        if self.archive.is_some() {
            opts.names = self.selected().into_iter().map(|r| r.full).collect();
        }
        self.run_extract(ctx, ExtractDlg { archive, pw, opts });
    }

    /// Native drag of the selected items out of the window (Finder, Trash, other apps).
    /// Items inside an archive are extracted to a temporary folder first.
    fn start_drag_out(&mut self, ctx: &egui::Context, i: usize) {
        if !self.sel.contains(&i) { self.sel = [i].into(); self.anchor = Some(i); }
        let Some(paths) = self.materialize_selection() else { return };
        let pos = ctx.input(|inp| inp.pointer.interact_pos()).unwrap_or(egui::pos2(100.0, 100.0));
        let h = ctx.screen_rect().height();
        drag_out::begin(&paths, pos.x as f64, pos.y as f64, h as f64);
    }

    fn cmd_add(&mut self) {
        if let Some(a) = &self.archive {
            let Some(files) = rfd::FileDialog::new().set_title("Select files to add").pick_files() else { return };
            let Some(parent) = files.first().and_then(|f| f.parent()).map(|p| p.to_path_buf()) else { return };
            let names = files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().to_string()).collect();
            let mut opts = self.cfg.profile.clone();
            opts.format = if a.path.extension().map_or(false, |e| e == "zip") { 2 } else { 0 };
            self.dialog = Dlg::Add(AddDlg {
                name: a.path.file_name().unwrap().to_string_lossy().to_string(),
                base: a.path.parent().unwrap().to_path_buf(), cwd: parent, files: names, opts,
                comment: String::new(), tab: 0, fixed: true, extra: vec![],
            });
            return;
        }
        let sel = self.selected();
        if sel.is_empty() {
            self.dialog = Dlg::Message("Select the files or folders you want to add first.".into());
            return;
        }
        let stem = if sel.len() == 1 {
            Path::new(&sel[0].name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
        } else {
            self.cwd.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Archive".into())
        };
        self.dialog = Dlg::Add(AddDlg {
            name: format!("{stem}.rar"),
            base: if self.cfg.default_archive_dir.trim().is_empty() { self.cwd.clone() } else { PathBuf::from(self.cfg.default_archive_dir.trim()) },
            cwd: self.cwd.clone(),
            files: sel.into_iter().map(|r| r.name).collect(), opts: self.cfg.profile.clone(),
            comment: String::new(), tab: 0, fixed: false, extra: vec![],
        });
    }

    fn run_add(&mut self, ctx: &egui::Context, mut d: AddDlg) {
        let Some(bin) = self.need_rar() else { return };
        let want = if d.opts.format == 2 { "zip" } else { "rar" };
        let mut name = d.name.trim().to_string();
        match Path::new(&name).extension().and_then(|e| e.to_str()) {
            Some(e) if e.eq_ignore_ascii_case(want) => {}
            Some(e) if e.eq_ignore_ascii_case("rar") || e.eq_ignore_ascii_case("zip") => {
                name = format!("{}.{want}", &name[..name.len() - e.len() - 1]);
            }
            _ => name.push_str(&format!(".{want}")),
        }
        if !d.comment.trim().is_empty() {
            let p = settings::temp_root().join("winrar-rs-comment.txt");
            if std::fs::write(&p, &d.comment).is_ok() { d.opts.comment_file = Some(p); }
        }
        let archive = d.base.join(&name);
        let mut groups = vec![AddGroup { cwd: d.cwd.clone(), names: d.files.clone(), prefix: String::new() }];
        groups.extend(d.extra.clone());
        let multi = groups.len() > 1;
        // SFX is applied as a final conversion step when items come from several folders
        let convert_sfx = multi && d.opts.sfx;
        if multi { d.opts.sfx = false; }
        let n = groups.len();
        for (i, g) in groups.into_iter().enumerate() {
            let (cwd, files) = (g.cwd, g.names);
            let mut o = d.opts.clone();
            if i > 0 { o.comment_file = None; }
            o.prefix = g.prefix;
            let args = o.args(&archive, &files);
            let post = if d.fixed { Post::ReloadArchive } else { Post::ReloadFs };
            let info = JobInfo {
                verb: "Adding to".into(),
                subject: if n > 1 { format!("{name}  ({}/{n})", i + 1) } else { name.clone() },
                dest: String::new(),
                expected: count_files(&cwd, &files), ..Default::default() };
            self.start_ex(ctx, "Creating archive", rar::Cmd { bin: bin.clone(), args, cwd: Some(cwd) }, post, false, info);
        }
        if convert_sfx {
            let args = vec!["s".to_string(), rar::sfx_switch(), "-y".into(), "--".into(), archive.to_string_lossy().to_string()];
            let info = JobInfo { verb: "Creating SFX archive".into(), subject: name.clone(), dest: String::new(), expected: 0, ..Default::default() };
            self.start_ex(ctx, "Creating SFX archive", rar::Cmd { bin: bin.clone(), args, cwd: None }, Post::ReloadFs, false, info);
        }
    }

    fn simple_rar(&mut self, ctx: &egui::Context, title: &str, verb: &str, extra: &[&str], output: bool) {
        let Some((archive, pw)) = self.target_archive() else {
            self.dialog = Dlg::Message("Open an archive first.".into());
            return;
        };
        let Some(bin) = self.need_rar() else { return };
        let mut args: Vec<String> = vec![verb.into()];
        args.extend(extra.iter().map(|s| s.to_string()));
        args.push(rar::pw_flag(&pw));
        args.push("-y".into());
        args.push("--".into());
        args.push(archive.to_string_lossy().into());
        self.start(ctx, title, rar::Cmd { bin, args, cwd: None }, Post::ReloadArchive, output);
    }

    fn cmd_test(&mut self, ctx: &egui::Context) {
        let Some((archive, pw)) = self.target_archive() else {
            self.dialog = Dlg::Message("Open an archive first.".into());
            return;
        };
        let Some(bin) = self.tools.reader_for(&archive).cloned() else { return };
        let args = rar::test_args(&bin, &archive, &pw);
        let expected = self.archive.as_ref().map(|a| a.entries.iter().filter(|e| !e.is_dir).count()).unwrap_or(0);
        let info = JobInfo {
            verb: "Testing".into(),
            subject: archive.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            dest: String::new(),
            expected, ..Default::default() };
        self.start_ex(ctx, "Testing archive", rar::Cmd { bin, args, cwd: None }, Post::ReloadArchive, true, info);
    }

    fn view_archive_file(&mut self, full: &str, ctx: &egui::Context) {
        let Some(a) = &self.archive else { return };
        let (archive, pw) = (a.path.clone(), a.password.clone());
        let Some(bin) = self.tools.reader_for(&archive).cloned() else { return };
        let tmp = settings::temp_root().join("winrar-rs-view");
        let _ = std::fs::create_dir_all(&tmp);
        let base = Path::new(full).file_name().map(|n| n.to_owned()).unwrap_or_default();
        let args = rar::extract_one_args(&bin, &archive, full, &tmp, &pw);
        self.start(ctx, "Extracting for viewing", rar::Cmd { bin, args, cwd: None }, Post::OpenFile(tmp.join(base)), false);
    }

    /// "View file" (Alt+V): internal viewer. Items inside an archive are extracted to a temp folder first.
    fn cmd_view(&mut self, _ctx: &egui::Context) {
        let s = self.selected();
        if s.len() != 1 || s[0].is_dir {
            self.dialog = Dlg::Message("Select a single file to view.".into());
            return;
        }
        let row = s[0].clone();
        if let Some(a) = &self.archive {
            let (archive, pw) = (a.path.clone(), a.password.clone());
            let Some(bin) = self.tools.reader_for(&archive).cloned() else { return };
            let tmp = settings::temp_root().join("winrar-rs-view");
            let _ = std::fs::remove_dir_all(&tmp);
            let _ = std::fs::create_dir_all(&tmp);
            let args = rar::extract_one_args(&bin, &archive, &row.full, &tmp, &pw);
            let (ok, out) = rar::run(&rar::Cmd { bin, args, cwd: None });
            if !ok { self.dialog = Dlg::Output("Cannot extract the file for viewing".into(), out); return; }
            let base = Path::new(&row.full).file_name().map(|n| n.to_owned()).unwrap_or_default();
            self.view_disk_file(&tmp.join(base), false);
        } else {
            self.view_disk_file(&PathBuf::from(&row.full), false);
        }
    }

    /// Opens a file with the viewer chosen in Settings > Viewer. `force_internal` = Ctrl+Q "Open in internal viewer".
    fn view_disk_file(&mut self, p: &Path, force_internal: bool) {
        if !force_internal && self.cfg.viewer_type == 3 {
            self.dialog = Dlg::AskViewer(p.to_path_buf());
            return;
        }
        let vt = if force_internal { 0 } else { self.cfg.viewer_type };
        self.view_with(p, vt, force_internal);
    }

    /// vt: 0 internal viewer, 1 external application, 2 associated program.
    /// Binary files go to the associated program instead of a hex dump unless the internal viewer was asked for explicitly.
    fn view_with(&mut self, p: &Path, vt: u8, explicit_internal: bool) {
        use std::io::Read;
        match vt {
            1 if !self.cfg.external_viewer.trim().is_empty() => {
                let _ = Command::new("open").arg("-a").arg(self.cfg.external_viewer.trim()).arg(p).spawn();
                return;
            }
            2 | 1 => {
                let _ = Command::new("open").arg(p).spawn();
                return;
            }
            _ => {}
        }
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let total = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let mut buf = Vec::new();
        match std::fs::File::open(p).and_then(|f| f.take(1 << 20).read_to_end(&mut buf)) {
            Ok(_) => {
                let utf16 = buf.starts_with(&[0xFF, 0xFE]) || buf.starts_with(&[0xFE, 0xFF]);
                let binary = !utf16 && buf.iter().take(8192).any(|&b| b == 0);
                if binary && !explicit_internal {
                    let _ = Command::new("open").arg(p).spawn();
                } else {
                    self.dialog = Dlg::Viewer(build_viewer(&name, &buf, total, self.cfg.viewer_autodetect, self.cfg.viewer_wrap));
                }
            }
            Err(e) => self.dialog = Dlg::Error(format!("Cannot open {}: {e}", p.display())),
        }
    }

    /// Real files on disk for the selected rows (archive items are extracted to a temp folder first).
    fn materialize_selection(&mut self) -> Option<Vec<PathBuf>> {
        let rows = self.selected();
        if rows.is_empty() { return None; }
        let paths: Vec<PathBuf> = if let Some(a) = &self.archive {
            let (path, pw) = (a.path.clone(), a.password.clone());
            let bin = self.tools.reader_for(&path).cloned()?;
            let tmp = settings::temp_root().join("winrar-rs-drag");
            let _ = std::fs::remove_dir_all(&tmp);
            let _ = std::fs::create_dir_all(&tmp);
            let names: Vec<String> = rows.iter().map(|r| r.full.clone()).collect();
            let mut o = rar::ExtractOpts::default();
            o.dest = tmp.to_string_lossy().to_string();
            o.names = names.clone();
            let args = rar::extract_args(&bin, &o, &path, &pw);
            let (ok, out) = rar::run(&rar::Cmd { bin, args, cwd: None });
            if !ok { self.dialog = Dlg::Output("Extraction failed".into(), out); return None; }
            names.iter().map(|n| tmp.join(n)).filter(|p| p.exists()).collect()
        } else {
            rows.iter().map(|r| PathBuf::from(&r.full)).collect()
        };
        if paths.is_empty() { None } else { Some(paths) }
    }

    fn do_new_folder(&mut self, ctx: &egui::Context, name: String) {
        let name = name.trim().to_string();
        if name.is_empty() || name.contains('/') { return; }
        if let Some(a) = &self.archive {
            let (archive, pw, inner) = (a.path.clone(), a.password.clone(), a.inner.clone());
            let Some(bin) = self.need_rar() else { return };
            let tmp = settings::temp_root().join("winrar-rs-newdir");
            let _ = std::fs::remove_dir_all(&tmp);
            if std::fs::create_dir_all(tmp.join(&name)).is_err() { return; }
            let mut args: Vec<String> = vec!["a".into(), "-y".into(), rar::pw_flag(&pw)];
            if !inner.is_empty() { args.push(format!("-ap{inner}")); }
            args.push("--".into());
            args.push(archive.to_string_lossy().to_string());
            args.push(name);
            self.start(ctx, "Creating folder", rar::Cmd { bin, args, cwd: Some(tmp) }, Post::ReloadArchive, false);
        } else if let Err(e) = std::fs::create_dir(self.cwd.join(&name)) {
            self.dialog = Dlg::Error(format!("Cannot create folder: {e}"));
        } else {
            self.refresh_rows();
        }
    }

    fn cmd_delete(&mut self) {
        let s = self.selected();
        if s.is_empty() { return; }
        let msg = format!("Are you sure you want to delete {} item(s){}?", s.len(),
            if self.archive.is_some() { " from the archive" } else { " (move to Trash)" });
        let act = if self.archive.is_some() {
            Confirm::DeleteArchive(s.into_iter().map(|r| r.full).collect())
        } else {
            Confirm::DeleteFs(s.into_iter().map(|r| PathBuf::from(r.full)).collect())
        };
        self.dialog = Dlg::Confirm { msg, act };
    }

    fn do_confirm(&mut self, ctx: &egui::Context, act: Confirm) {
        match act {
            Confirm::DeleteArchive(names) => {
                let Some(a) = &self.archive else { return };
                let (archive, pw) = (a.path.clone(), a.password.clone());
                let Some(bin) = self.need_rar() else { return };
                let mut args: Vec<String> = vec!["d".into(), rar::pw_flag(&pw), "-y".into(), "--".into(), archive.to_string_lossy().into()];
                for n in names { args.push(n.clone()); args.push(format!("{}/*", n.trim_end_matches('/'))); }
                self.start(ctx, "Deleting", rar::Cmd { bin, args, cwd: None }, Post::ReloadArchive, false);
            }
            Confirm::DeleteFs(paths) => {
                for p in paths {
                    let script = format!("tell application \"Finder\" to delete POSIX file \"{}\"", p.display().to_string().replace('"', "\\\""));
                    let _ = Command::new("osascript").arg("-e").arg(script).output();
                }
                self.refresh_rows();
            }
        }
    }

    fn cmd_rename(&mut self) {
        let s = self.selected();
        if s.len() != 1 { self.dialog = Dlg::Message("Select exactly one item to rename.".into()); return; }
        let old = if self.archive.is_some() { s[0].full.clone() } else { s[0].name.clone() };
        self.dialog = Dlg::Rename { new: old.clone(), old };
    }

    fn do_rename(&mut self, ctx: &egui::Context, old: String, new: String) {
        if old == new || new.trim().is_empty() { return; }
        if let Some(a) = &self.archive {
            let (archive, pw) = (a.path.clone(), a.password.clone());
            let Some(bin) = self.need_rar() else { return };
            let args = vec!["rn".into(), rar::pw_flag(&pw), "--".into(), archive.to_string_lossy().into(), old, new];
            self.start(ctx, "Renaming", rar::Cmd { bin, args, cwd: None }, Post::ReloadArchive, false);
        } else {
            if let Err(e) = std::fs::rename(self.cwd.join(&old), self.cwd.join(&new)) {
                self.dialog = Dlg::Error(e.to_string());
            }
            self.refresh_rows();
        }
    }

    fn cmd_info(&mut self) {
        let Some(a) = &self.archive else {
            self.dialog = Dlg::Message("Open an archive first.".into());
            return;
        };
        let files: Vec<_> = a.entries.iter().filter(|e| !e.is_dir).collect();
        let dirs = a.entries.iter().filter(|e| e.is_dir).count();
        let size: u64 = files.iter().map(|e| e.size).sum();
        let packed: u64 = files.iter().map(|e| e.packed).sum();
        let ratio = if size > 0 { packed * 100 / size } else { 0 };
        let on_disk = std::fs::metadata(&a.path).map(|m| m.len()).unwrap_or(0);
        let enc = a.entries.iter().any(|e| e.encrypted);
        self.dialog = Dlg::Message(format!(
            "{}\n\nFiles: {}\nFolders: {}\nTotal size: {} bytes\nPacked size: {} bytes\nRatio: {}%\nArchive size: {} bytes\nEncrypted: {}",
            a.path.display(), files.len(), dirs, fmt_num(size), fmt_num(packed), ratio, fmt_num(on_disk), if enc { "yes" } else { "no" }
        ));
    }

    fn handle(&mut self, id: &str, ctx: &egui::Context) {
        match id {
            "about" => self.dialog = Dlg::About,
            "settings" | "settings2" => self.dialog = Dlg::Settings(Box::new(settings_ui::SettingsState::new(&self.cfg))),
            "themes" => self.open_themes(),
            "open" => {
                if let Some(p) = rfd::FileDialog::new().set_title("Select archive to open").pick_file() { self.open_path(p); }
            }
            "close" => self.close_archive(),
            "reveal" => {
                let _ = match &self.archive {
                    Some(a) => Command::new("open").arg("-R").arg(&a.path).spawn(),
                    None => Command::new("open").arg(&self.cwd).spawn(),
                };
            }
            "select_all" => { self.sel = (0..self.rows.len()).collect(); }
            "deselect" => self.sel.clear(),
            "invert" => { self.sel = (0..self.rows.len()).filter(|i| !self.sel.contains(i)).collect(); }
            "find" => self.dialog = Dlg::Find(self.find.clone()),
            "clear_find" => { self.find.clear(); self.refresh_rows(); }
            "v_toolbar" => self.show_toolbar = self.mi_toolbar.is_checked(),
            "v_status" => self.show_status = self.mi_status.is_checked(),
            "sort_name" => self.set_sort(Col::Name),
            "sort_size" => self.set_sort(Col::Size),
            "sort_kind" => self.set_sort(Col::Kind),
            "sort_mod" => self.set_sort(Col::Modified),
            "up" => self.up(),
            "refresh" => { if self.archive.is_some() { self.reload_archive() } else { self.refresh_rows() } }
            "ctx_show" => {
                if let Some(r) = self.selected().first() { let p = PathBuf::from(&r.full); self.open_archive(p, None); }
            }
            "ctx_internal" => {
                if let Some(r) = self.selected().first() {
                    let p = PathBuf::from(&r.full);
                    self.view_disk_file(&p, true);
                }
            }
            "copy_files" => {
                if let Some(paths) = self.materialize_selection() {
                    if !drag_out::copy_files(&paths) {
                        self.dialog = Dlg::Message("Could not copy the files to the clipboard.".into());
                    }
                }
            }
            "new_folder" => self.dialog = Dlg::NewFolder(String::new()),
            "view_details" => { self.list_mode = false; self.save_settings(); }
            "view_list" => { self.list_mode = true; self.save_settings(); }
            "sort_packed" => self.set_sort(Col::Packed),
            "sort_crc" => self.set_sort(Col::Crc),
            "ctx_open" => { if let Some(&i) = self.sel.iter().next() { self.open_row(i, ctx); } }
            "add_named" => self.cmd_add_named(ctx),
            "extract_named" => self.cmd_extract_named(ctx),
            "reveal_sel" => {
                if let Some(r) = self.selected().first() { let _ = Command::new("open").arg("-R").arg(&r.full).spawn(); }
            }
            "copy_path" => {
                let lines: Vec<String> = self.selected().iter().map(|r| match &self.archive {
                    Some(a) => format!("{}/{}", a.path.display(), r.full),
                    None => r.full.clone(),
                }).collect();
                ctx.copy_text(lines.join("\n"));
            }
            "add" => self.cmd_add(),
            "extract_to" => self.cmd_extract_to(false, ctx),
            "extract_here" => self.cmd_extract_to(true, ctx),
            "test" => self.cmd_test(ctx),
            "view_file" => self.cmd_view(ctx),
            "delete" => self.cmd_delete(),
            "rename" => self.cmd_rename(),
            "info" => self.cmd_info(),
            "comment" => { if self.archive.is_some() { self.dialog = Dlg::Comment(String::new()) } }
            "protect" => self.simple_rar(ctx, "Adding recovery record", "rr", &[], false),
            "lock" => self.simple_rar(ctx, "Locking archive", "k", &[], false),
            "repair" => self.simple_rar(ctx, "Repairing archive", "r", &[], true),
            "sfx" => {
                let sw = rar::sfx_switch();
                self.simple_rar(ctx, "Converting to SFX", "s", &[sw.as_str()], false)
            }
            "wizard" => self.dialog = Dlg::Wizard(wizard::Wiz::default()),
            "style_classic" => self.set_style(UiStyle::Classic, ctx),
            "style_macos" => self.set_style(UiStyle::MacOs, ctx),
            "bench" => {
                if let Some(bin) = self.need_rar() {
                    self.start(ctx, "Benchmark", rar::Cmd { bin, args: vec!["b".into()], cwd: None }, Post::ReloadFs, true);
                }
            }
            "tools_loc" => {
                self.dialog = Dlg::Message(format!("rar:   {}\nunrar: {}",
                    self.tools.rar.as_ref().map_or("not found".into(), |p| p.display().to_string()),
                    self.tools.unrar.as_ref().map_or("not found".into(), |p| p.display().to_string())));
            }
            "fav_add" => {
                let p = self.archive.as_ref().map(|a| a.path.clone()).unwrap_or(self.cwd.clone());
                if !self.favorites.contains(&p) { self.favorites.push(p); self.save_favs(); }
            }
            "fav_org" => self.dialog = Dlg::Favorites,
            "help" | "web" => { let _ = Command::new("open").arg("https://www.rarlab.com/rar_add.htm").spawn(); }
            _ => {}
        }
    }

    fn set_sort(&mut self, c: Col) {
        self.sort = if self.sort.0 == c { (c, !self.sort.1) } else { (c, true) };
        let keep = self.selected();
        let _ = keep;
        self.refresh_rows();
    }

    fn save_favs(&self) {
        let p = config_file();
        if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
        let s: Vec<String> = self.favorites.iter().map(|f| f.to_string_lossy().to_string()).collect();
        let _ = std::fs::write(p, s.join("\n"));
    }

    // ---------------------------------------------------------- UI

    fn ui_toolbar(&mut self, ctx: &egui::Context) {
        if !self.show_toolbar { return; }
        let in_arc = self.archive.is_some();
        let mut fire: Option<&'static str> = None;
        let (tb_small, tb_text) = (self.cfg.toolbar_small, self.cfg.toolbar_text);
        egui::TopBottomPanel::top("toolbar").frame(style::bar_frame(ctx, self.style, ctx.theme() == egui::Theme::Dark)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let mut btn = |ui: &mut egui::Ui, icon: egui::ImageSource<'static>, label: &str, id: &'static str, enabled: bool| {
                    if toolbar_button(ui, icon, label, enabled, tb_small, tb_text) { fire = Some(id); }
                };
                btn(ui, theme::image("Toolbar/Add.png", egui::include_image!("../assets/toolbar/Add.png")), "Add", "add", true);
                btn(ui, theme::image("Toolbar/ExtractTo.png", egui::include_image!("../assets/toolbar/ExtractTo.png")), "Extract To", "extract_to", true);
                btn(ui, theme::image("Toolbar/Test.png", egui::include_image!("../assets/toolbar/Test.png")), "Test", "test", in_arc);
                btn(ui, theme::image("Toolbar/View.png", egui::include_image!("../assets/toolbar/View.png")), "View", "view_file", true);
                btn(ui, theme::image("Toolbar/Delete.png", egui::include_image!("../assets/toolbar/Delete.png")), "Delete", "delete", true);
                btn(ui, theme::image("Toolbar/Find.png", egui::include_image!("../assets/toolbar/Find.png")), "Find", "find", true);
                btn(ui, theme::image("Toolbar/Wizard.png", egui::include_image!("../assets/toolbar/Wizard.png")), "Wizard", "wizard", true);
                btn(ui, theme::image("Toolbar/Info.png", egui::include_image!("../assets/toolbar/Info.png")), "Info", "info", in_arc);
                toolbar_separator(ui, tb_small, tb_text);
                btn(ui, theme::image("Toolbar/Repair.png", egui::include_image!("../assets/toolbar/Repair.png")), "Repair", "repair", in_arc);
            });
        });
        if let Some(id) = fire { self.handle(id, ctx); }
    }

    fn ui_address(&mut self, ctx: &egui::Context) {
        let mut go_up = false;
        let mut submit = false;
        egui::TopBottomPanel::top("address").frame(style::bar_frame(ctx, self.style, ctx.theme() == egui::Theme::Dark)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("⬆").on_hover_text("Up one level").clicked() { go_up = true; }
                ui.add(egui::Image::new(icon_for(self.archive.is_none(), "x.rar")).fit_to_exact_size(egui::vec2(16.0, 16.0)));
                let r = ui.add(egui::TextEdit::singleline(&mut self.addr).desired_width(f32::INFINITY));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { submit = true; }
            });
        });
        if go_up { self.up(); }
        if submit {
            let p = PathBuf::from(self.addr.trim());
            if p.is_dir() { self.archive = None; self.cd(p); }
            else if p.is_file() { self.open_path(p); }
            else { self.refresh_rows(); }
        }
    }

    fn ui_status(&mut self, ctx: &egui::Context) {
        if !self.show_status { return; }
        egui::TopBottomPanel::bottom("status").frame(style::bar_frame(ctx, self.style, ctx.theme() == egui::Theme::Dark)).show(ctx, |ui| {
            let sel = self.selected();
            let (set, label): (&[Row], &str) = if sel.is_empty() { (&self.rows, "Total") } else { (&sel, "Selected") };
            let dirs = set.iter().filter(|r| r.is_dir).count();
            let files = set.iter().filter(|r| !r.is_dir).count();
            let bytes: u64 = set.iter().map(|r| r.size).sum();
            let bgjob = self.job.as_ref().filter(|j| j.background).map(|j| (j.total_frac(), format!("{} {}", j.info.verb, j.info.subject)));
            let dark = ctx.theme() == egui::Theme::Dark;
            let st = self.style;
            let mut show = false;
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(icon_for(self.archive.is_none(), "x.rar")).fit_to_exact_size(egui::vec2(16.0, 16.0)));
                ui.label(format!("{label} {} folder(s) and {} in {} file(s)", dirs,
                    if settings::EXACT_SIZES.load(std::sync::atomic::Ordering::Relaxed) { format!("{} bytes", fmt_num(bytes)) } else { settings::human_size(bytes) }, files));
                if let Some((frac, text)) = &bgjob {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Show").clicked() { show = true; }
                        ui.allocate_ui(egui::vec2(160.0, 16.0), |ui| style::progress_bar(ui, st, dark, *frac));
                        ui.label(format!("{text}  {}%", (frac * 100.0) as u32));
                    });
                }
            });
            if show { if let Some(j) = self.job.as_mut() { j.background = false; } }
        });
    }

    fn ui_comment(&mut self, ctx: &egui::Context) {
        if !self.cfg.show_comment { return; }
        let Some(text) = self.archive.as_ref().and_then(|a| a.comment.clone()) else { return };
        let dark = ctx.theme() == egui::Theme::Dark;
        let wrap = self.cfg.comment_wrap;
        egui::TopBottomPanel::bottom("comment").resizable(true).default_height(90.0)
            .frame(style::bar_frame(ctx, self.style, dark)).show(ctx, |ui| {
                ui.label(RichText::new("Archive comment").strong());
                let area = if wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
                area.auto_shrink([false, false]).show(ui, |ui| {
                    let mode = if wrap { egui::TextWrapMode::Wrap } else { egui::TextWrapMode::Extend };
                    ui.add(egui::Label::new(RichText::new(text.as_str()).monospace()).wrap_mode(mode).selectable(true));
                });
            });
    }

    fn ui_list(&mut self, ctx: &egui::Context) {
        let cols: Vec<Col> = if self.list_mode {
            vec![Col::Name]
        } else if self.archive.is_some() {
            vec![Col::Name, Col::Size, Col::Packed, Col::Kind, Col::Modified, Col::Crc]
        } else {
            vec![Col::Name, Col::Size, Col::Kind, Col::Modified]
        };
        let mask = self.cfg.columns;
        let cols: Vec<Col> = cols.into_iter().filter(|c| match c {
            Col::Name => true, Col::Size => mask & 1 != 0, Col::Packed => mask & 2 != 0,
            Col::Kind => mask & 4 != 0, Col::Modified => mask & 8 != 0, Col::Crc => mask & 16 != 0,
        }).collect();
        let grid = self.cfg.grid_lines;
        let single_click = self.cfg.single_click;
        let mods = ctx.input(|i| i.modifiers);
        let mut clicked: Option<usize> = None;
        let mut dbl: Option<usize> = None;
        let mut sort: Option<Col> = None;
        let mut drag_row: Option<usize> = None;
        let mut ctx_click: Option<usize> = None;
        let mut ctx_action: Option<&'static str> = None;
        let cur_sort = self.sort;
        let list_mode = self.list_mode;
        let classic_look = self.style == UiStyle::Classic;
        let in_arc = self.archive.is_some();
        let arc_stem = self.archive.as_ref().and_then(|a| a.path.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let cwd_name = self.cwd.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Archive".into());
        let (head_h, row_h) = style::heights(self.style);
        let striped = self.style == UiStyle::MacOs;
        let icon_px = if striped { 20.0 } else { 16.0 };
        let (st_now, dark_now) = (self.style, ctx.theme() == egui::Theme::Dark);
        egui::CentralPanel::default().frame(style::central_frame(ctx, st_now)).show(ctx, |ui| {
          style::card(st_now, dark_now).show(ui, |ui| {
            if st_now == UiStyle::MacOs { ui.set_min_size(ui.available_size()); }
            let rows = &self.rows;
            let sel = &self.sel;
            let mut tb = TableBuilder::new(ui)
                .striped(false)
                .resizable(true)
                .sense(egui::Sense::click_and_drag())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
            for c in &cols {
                tb = tb.column(match c {
                    Col::Name => Column::initial(320.0).at_least(80.0),
                    Col::Kind => Column::initial(130.0).at_least(40.0),
                    Col::Modified => Column::initial(130.0).at_least(40.0),
                    _ => Column::initial(90.0).at_least(40.0),
                });
            }
            tb.header(head_h, |mut h| {
                for c in &cols {
                    h.col(|ui| {
                        let arrow = if self.sort.0 == *c { if self.sort.1 { " ▲" } else { " ▼" } } else { "" };
                        if ui.add(egui::Button::new(RichText::new(format!("{}{}", c.title(), arrow)).strong()).frame(false)).clicked() {
                            sort = Some(*c);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, rows.len(), |mut row| {
                    let i = row.index();
                    let r = &rows[i];
                    let is_sel = sel.contains(&i);
                    row.set_selected(is_sel);
                    // grey secondary columns in macOS style (not on the blue selected row)
                    let dim = if is_sel { UiStyle::Classic } else { st_now };
                    for c in &cols {
                        row.col(|ui| { match c {
                            Col::Name => {
                                ui.add(egui::Image::new(icon_for(r.is_dir, &r.name)).fit_to_exact_size(egui::vec2(icon_px, icon_px)));
                                ui.label(rtl::display(&r.name));
                            }
                            Col::Size => { if !r.is_dir { ui.label(style::secondary(dim, fmt_size(r.size))); } }
                            Col::Packed => { if !r.is_dir { ui.label(style::secondary(dim, fmt_size(r.packed))); } }
                            Col::Kind => { ui.label(style::secondary(dim, r.kind.as_str())); }
                            Col::Modified => { ui.label(style::secondary(dim, r.modified.as_str())); }
                            Col::Crc => { ui.label(style::secondary(dim, r.crc.as_str()).monospace()); }
                        }
                        if grid {
                            let r = ui.max_rect();
                            let stroke = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color.gamma_multiply(0.6));
                            ui.painter().hline(r.x_range(), r.bottom(), stroke);
                            ui.painter().vline(r.right(), r.y_range(), stroke);
                        } });
                    }
                    let resp = row.response();
                    if resp.clicked() { clicked = Some(i); }
                    if resp.double_clicked() { dbl = Some(i); }
                    if resp.secondary_clicked() { ctx_click = Some(i); }
                    if resp.drag_started() { drag_row = Some(i); }
                    resp.context_menu(|ui| {
                        let kind = if in_arc {
                            if r.is_dir { RowKind::InArcFolder } else { RowKind::InArcFile }
                        } else if r.is_dir {
                            RowKind::Folder
                        } else if is_archive(Path::new(&r.name)) {
                            RowKind::ArchiveFile
                        } else {
                            RowKind::PlainFile
                        };
                        let count = if is_sel { sel.len() } else { 1 };
                        if let Some(a) = row_context_menu(ui, kind, count == 1, cur_sort, list_mode, classic_look) {
                            ctx_action = Some(a);
                        }
                    });
                });
            });
          });
        });
        if let Some(c) = sort { self.set_sort(c); }
        if let Some(i) = clicked {
            if mods.shift {
                let a = self.anchor.unwrap_or(i);
                self.sel = (a.min(i)..=a.max(i)).collect();
            } else if mods.command {
                if !self.sel.remove(&i) { self.sel.insert(i); }
                self.anchor = Some(i);
            } else {
                self.sel = [i].into();
                self.anchor = Some(i);
                if single_click { self.open_row(i, ctx); }
            }
        }
        if let Some(i) = dbl { if !single_click { self.open_row(i, ctx); } }
        if let Some(i) = ctx_click {
            if !self.sel.contains(&i) { self.sel = [i].into(); self.anchor = Some(i); }
        }
        if let Some(id) = ctx_action { self.handle(id, ctx); }
        if let Some(i) = drag_row { self.start_drag_out(ctx, i); }
    }

    fn ui_keys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() { return; }
        let (enter, back, down, upk) = ctx.input(|i| (
            i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Backspace) && !i.modifiers.command,
            i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowUp) && !i.modifiers.command,
        ));
        // WinRAR shortcuts (Ctrl / Alt + key, matched by physical key so Option+letter works on a Mac)
        let combo = |k: egui::Key, ctrl: bool, alt: bool| -> bool {
            ctx.input(|i| i.events.iter().any(|e| matches!(e,
                egui::Event::Key { key, physical_key, pressed: true, modifiers, .. }
                    if (*key == k || *physical_key == Some(k)) && modifiers.ctrl == ctrl && modifiers.alt == alt && !modifiers.command)))
        };
        let mut cmd: Option<&'static str> = None;
        if combo(egui::Key::A, true, false) { cmd = Some("select_all"); }
        else if combo(egui::Key::C, true, false) { cmd = Some("copy_files"); }
        else if combo(egui::Key::Q, true, false) { cmd = Some("ctx_internal"); }
        else if combo(egui::Key::PageDown, true, false) { cmd = Some("ctx_show"); }
        else if combo(egui::Key::A, false, true) { cmd = Some("add"); }
        else if combo(egui::Key::E, false, true) { cmd = Some("extract_to"); }
        else if combo(egui::Key::W, false, true) { cmd = Some("extract_here"); }
        else if combo(egui::Key::V, false, true) { cmd = Some("view_file"); }
        else if ctx.input(|i| i.key_pressed(egui::Key::Delete)) { cmd = Some("delete"); }
        if let Some(c) = cmd { self.handle(c, ctx); return; }
        if enter { if let Some(&i) = self.sel.iter().next() { self.open_row(i, ctx); } }
        if back { self.up(); }
        if (down || upk) && !self.rows.is_empty() {
            let cur = self.anchor.unwrap_or(if down { usize::MAX } else { 0 });
            let n = if down { cur.wrapping_add(1).min(self.rows.len() - 1) } else { cur.saturating_sub(1) };
            self.sel = [n].into();
            self.anchor = Some(n);
        }
    }

    fn ui_dialogs(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
            if self.ui_progress(ctx) { return; }
        }
        let mut dlg = std::mem::replace(&mut self.dialog, Dlg::None);
        let mut keep = true;
        match &mut dlg {
            Dlg::None => keep = false,
            Dlg::Error(m) | Dlg::Message(m) => {
                let m = m.clone();
                if let Act::Ok | Act::Cancel = simple_window(ctx, "WinRAR", [480.0, 220.0], |ui| { ui.add(egui::Label::new(m.as_str()).selectable(true)); }, false) { keep = false; }
            }
            Dlg::Output(t, text) => {
                let (t, text) = (t.clone(), text.clone());
                if let Act::Ok | Act::Cancel = simple_window(ctx, &t, [680.0, 460.0], |ui| {
                    egui::ScrollArea::both().max_height(380.0).show(ui, |ui| { ui.add(egui::Label::new(RichText::new(text.as_str()).monospace()).selectable(true)); });
                }, false) { keep = false; }
            }
            Dlg::About => {
                // compact layout like the original in-window dialog: text wraps at ~310 pt, 16 pt left padding
                let dark = ctx.theme() == egui::Theme::Dark;
                let mut done = false;
                let closed = native_window(ctx, "about_window", "About WinRAR", [340.0, 270.0], |ui| {
                    egui::Frame::none().inner_margin(egui::Margin::symmetric(8.0, 6.0)).show(ui, |ui| {
                        ui.set_max_width(310.0);
                        ui.add(egui::Image::new(theme::image("AboutLogo.png", egui::include_image!("../assets/AboutLogo.png"))).fit_to_exact_size(egui::vec2(256.0, 64.0)));
                        ui.heading("WinRAR (Rust / macOS front-end)");
                        ui.label("Icons: Windows 11 theme by Maison (maisondasilva.com.br)");
                        ui.label("A GUI wrapper for the official RARLAB rar and unrar command-line tools.");
                        ui.label("Not affiliated with win.rar GmbH.");
                        ui.add_space(8.270);
                      ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(style::button(style::current(), dark, "OK")).clicked() { 
                        done = true; 
                    }
                });
});
                    if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter)) { done = true; }
                });
                if done || closed { keep = false; }
            }
            Dlg::Password { path, pw } => {
                let path = path.clone();
                let r = simple_window(ctx, "Enter password", [440.0, 190.0], |ui| {
                    ui.label(format!("{} is password protected.", path.file_name().unwrap_or_default().to_string_lossy()));
                    ui.add(egui::TextEdit::singleline(pw).password(true));
                }, true);
                match r {
                    Act::Ok => { let p = pw.clone(); keep = false; self.open_archive(path, Some(p)); }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
            Dlg::Confirm { msg, .. } => {
                let m = msg.clone();
                match simple_window(ctx, "Confirm delete", [440.0, 170.0], |ui| { ui.label(m.as_str()); }, true) {
                    Act::Ok => {
                        keep = false;
                        if let Dlg::Confirm { act, .. } = std::mem::replace(&mut dlg, Dlg::None) { self.do_confirm(ctx, act); }
                    }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
            Dlg::Rename { old, new } => {
                let o = old.clone();
                match simple_window(ctx, "Rename", [480.0, 190.0], |ui| {
                    ui.label(format!("Rename {o} to:"));
                    ui.add(egui::TextEdit::singleline(new).desired_width(360.0));
                }, true) {
                    Act::Ok => { keep = false; let (o, n) = (old.clone(), new.clone()); self.do_rename(ctx, o, n); }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
            Dlg::Comment(text) => {
                match simple_window(ctx, "Archive comment", [540.0, 350.0], |ui| {
                    ui.add(egui::TextEdit::multiline(text).desired_rows(8).desired_width(420.0));
                }, true) {
                    Act::Ok => {
                        keep = false;
                        let f = settings::temp_root().join("winrar-rs-comment.txt");
                        if std::fs::write(&f, text.as_bytes()).is_ok() {
                            let arg = format!("-z{}", f.display());
                            self.simple_rar(ctx, "Adding comment", "c", &[arg.as_str()], false);
                        }
                    }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
            Dlg::Find(text) => {
                match simple_window(ctx, "Find files", [440.0, 180.0], |ui| {
                    ui.label("Name contains:");
                    ui.add(egui::TextEdit::singleline(text).desired_width(320.0));
                }, true) {
                    Act::Ok => { keep = false; self.find = text.clone(); self.refresh_rows(); }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
            Dlg::Settings(state) => {
                let dark = ctx.theme() == egui::Theme::Dark;
                let out = settings_ui::show(ctx, self.style, dark, state);
                for a in out.actions {
                    match a {
                        settings_ui::SAction::EditProfile => {
                            self.profile_editor = Some(AddDlg {
                                name: "Default profile".into(), base: PathBuf::new(), cwd: PathBuf::new(), files: vec![],
                                opts: state.draft.profile.clone(), comment: String::new(), tab: 0, fixed: true, extra: vec![],
                            });
                        }
                        settings_ui::SAction::ClearHistory => macos::clear_recent(),
                        settings_ui::SAction::OpenThemes => self.open_themes(),
                        settings_ui::SAction::InstallQuickActions(mask) => {
                            state.note = match macos::install_quick_actions(mask) {
                                Ok(n) => format!("{n} Quick Action(s) installed."),
                                Err(e) => e,
                            };
                        }
                        settings_ui::SAction::RemoveQuickActions => macos::remove_quick_actions(),
                        settings_ui::SAction::ShowLog => { let _ = Command::new("open").arg("-R").arg(settings::log_path()).spawn(); }
                    }
                }
                match out.done {
                    Some(true) => {
                        keep = false;
                        let keep_theme = (self.cfg.theme_name.clone(), self.cfg.theme_archive_icons, self.cfg.assoc_prev.clone());
                        self.cfg = state.draft.clone();
                        self.cfg.theme_name = keep_theme.0;
                        self.cfg.theme_archive_icons = keep_theme.1;
                        self.cfg.assoc_prev = keep_theme.2;
                        // file associations: take a type over (remembering who had it) or give it back
                        if macos::is_bundled() {
                            for (ext, uti, want, was) in &state.assoc {
                                if *want && !*was {
                                    macos::register_bundle();
                                    if let Some(prev) = macos::current_handler(uti) {
                                        if !prev.eq_ignore_ascii_case(macos::BUNDLE_ID) { self.cfg.assoc_prev_set(ext, &prev); }
                                    }
                                    macos::set_default(uti, macos::BUNDLE_ID);
                                } else if !*want && *was {
                                    let prev = self.cfg.assoc_prev_get(ext).or_else(|| macos::fallback_handler(uti).map(|s| s.to_string()));
                                    if let Some(p) = prev {
                                        if macos::set_default(uti, &p) { self.cfg.assoc_prev_remove(ext); }
                                    }
                                }
                            }
                        }
                        self.apply_cfg(ctx);
                        self.save_settings();
                        self.refresh_rows();
                    }
                    Some(false) => keep = false,
                    None => {}
                }
            }
            Dlg::AskViewer(p) => {
                let p = p.clone();
                let ext_ok = !self.cfg.external_viewer.trim().is_empty();
                let mut choice: Option<u8> = None;
                let closed = native_window(ctx, "askviewer_window", "View file", [560.0, 150.0], |ui| {
                    ui.label(format!("How do you want to view {}?", p.file_name().unwrap_or_default().to_string_lossy()));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Internal viewer").clicked() { choice = Some(0); }
                        if ui.button("Associated program").clicked() { choice = Some(2); }
                        if ui.add_enabled(ext_ok, egui::Button::new("External viewer")).clicked() { choice = Some(1); }
                        if ui.button("Cancel").clicked() { choice = Some(9); }
                    });
                });
                if closed && choice.is_none() { choice = Some(9); }
                if let Some(c) = choice {
                    keep = false;
                    if c != 9 { self.view_with(&p, c, c == 0); }
                }
            }
            Dlg::Favorites => {
                let mut go: Option<PathBuf> = None;
                let mut remove: Option<usize> = None;
                let favs = self.favorites.clone();
                if let Act::Ok | Act::Cancel = simple_window(ctx, "Organize favorites", [560.0, 320.0], |ui| {
                    if favs.is_empty() { ui.label("No favorites yet. Use Favorites ▸ Add to Favorites."); }
                    for (i, f) in favs.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.link(f.to_string_lossy()).clicked() { go = Some(f.clone()); }
                            if ui.small_button("Remove").clicked() { remove = Some(i); }
                        });
                    }
                }, false) { keep = false; }
                if let Some(i) = remove { self.favorites.remove(i); self.save_favs(); }
                if let Some(p) = go { keep = false; self.archive = None; self.open_path(p); }
            }
            Dlg::Wizard(w) => {
                let dark = ctx.theme() == egui::Theme::Dark;
                match wizard::show(ctx, self.style, dark, w) {
                    wizard::WizAct::Keep => {}
                    wizard::WizAct::Cancel => keep = false,
                    wizard::WizAct::Finish => {
                        keep = false;
                        self.finish_wizard(ctx, w);
                    }
                }
            }
            Dlg::NewFolder(name) => {
                match simple_window(ctx, "Create a new folder", [440.0, 180.0], |ui| {
                    ui.label("Folder name");
                    ui.add(egui::TextEdit::singleline(name).desired_width(320.0));
                }, true) {
                    Act::Ok => { keep = false; let n = name.clone(); self.do_new_folder(ctx, n); }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
            Dlg::Viewer(v) => {
                let mut esc = false;
                let vtitle = format!("View: {}", v.title);
                let closed = native_window(ctx, "internal_viewer", &vtitle, [840.0, 600.0], |ui| {
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) { esc = true; }
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut v.hex, false, "Text");
                            ui.radio_value(&mut v.hex, true, "Hex");
                            if !v.hex { ui.checkbox(&mut v.wrap, "Word wrap"); }
                            if v.truncated { ui.label("(first 1 MB shown)"); }
                        });
                        ui.separator();
                        if v.wrap && !v.hex {
                            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                                ui.add(egui::Label::new(RichText::new(v.text_joined.as_str()).monospace()).wrap_mode(egui::TextWrapMode::Wrap).selectable(true));
                            });
                        } else {
                            let lines = if v.hex { &v.hex_lines } else { &v.text_lines };
                            let rh = ui.text_style_height(&egui::TextStyle::Monospace);
                            egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, rh, lines.len(), |ui, range| {
                                for i in range {
                                    ui.add(egui::Label::new(RichText::new(lines[i].as_str()).monospace()).selectable(true));
                                }
                            });
                        }
                    });
                if closed || esc { keep = false; }
            }
            Dlg::Extract(d) => {
                match extract_window(ctx, d) {
                    Act::Ok => { keep = false; let d = d.clone(); self.run_extract(ctx, d); }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
            Dlg::Add(d) => {
                match add_window(ctx, d) {
                    Act::Ok => { keep = false; let d = d.clone(); self.run_add(ctx, d); }
                    Act::Cancel => keep = false,
                    Act::Keep => {}
                }
            }
        }
        if keep && matches!(self.dialog, Dlg::None) { self.dialog = dlg; }

        // default compression profile editor (opened from Settings > Compression)
        if let Some(mut d) = self.profile_editor.take() {
            match add_window(ctx, &mut d) {
                Act::Ok => {
                    self.cfg.profile = d.opts.clone();
                    if let Dlg::Settings(state) = &mut self.dialog { state.draft.profile = d.opts.clone(); }
                    self.save_settings();
                }
                Act::Cancel => {}
                Act::Keep => self.profile_editor = Some(d),
            }
        }

        // Organize themes
        if let Some(mut t) = self.themes_dlg.take() {
            let dark = ctx.theme() == egui::Theme::Dark;
            let st = self.style;
            let mut act: Option<&'static str> = None;
            let closed = native_window(ctx, "themes_window", "Organize themes", [700.0, 380.0], |ui| {
                    ui.horizontal_top(|ui| {
                        let list_w = (ui.available_width() - 132.0).max(200.0);
                        ui.allocate_ui_with_layout(egui::vec2(list_w, 280.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.label("Available themes");
                            egui::Frame::none().fill(ui.visuals().extreme_bg_color).stroke(egui::Stroke::new(1.0, ui.visuals().window_stroke.color)).show(ui, |ui| {
                                egui::ScrollArea::vertical().min_scrolled_height(200.0).max_height(200.0).auto_shrink([false, false]).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if ui.selectable_label(t.sel == 0, "Default theme").clicked() { t.sel = 0; }
                                    let names = t.list.clone();
                                    for (i, n) in names.iter().enumerate() {
                                        if ui.selectable_label(t.sel == i + 1, n.as_str()).clicked() { t.sel = i + 1; }
                                    }
                                });
                            });
                            ui.checkbox(&mut t.apply_icons, "Apply to archive icons");
                            if !t.msg.is_empty() { ui.label(t.msg.as_str()); }
                        });
                        ui.allocate_ui_with_layout(egui::vec2(118.0, 280.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            if ui.add(style::button(st, dark, "Select").min_size(egui::vec2(110.0, 26.0))).clicked() { act = Some("select"); }
                            if ui.add(style::button(st, dark, "Add").min_size(egui::vec2(110.0, 26.0))).clicked() { act = Some("add"); }
                            if ui.add(style::button(st, dark, "Add folder…").min_size(egui::vec2(110.0, 26.0))).clicked() { act = Some("add_dir"); }
                            if ui.add_enabled(t.sel > 0, style::button(st, dark, "Delete").min_size(egui::vec2(110.0, 26.0))).clicked() { act = Some("delete"); }
                            ui.add_space(14.0);
                            if ui.add(style::button(st, dark, "OK").min_size(egui::vec2(110.0, 26.0))).clicked() { act = Some("ok"); }
                            if ui.add(style::button(st, dark, "Help").min_size(egui::vec2(110.0, 26.0))).clicked() { act = Some("help"); }
                        });
                    });
                });
            let mut open = !closed;
            let sel_name = if t.sel == 0 { String::new() } else { t.list.get(t.sel - 1).cloned().unwrap_or_default() };
            match act {
                Some("select") => {
                    self.cfg.theme_name = sel_name.clone();
                    self.cfg.theme_archive_icons = t.apply_icons;
                    self.apply_cfg(ctx);
                    self.save_settings();
                    t.msg = if sel_name.is_empty() {
                        "Default theme applied.".to_string()
                    } else {
                        let n = std::fs::read_dir(theme::themes_dir().join(&sel_name).join("Toolbar")).map(|r| r.flatten().count()).unwrap_or(0);
                        format!("Applied \"{sel_name}\" ({n} toolbar images found).")
                    };
                }
                Some("add") | Some("add_dir") => {
                    let picked = if act == Some("add") {
                        rfd::FileDialog::new().set_title("Select a theme archive").add_filter("WinRAR themes", &["rar", "zip"]).pick_file()
                    } else {
                        rfd::FileDialog::new().set_title("Select a theme folder").pick_folder()
                    };
                    if let Some(p) = picked {
                        match theme::import(&p, &self.tools) {
                            Ok(n) => {
                                t.list = theme::list();
                                t.sel = t.list.iter().position(|x| *x == n).map(|i| i + 1).unwrap_or(0);
                                t.msg = format!("Added: {n}");
                            }
                            Err(e) => t.msg = e,
                        }
                    }
                }
                Some("delete") => {
                    theme::delete(&sel_name);
                    if self.cfg.theme_name == sel_name { self.cfg.theme_name.clear(); self.apply_cfg(ctx); self.save_settings(); }
                    t.list = theme::list();
                    t.sel = 0;
                    t.msg = "Theme deleted.".into();
                }
                Some("help") => { let _ = Command::new("open").arg("https://www.rarlab.com/themes.htm").spawn(); }
                Some("ok") => open = false,
                _ => {}
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { open = false; }
            if open { self.themes_dlg = Some(t); }
        }
    }
}

/// Modal-looking window with OK (and Cancel when `cancel` is true).
fn simple_window(ctx: &egui::Context, title: &str, size: [f32; 2], mut body: impl FnMut(&mut egui::Ui), cancel: bool) -> Act {
    let mut act = Act::Keep;
    let dark = ctx.theme() == egui::Theme::Dark;
    let closed = native_window(ctx, &format!("dlg:{title}"), title, size, |ui| {
        body(ui);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(style::button(style::current(), dark, "OK")).clicked() { act = Act::Ok; }
            if cancel && ui.add(style::button(style::current(), dark, "Cancel")).clicked() { act = Act::Cancel; }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) { act = Act::Cancel; }
    });
    if closed { act = Act::Cancel; }
    act
}

/// WinRAR-style toolbar button: icon above a small label, flat until hovered.
/// Thin vertical divider between toolbar groups (same height as the buttons).
fn toolbar_height(small: bool, text: bool) -> f32 {
    match (small, text) { (false, true) => 62.0, (false, false) => 46.0, (true, true) => 46.0, (true, false) => 30.0 }
}

fn toolbar_separator(ui: &mut egui::Ui, small: bool, text: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(13.0, toolbar_height(small, text)), egui::Sense::hover());
    let color = ui.visuals().widgets.noninteractive.fg_stroke.color.gamma_multiply(0.35);
    let x = rect.center().x;
    ui.painter().line_segment([egui::pos2(x, rect.top() + 4.0), egui::pos2(x, rect.bottom() - 4.0)], egui::Stroke::new(1.0, color));
}

fn toolbar_button(ui: &mut egui::Ui, icon: egui::ImageSource<'static>, label: &str, enabled: bool, small: bool, text: bool) -> bool {
    let img = if small { 24.0 } else { 36.0 };
    let h = toolbar_height(small, text);
    let w = if text { if small { 58.0 } else { 66.0 } } else { img + 18.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    if ui.is_rect_visible(rect) {
        if enabled && resp.hovered() {
            let fill = if resp.is_pointer_button_down_on() { ui.visuals().widgets.active.bg_fill } else { ui.visuals().widgets.hovered.bg_fill };
            ui.painter().rect_filled(rect, if style::current() == UiStyle::MacOs { 8.0 } else { 3.0 }, fill);
        }
        let cy = if text { 4.0 + img / 2.0 } else { h / 2.0 };
        let img_rect = egui::Rect::from_center_size(rect.center_top() + egui::vec2(0.0, cy), egui::vec2(img, img));
        let tint = if enabled { egui::Color32::WHITE } else { egui::Color32::from_white_alpha(80) };
        egui::Image::new(icon).fit_to_exact_size(egui::vec2(img, img)).tint(tint).paint_at(ui, img_rect);
        if text {
            let color = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
            let size = if small { 10.5 } else { 11.5 };
            ui.painter().text(rect.center_bottom() - egui::vec2(0.0, 3.0), egui::Align2::CENTER_BOTTOM, label, egui::FontId::proportional(size), color);
        }
    }
    if !text { resp.clone().on_hover_text(label); }
    enabled && resp.clicked()
}

fn extract_window(ctx: &egui::Context, d: &mut ExtractDlg) -> Act {
    let mut act = Act::Keep;
    let closed = native_window(ctx, "extract_window", "Extraction path and options", [680.0, 440.0], |ui| {
        ui.label("Destination path (will be created if it does not exist)");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut d.opts.dest).desired_width(380.0));
            if ui.add(style::button(style::current(), ctx.theme() == egui::Theme::Dark, "Browse…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() { d.opts.dest = p.to_string_lossy().to_string(); }
            }
        });
        if !d.opts.names.is_empty() { ui.label(format!("{} selected item(s) will be extracted.", d.opts.names.len())); }
        ui.separator();
        ui.columns(2, |c| {
            c[0].label("Update mode");
            c[0].radio_value(&mut d.opts.update, 0, "Extract and replace files");
            c[0].radio_value(&mut d.opts.update, 1, "Extract and update files");
            c[0].radio_value(&mut d.opts.update, 2, "Fresh existing files only");
            c[1].label("Overwrite mode");
            c[1].radio_value(&mut d.opts.overwrite, 0, "Overwrite existing files");
            c[1].radio_value(&mut d.opts.overwrite, 1, "Skip existing files");
            c[1].radio_value(&mut d.opts.overwrite, 2, "Rename automatically");
        });
        ui.separator();
        ui.checkbox(&mut d.opts.full_paths, "Extract full paths");
        ui.checkbox(&mut d.opts.keep_broken, "Keep broken files");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add(style::button(style::current(), ctx.theme() == egui::Theme::Dark, "OK")).clicked() { act = Act::Ok; }
            if ui.add(style::button(style::current(), ctx.theme() == egui::Theme::Dark, "Cancel")).clicked() { act = Act::Cancel; }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) { act = Act::Cancel; }
    });
    if closed { act = Act::Cancel; }
    act
}

fn add_window(ctx: &egui::Context, d: &mut AddDlg) -> Act {
    let mut act = Act::Keep;
    let profile = d.files.is_empty() && d.extra.is_empty(); // editing the default profile: no archive name
    let title = if profile { "Default compression profile" } else { "Archive name and parameters" };
    let closed = native_window(ctx, "add_window", title, [680.0, 660.0], |ui| {
        ui.horizontal(|ui| {
            for (i, t) in ["General", "Advanced", "Options", "Comment"].iter().enumerate() {
                ui.selectable_value(&mut d.tab, i, *t);
            }
        });
        ui.separator();
        let o = &mut d.opts;
        match d.tab {
            0 => {
                if !profile {
                ui.label("Archive name");
                ui.horizontal(|ui| {
                    ui.add_enabled(!d.fixed, egui::TextEdit::singleline(&mut d.name).desired_width(340.0));
                    if ui.add_enabled(!d.fixed, egui::Button::new("Browse…")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_file_name(&d.name).save_file() {
                            if let (Some(par), Some(n)) = (p.parent(), p.file_name()) {
                                d.base = par.to_path_buf();
                                d.name = n.to_string_lossy().to_string();
                            }
                        }
                    }
                });
                ui.label(format!("Folder: {}", d.base.display()));
                }
                ui.horizontal(|ui| {
                    ui.label("Archive format:");
                    ui.radio_value(&mut o.format, 0, "RAR");
                    ui.radio_value(&mut o.format, 1, "RAR4");
                    ui.radio_value(&mut o.format, 2, "ZIP");
                });
                egui::Grid::new("g").num_columns(2).show(ui, |ui| {
                    ui.label("Compression method");
                    egui::ComboBox::from_id_salt("m").selected_text(rar::METHODS[o.method]).show_ui(ui, |ui| {
                        for (i, m) in rar::METHODS.iter().enumerate() { ui.selectable_value(&mut o.method, i, *m); }
                    });
                    ui.end_row();
                    ui.label("Dictionary size");
                    ui.add_enabled_ui(o.format != 2, |ui| {
                        egui::ComboBox::from_id_salt("d")
                            .selected_text(if o.dict == 0 { "Auto" } else { rar::DICTS[o.dict - 1].0 })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut o.dict, 0, "Auto");
                                for (i, m) in rar::DICTS.iter().enumerate() { ui.selectable_value(&mut o.dict, i + 1, m.0); }
                            });
                    });
                    ui.end_row();
                    ui.label("Split to volumes, size");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut o.split).hint_text("e.g. 100 MB").desired_width(110.0));
                        egui::ComboBox::from_id_salt("vols").selected_text("▾").width(20.0).show_ui(ui, |ui| {
                            for v in settings::volume_sizes() {
                                if ui.selectable_label(false, v.as_str()).clicked() { o.split = v.clone(); }
                            }
                        });
                    });
                    ui.end_row();
                    ui.label("Update mode");
                    egui::ComboBox::from_id_salt("u").selected_text(rar::UPDATE_MODES[o.mode]).show_ui(ui, |ui| {
                        for (i, m) in rar::UPDATE_MODES.iter().enumerate() { ui.selectable_value(&mut o.mode, i, *m); }
                    });
                    ui.end_row();
                    ui.label("Password");
                    ui.add(egui::TextEdit::singleline(&mut o.password).password(true).desired_width(180.0));
                    ui.end_row();
                });
                ui.separator();
                ui.label("Archiving options");
                ui.checkbox(&mut o.delete_after, "Delete files after archiving");
                ui.checkbox(&mut o.sfx, "Create SFX archive");
                ui.checkbox(&mut o.solid, "Create solid archive");
                ui.checkbox(&mut o.recovery, "Add recovery record");
                ui.checkbox(&mut o.test, "Test archived files");
                ui.checkbox(&mut o.lock, "Lock archive");
            }
            1 => {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut o.recovery, "Add recovery record, %");
                    ui.add(egui::TextEdit::singleline(&mut o.recovery_pct).desired_width(40.0));
                });
                ui.checkbox(&mut o.encrypt_names, "Encrypt file names (RAR only, needs a password)");
                ui.checkbox(&mut o.lock, "Lock archive");
                ui.checkbox(&mut o.test, "Test archived files");
            }
            2 => {
                ui.checkbox(&mut o.sym_links, "Save symbolic links as links");
                ui.checkbox(&mut o.owner, "Save file owner and group");
                ui.checkbox(&mut o.keep_time, "Keep original archive time");
                ui.checkbox(&mut o.latest_time, "Set archive time to latest file time");
            }
            _ => {
                ui.label("Archive comment");
                ui.add(egui::TextEdit::multiline(&mut d.comment).desired_rows(8).desired_width(440.0));
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(style::button(style::current(), ctx.theme() == egui::Theme::Dark, "OK")).clicked() { act = Act::Ok; }
            if ui.add(style::button(style::current(), ctx.theme() == egui::Theme::Dark, "Cancel")).clicked() { act = Act::Cancel; }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) { act = Act::Cancel; }
    });
    if closed { act = Act::Cancel; }
    act
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dark = ctx.theme() == egui::Theme::Dark;
        if self.applied != Some((self.style, dark)) {
            style::apply(ctx, self.style, dark);
            self.applied = Some((self.style, dark));
        }
        self.poll_job(ctx);
        if let Some((op, dragged)) = drag_out::take_ended() {
            eprintln!("[winrar-rs] drag finished, drop operation = {op}");
            if self.archive.is_none() {
                // dropped on the Trash: remove the original once a copy shows up there
                drag_out::trash_cleanup(dragged);
                self.refresh_rows();
            }
            ctx.request_repaint();
        }
        while let Ok(id) = self.menu_rx.try_recv() { self.handle(&id, ctx); }

        let opened = open_files::take();
        if !opened.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if let Some(p) = opened.into_iter().next() { self.archive = None; self.open_path(p); }
        }

        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(p) = f.path { self.open_path(p); }
        }

        let full = self.cfg.full_title;
        let title = match &self.archive {
            Some(a) => format!("{} - WinRAR", if full { a.path.to_string_lossy().to_string() } else { a.path.file_name().unwrap_or_default().to_string_lossy().to_string() }),
            None => format!("{} - WinRAR", if full { self.cwd.to_string_lossy().to_string() } else { self.cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or("/".into()) }),
        };
        if self.last_top != Some(self.cfg.always_on_top) {
            self.last_top = Some(self.cfg.always_on_top);
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.cfg.always_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
        }
        // percent on the Dock icon while a job runs
        let badge = if self.cfg.dock_progress { self.job.as_ref().map(|j| format!("{}%", (j.total_frac() * 100.0) as u32)) } else { None };
        if badge != self.last_badge {
            macos::set_dock_badge(badge.as_deref());
            self.last_badge = badge;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));

        if self.cli_mode {
            // launched from a Finder Quick Action: show only the dialog / progress window
            egui::CentralPanel::default().show(ctx, |_| {});
            self.ui_dialogs(ctx);
            if self.job.is_none() && self.queue.is_empty() && matches!(self.dialog, Dlg::None) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if matches!(self.dialog, Dlg::None) && self.job.is_none() { self.ui_keys(ctx); }
        self.ui_toolbar(ctx);
        self.ui_address(ctx);
        self.ui_status(ctx);
        self.ui_comment(ctx);
        self.ui_list(ctx);
        self.ui_dialogs(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        macos::set_dock_badge(None);
        if self.cfg.wipe_temp { self.wipe_temp_files(); }
    }
}

impl App {
    fn wipe_temp_files(&self) {
        let root = settings::temp_root();
        for n in ["winrar-rs-view", "winrar-rs-drag", "winrar-rs-newdir"] { let _ = std::fs::remove_dir_all(root.join(n)); }
        for n in ["winrar-rs-comment.txt", "winrar-rs-comment-read.txt"] { let _ = std::fs::remove_file(root.join(n)); }
    }
}

fn main() -> eframe::Result<()> {
    open_files::install();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("WinRAR")
            .with_inner_size([960.0, 600.0])
            .with_min_inner_size([640.0, 360.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    let startup = parse_cli();
    eframe::run_native("WinRAR", options, Box::new(move |cc| Ok(Box::new(App::new(cc, startup)))))
}
