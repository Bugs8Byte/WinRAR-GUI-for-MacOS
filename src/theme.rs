//! WinRAR-style themes. A theme is a folder with `Toolbar/*.png`, `AboutLogo.png`, `WizardLogo.png`,
//! `File.ico`, `RAR.ico` ... (the same layout as the official `*.theme.rar` files).
//! Themes live in ~/Library/Application Support/winrar-rs/themes/<name>/ ; the active one overrides
//! the built-in images wherever the app asks for a themed image.

use crate::rar;
use crate::settings::config_dir;
use eframe::egui::ImageSource;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

static CURRENT: RwLock<Option<PathBuf>> = RwLock::new(None);
static ARCHIVE_ICONS: AtomicBool = AtomicBool::new(true);

pub fn themes_dir() -> PathBuf { config_dir().join("themes") }

/// Names of the installed themes.
pub fn list() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(themes_dir())
        .map(|rd| rd.flatten().filter(|e| e.path().join("Toolbar").is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Makes `name` the active theme ("" = built-in default). `archive_icons` = also replace archive/file icons.
pub fn set_current(name: &str, archive_icons: bool) {
    ARCHIVE_ICONS.store(archive_icons, Ordering::Relaxed);
    let dir = if name.is_empty() { None } else { Some(themes_dir().join(name)).filter(|d| d.join("Toolbar").is_dir()) };
    if let Some(d) = &dir { convert_icons(d); }
    *CURRENT.write().unwrap() = dir;
}

pub fn current_dir() -> Option<PathBuf> { CURRENT.read().unwrap().clone() }

/// Themed image `rel` (for example "Toolbar/Add.png") or `default` when the theme has none.
pub fn image(rel: &str, default: ImageSource<'static>) -> ImageSource<'static> {
    if let Some(dir) = CURRENT.read().unwrap().as_ref() {
        let p = dir.join(rel);
        if p.is_file() {
            return ImageSource::Uri(Cow::Owned(format!("file://{}", p.display())));
        }
    }
    default
}

/// Like `image`, but only when the theme should also replace archive/file icons.
pub fn archive_image(rel: &str, default: ImageSource<'static>) -> ImageSource<'static> {
    if ARCHIVE_ICONS.load(Ordering::Relaxed) { image(rel, default) } else { default }
}

/// Theme `.ico` files are converted once to `.png` next to them (the image loader reads PNG reliably).
fn convert_icons(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().map_or(false, |x| x.eq_ignore_ascii_case("ico")) {
            let png = p.with_extension("png");
            if !png.exists() {
                if let Ok(img) = image::open(&p) { let _ = img.save(&png); }
            }
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() { copy_dir(&src, &dst)?; } else { std::fs::copy(&src, &dst)?; }
    }
    Ok(())
}

/// Finds the folder that contains `Toolbar/` (root, or one/two levels below).
fn find_root(dir: &Path, depth: u32) -> Option<PathBuf> {
    if dir.join("Toolbar").is_dir() { return Some(dir.to_path_buf()); }
    if depth == 0 { return None; }
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        if e.path().is_dir() {
            if let Some(r) = find_root(&e.path(), depth - 1) { return Some(r); }
        }
    }
    None
}

/// Adds a theme from a `.theme.rar`, a `.zip` or a theme folder. Returns the installed theme's name.
pub fn import(src: &Path, tools: &rar::Tools) -> Result<String, String> {
    let file_name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut name = file_name.clone();
    for suffix in [".rar", ".zip", ".theme"] {
        if let Some(n) = name.strip_suffix(suffix) { name = n.to_string(); }
    }
    if name.is_empty() { return Err("Invalid theme name".into()); }
    let tmp = themes_dir().join(format!(".import-{name}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;

    let extracted = if src.is_dir() {
        copy_dir(src, &tmp).map_err(|e| e.to_string())
    } else {
        let bin = tools.reader_for(src).cloned().ok_or("No tool is available to unpack this theme (install rar/unrar)")?;
        let o = rar::ExtractOpts { dest: tmp.to_string_lossy().to_string(), ..Default::default() };
        let (ok, out) = rar::run(&rar::Cmd { bin: bin.clone(), args: rar::extract_args(&bin, &o, src, &None), cwd: None });
        if ok { Ok(()) } else { Err(out) }
    };
    if let Err(e) = extracted {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let Some(root) = find_root(&tmp, 2) else {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err("This does not look like a WinRAR theme (no Toolbar folder found).".into());
    };
    let dest = themes_dir().join(&name);
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&root, &dest).or_else(|_| copy_dir(&root, &dest)).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    convert_icons(&dest);
    Ok(name)
}

pub fn delete(name: &str) {
    if name.is_empty() || name.contains('/') { return; }
    let _ = std::fs::remove_dir_all(themes_dir().join(name));
}
