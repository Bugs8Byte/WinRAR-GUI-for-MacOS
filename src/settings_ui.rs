//! The Settings window: page list on the left, page content on the right, OK / Cancel / Help below.
//! It edits a copy (`draft`) of the settings; the caller applies it when OK is pressed.

use crate::macos;
use crate::rar;
use crate::settings::Settings;
use crate::style::{self, UiStyle};
use eframe::egui::{self, RichText, Stroke};

pub enum SAction {
    EditProfile,
    ClearHistory,
    OpenThemes,
    InstallQuickActions(u32),
    RemoveQuickActions,
    ShowLog,
}

pub struct SettingsOut {
    /// Some(true) = OK, Some(false) = Cancel
    pub done: Option<bool>,
    pub actions: Vec<SAction>,
}

pub struct SettingsState {
    pub draft: Settings,
    pub page: usize,
    /// (extension, UTI, wanted now, was already our default)
    pub assoc: Vec<(String, String, bool, bool)>,
    pub note: String,
}

impl SettingsState {
    pub fn new(cfg: &Settings) -> Self {
        let assoc = macos::ASSOCIATIONS
            .iter()
            .map(|(ext, uti)| {
                let on = macos::is_default(uti, macos::BUNDLE_ID);
                (ext.to_string(), uti.to_string(), on, on)
            })
            .collect();
        SettingsState { draft: cfg.clone(), page: 0, assoc, note: String::new() }
    }
}

const PAGES: [&str; 8] = ["Interface", "System", "Compression", "Paths", "File list", "Viewer", "Security", "Integration"];

fn group(ui: &mut egui::Ui, title: &str, f: impl FnOnce(&mut egui::Ui)) {
    ui.label(RichText::new(title).strong());
    egui::Frame::none()
        .stroke(Stroke::new(1.0, ui.visuals().window_stroke.color))
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            f(ui);
        });
    ui.add_space(6.0);
}

fn path_field(ui: &mut egui::Ui, st: UiStyle, dark: bool, value: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 100.0).max(100.0);
        ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(w));
        if ui.add(style::button(st, dark, "Browse…")).clicked() {
            if let Some(p) = rfd::FileDialog::new().pick_folder() { *value = p.to_string_lossy().to_string(); }
        }
    });
}

/// One entry of the page list (left aligned, full-width highlight).
fn page_item(ui: &mut egui::Ui, selected: bool, text: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    if selected {
        ui.painter().rect_filled(rect, 0.0, ui.visuals().selection.bg_fill);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = if selected { egui::Color32::WHITE } else { ui.visuals().text_color() };
    ui.painter().text(egui::pos2(rect.left() + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, text,
        egui::TextStyle::Body.resolve(ui.style()), color);
    resp.clicked()
}

struct Pair<'a> {
    s: &'a mut SettingsState,
    out: &'a mut SettingsOut,
}

pub fn show(ctx: &egui::Context, st: UiStyle, dark: bool, s: &mut SettingsState) -> SettingsOut {
    let mut out = SettingsOut { done: None, actions: vec![] };
    let mut pair = Pair { s, out: &mut out };
    let closed = crate::native_window_footer(
        ctx, "settings_window", "Settings", [820.0, 600.0], &mut pair,
        |ui, p| footer(ui, st, dark, p.out),
        |ui, p| content(ui, st, dark, p.s, p.out),
    );
    if closed { out.done = Some(false); }
    out
}

/// OK / Cancel / Help (always visible at the bottom of the window).
fn footer(ui: &mut egui::Ui, st: UiStyle, dark: bool, out: &mut SettingsOut) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui.add(style::button(st, dark, "Help")).clicked() {
            let _ = std::process::Command::new("open").arg("https://www.rarlab.com/rar_add.htm").spawn();
        }
        if ui.add(style::button(st, dark, "Cancel")).clicked() { out.done = Some(false); }
        if ui.add(style::button(st, dark, "OK")).clicked() { out.done = Some(true); }
    });
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) { out.done = Some(false); }
}

fn content(ui: &mut egui::Ui, st: UiStyle, dark: bool, s: &mut SettingsState, out: &mut SettingsOut) {
    let body_h = (ui.available_height() - 4.0).max(200.0);
    let total_w = ui.available_width();
    ui.horizontal_top(|ui| {
        // ---- page list
        let list = ui.allocate_ui_with_layout(egui::vec2(150.0, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
            for (i, name) in PAGES.iter().enumerate() {
                if page_item(ui, s.page == i, name) { s.page = i; }
            }
        });
        // thin vertical divider between list and page
        let r = list.response.rect;
        let line = ui.visuals().widgets.noninteractive.bg_stroke;
        ui.painter().vline(r.right() + 6.0, r.y_range(), line);
        ui.add_space(14.0);
        // ---- page content
        let w = (total_w - 150.0 - 14.0 - ui.spacing().item_spacing.x * 2.0 - 8.0).max(300.0);
        ui.allocate_ui_with_layout(egui::vec2(w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let page = s.page;
                let d = &mut s.draft;
                match page {
                    0 => interface(ui, st, dark, d, out),
                    1 => system(ui, d, out),
                    2 => compression(ui, st, dark, d, out),
                    3 => paths(ui, st, dark, d),
                    4 => file_list(ui, d),
                    5 => viewer(ui, st, dark, d),
                    6 => security(ui, d),
                    _ => integration(ui, d, &mut s.assoc, &mut s.note, out),
                }
            });
        });
    });
}

fn interface(ui: &mut egui::Ui, st: UiStyle, dark: bool, d: &mut Settings, out: &mut SettingsOut) {
    ui.columns(2, |c| {
        group(&mut c[0], "Color mode", |ui| {
            ui.radio_value(&mut d.theme, 0, "System default");
            ui.radio_value(&mut d.theme, 1, "Light");
            ui.radio_value(&mut d.theme, 2, "Dark");
        });
        group(&mut c[0], "Appearance", |ui| {
            ui.radio_value(&mut d.style, UiStyle::Classic, "Classic (Windows look)");
            ui.radio_value(&mut d.style, UiStyle::MacOs, "macOS");
        });
        group(&mut c[0], "History", |ui| {
            ui.checkbox(&mut d.history, "Keep archives history (Recent Items)");
            if ui.add(style::button(st, dark, "Clear history")).clicked() { out.actions.push(SAction::ClearHistory); }
        });
        group(&mut c[0], "Toolbar", |ui| {
            egui::ComboBox::from_id_salt("tb_size")
                .selected_text(if d.toolbar_small { "Small buttons" } else { "Large buttons" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut d.toolbar_small, false, "Large buttons");
                    ui.selectable_value(&mut d.toolbar_small, true, "Small buttons");
                });
            ui.checkbox(&mut d.toolbar_text, "Show buttons text");
            if ui.add(style::button(st, dark, "Themes…")).clicked() { out.actions.push(SAction::OpenThemes); }
        });

        group(&mut c[1], "Miscellaneous", |ui| {
            ui.checkbox(&mut d.wizard_on_start, "Activate Wizard on start");
            ui.checkbox(&mut d.sound, "Enable sound");
            ui.checkbox(&mut d.show_comment, "Show archive comment");
            ui.checkbox(&mut d.comment_wrap, "Word wrap in comment");
            ui.checkbox(&mut d.always_on_top, "Always on top");
            ui.checkbox(&mut d.full_title, "Full paths in title bar");
            ui.checkbox(&mut d.dock_progress, "Show progress on Dock icon");
            ui.checkbox(&mut d.show_hidden, "Show hidden files");
        });
    });
}

fn system(ui: &mut egui::Ui, d: &mut Settings, out: &mut SettingsOut) {
    ui.columns(2, |c| {
        group(&mut c[0], "Performance", |ui| {
            ui.checkbox(&mut d.low_priority, "Low priority");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut d.threads).range(0..=64));
                ui.label("threads (0 = automatic)");
            });
        });
        group(&mut c[1], "Logging", |ui| {
            ui.checkbox(&mut d.log_errors, "Log errors to file");
            ui.add_enabled_ui(d.log_errors, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Limit log file size to");
                    ui.add(egui::DragValue::new(&mut d.log_limit_kb).range(10..=100_000));
                    ui.label("KB");
                });
            });
            if ui.button("Show log in Finder").clicked() { out.actions.push(SAction::ShowLog); }
        });
    });
}

fn compression(ui: &mut egui::Ui, st: UiStyle, dark: bool, d: &mut Settings, out: &mut SettingsOut) {
    group(ui, "Compression profile", |ui| {
        let p = &d.profile;
        let fmt = ["RAR", "RAR4", "ZIP"][p.format.min(2)];
        ui.label(format!("Default for new archives: {fmt}, {} compression{}{}", rar::METHODS[p.method.min(5)],
            if p.solid { ", solid" } else { "" }, if p.recovery { ", recovery record" } else { "" }));
        ui.horizontal(|ui| {
            if ui.add(style::button(st, dark, "Create default…")).clicked() { out.actions.push(SAction::EditProfile); }
            if ui.add(style::button(st, dark, "Reset")).clicked() { d.profile = rar::AddOptions::default(); }
        });
    });
    group(ui, "Predefined values: volume sizes (one per line)", |ui| {
        ui.add(egui::TextEdit::multiline(&mut d.volume_sizes).desired_rows(5).desired_width(f32::INFINITY));
    });
    group(ui, "File types to open as archives first", |ui| {
        ui.add(egui::TextEdit::singleline(&mut d.open_as_archive).hint_text("*.sfx").desired_width(f32::INFINITY));
    });
}

fn paths(ui: &mut egui::Ui, st: UiStyle, dark: bool, d: &mut Settings) {
    group(ui, "Folder for temporary files", |ui| {
        path_field(ui, st, dark, &mut d.temp_dir, "System default");
    });
    group(ui, "Start-up folder", |ui| {
        path_field(ui, st, dark, &mut d.startup_dir, "Home folder");
        ui.checkbox(&mut d.restore_last, "Restore last working folder on start-up");
    });
    group(ui, "Default folder for archives", |ui| {
        path_field(ui, st, dark, &mut d.default_archive_dir, "Same folder as the files");
    });
    group(ui, "Default folder for extracted files", |ui| {
        path_field(ui, st, dark, &mut d.default_extract_dir, "Same folder as the archive");
        ui.checkbox(&mut d.append_name, "Append archive name to path");
    });
}

fn file_list(ui: &mut egui::Ui, d: &mut Settings) {
    ui.columns(2, |c| {
        group(&mut c[0], "List type", |ui| {
            ui.radio_value(&mut d.list_mode, true, "List view");
            ui.radio_value(&mut d.list_mode, false, "Details");
        });
        group(&mut c[0], "List style", |ui| {
            ui.checkbox(&mut d.grid_lines, "Show grid lines");
        });
        group(&mut c[0], "Columns (Details view)", |ui| {
            for (bit, name) in [(0, "Size"), (1, "Packed size"), (2, "Type"), (3, "Modified"), (4, "CRC32")] {
                let mut on = d.columns & (1 << bit) != 0;
                if ui.checkbox(&mut on, name).changed() {
                    if on { d.columns |= 1 << bit; } else { d.columns &= !(1 << bit); }
                }
            }
        });
        group(&mut c[1], "Selection", |ui| {
            ui.radio_value(&mut d.single_click, true, "Single click to open an item");
            ui.radio_value(&mut d.single_click, false, "Double click to open an item");
        });
        group(&mut c[1], "Files", |ui| {
            ui.checkbox(&mut d.archives_first, "Show archives first");
            ui.checkbox(&mut d.show_seconds, "Show seconds");
            ui.checkbox(&mut d.exact_sizes, "Exact sizes");
        });
        group(&mut c[1], "Font size", |ui| {
            let mut custom = d.font_size >= 8.0;
            if ui.checkbox(&mut custom, "Custom size").changed() { d.font_size = if custom { 14.0 } else { 0.0 }; }
            if custom { ui.add(egui::Slider::new(&mut d.font_size, 9.0..=24.0).suffix(" pt")); }
        });
    });
}

fn viewer(ui: &mut egui::Ui, st: UiStyle, dark: bool, d: &mut Settings) {
    ui.columns(2, |c| {
        group(&mut c[0], "Viewer type", |ui| {
            ui.radio_value(&mut d.viewer_type, 0, "Internal viewer");
            ui.radio_value(&mut d.viewer_type, 1, "External viewer");
            ui.radio_value(&mut d.viewer_type, 2, "Associated program");
            ui.radio_value(&mut d.viewer_type, 3, "Ask");
        });
        group(&mut c[1], "Internal viewer", |ui| {
            ui.checkbox(&mut d.viewer_autodetect, "Autodetect encoding");
            ui.checkbox(&mut d.viewer_wrap, "Word wrap");
        });
    });
    group(ui, "External viewer name (application)", |ui| {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 100.0).max(100.0);
            ui.add(egui::TextEdit::singleline(&mut d.external_viewer).hint_text("e.g. /Applications/TextEdit.app").desired_width(w));
            if ui.add(style::button(st, dark, "Browse…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("Applications", &["app"]).pick_file() {
                    d.external_viewer = p.to_string_lossy().to_string();
                }
            }
        });
    });
    ui.label(RichText::new("Binary files (PDF, images ...) always use the associated program unless \"Open in internal viewer\" is chosen.").small().weak());
}

fn security(ui: &mut egui::Ui, d: &mut Settings) {
    group(ui, "Prohibited file types", |ui| {
        ui.checkbox(&mut d.exclude_on, "File types to exclude from extracting");
        ui.add_enabled(d.exclude_on, egui::TextEdit::singleline(&mut d.exclude_types).desired_width(f32::INFINITY));
    });
    group(ui, "Propagate the download quarantine flag", |ui| {
        egui::ComboBox::from_id_salt("quar")
            .selected_text(["Never", "For executables and installers", "For all extracted files"][d.quarantine_mode.min(2) as usize])
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut d.quarantine_mode, 0, "Never");
                ui.selectable_value(&mut d.quarantine_mode, 1, "For executables and installers");
                ui.selectable_value(&mut d.quarantine_mode, 2, "For all extracted files");
            });
        ui.add_enabled(d.quarantine_mode == 1, egui::TextEdit::multiline(&mut d.quarantine_patterns).desired_rows(3).desired_width(f32::INFINITY));
        ui.label(RichText::new("If the archive was downloaded, extracted files get the same flag, so macOS Gatekeeper checks them.").small().weak());
    });
    group(ui, "Wipe temporary files", |ui| {
        ui.radio_value(&mut d.wipe_temp, false, "Never");
        ui.radio_value(&mut d.wipe_temp, true, "When the app quits");
    });
}

fn integration(ui: &mut egui::Ui, d: &mut Settings, assoc: &mut [(String, String, bool, bool)], note: &mut String, out: &mut SettingsOut) {
    let bundled = macos::is_bundled();
    group(ui, "Associate WinRAR with", |ui| {
        if !bundled {
            ui.label(RichText::new("Run the installed WinRAR.app (./bundle.sh install) to change file associations.").small().weak());
        }
        ui.add_enabled_ui(bundled, |ui| {
            ui.columns(2, |c| {
                for (i, a) in assoc.iter_mut().enumerate() {
                    c[i % 2].checkbox(&mut a.2, a.0.as_str());
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Toggle all").clicked() {
                    let all_on = assoc.iter().all(|a| a.2);
                    for a in assoc.iter_mut() { a.2 = !all_on; }
                }
            });
        });
        ui.label(RichText::new("Applied when you press OK. Unchecking gives a type back to the app that opened it before (or to macOS's own app).").small().weak());
    });
    group(ui, "Finder right-click actions (Quick Actions)", |ui| {
        for (i, (title, _, _)) in macos::QUICK_ACTIONS.iter().enumerate() {
            let mut on = d.qa_mask & (1 << i) != 0;
            if ui.checkbox(&mut on, title.trim_start_matches("WinRAR - ")).changed() {
                if on { d.qa_mask |= 1 << i; } else { d.qa_mask &= !(1 << i); }
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Install / update").clicked() { out.actions.push(SAction::InstallQuickActions(d.qa_mask)); *note = "Quick Actions updated.".into(); }
            if ui.button("Remove all").clicked() { out.actions.push(SAction::RemoveQuickActions); *note = "Quick Actions removed.".into(); }
        });
        if !note.is_empty() { ui.label(note.as_str()); }
    });
    group(ui, "User defined archive extensions", |ui| {
        ui.add(egui::TextEdit::singleline(&mut d.user_exts).hint_text("e.g. cbr cbz epub").desired_width(f32::INFINITY));
    });
}
