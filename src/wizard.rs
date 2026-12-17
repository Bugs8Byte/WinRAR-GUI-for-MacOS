//! Copy of the Windows WinRAR "Wizard": magic-wand logo + explanation on top, options below,
//! separator, and a right-aligned  < Back | Next > | Cancel | Help  button row.
//! Keyboard: Alt+letter accelerators (underlines appear while Alt/Option is held, like Windows),
//! Enter = default button (Next/Finish), Esc = Cancel.

use crate::rar;
use crate::style::UiStyle;
use eframe::egui::{self, text::LayoutJob, Align, Color32, Key, Layout, RichText, Stroke, TextFormat, Vec2};
use std::path::{Path, PathBuf};

pub struct Wiz {
    pub step: usize,
    /// 0 = Unpack an archive, 1 = Create a new archive, 2 = Add files to already existing archive
    pub op: usize,
    pub archive: String,
    pub dest: String,
    pub subfolder: bool,
    /// Items may come from any folders; they are stored by name, grouped per source folder.
    pub files: Vec<PathBuf>,
    pub picked: Option<usize>,
    pub name: String,
    pub format: usize,
    pub method: usize,
    pub sfx: bool,
    pub recovery: bool,
    pub password: String,
}

impl Default for Wiz {
    fn default() -> Self {
        Wiz {
            step: 0, op: 0, archive: String::new(), dest: String::new(), subfolder: false, files: vec![],
            picked: None, name: "Archive.rar".into(), format: 0, method: 3, sfx: false, recovery: false,
            password: String::new(),
        }
    }
}

pub enum WizAct { Keep, Cancel, Finish }

const LAST_STEP: usize = 2;
const BLUE: Color32 = Color32::from_rgb(0, 120, 215);

/// True when `key` was pressed together with Alt/Option this frame. Uses the physical key, because
/// on macOS Option+letter produces a different character (å, ∫ ...).
fn alt_key(ctx: &egui::Context, key: Key) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|e| matches!(e,
            egui::Event::Key { key: k, physical_key: pk, pressed: true, modifiers, .. }
                if modifiers.alt && (*k == key || *pk == Some(key))))
    })
}

/// Label with the accelerator letter (at char index `idx`) underlined while Alt is held.
fn ul(ui: &egui::Ui, s: &str, idx: usize, show: bool) -> LayoutJob {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let mut job = LayoutJob::default();
    for (i, c) in s.chars().enumerate() {
        let underline = if show && i == idx { Stroke::new(1.0, color) } else { Stroke::NONE };
        job.append(&c.to_string(), 0.0, TextFormat { font_id: font.clone(), color, underline, ..Default::default() });
    }
    job
}

/// Wizard button, 111x32 like the native one. Classic+dark uses white buttons with black text.
fn wbtn(ui: &egui::Ui, st: UiStyle, dark: bool, text: &str, idx: Option<usize>, show: bool, default: bool) -> egui::Button<'static> {
    let classic_dark = st == UiStyle::Classic && dark;
    let color = if classic_dark { Color32::BLACK } else { ui.visuals().text_color() };
    let font = egui::TextStyle::Button.resolve(ui.style());
    let mut job = LayoutJob::default();
    for (i, c) in text.chars().enumerate() {
        let underline = if show && Some(i) == idx { Stroke::new(1.0, color) } else { Stroke::NONE };
        job.append(&c.to_string(), 0.0, TextFormat { font_id: font.clone(), color, underline, ..Default::default() });
    }
    let mut b = egui::Button::new(job).min_size(Vec2::new(111.0, 32.0));
    if classic_dark {
        b = b.fill(Color32::WHITE).stroke(Stroke::new(1.0, if default { BLUE } else { Color32::from_rgb(173, 173, 173) }));
    } else if default && st == UiStyle::Classic {
        b = b.stroke(Stroke::new(1.0, BLUE));
    }
    b
}

impl Wiz {
    fn title(&self) -> &'static str {
        match (self.op, self.step) {
            (_, 0) => "Choose the operation",
            (0, 1) | (2, 1) => "Choose the archive",
            (0, 2) => "Choose the destination folder",
            (1, 1) | (2, 2) => "Select the files",
            _ => "Archive name and parameters",
        }
    }

    fn intro(&self) -> &'static str {
        match (self.op, self.step) {
            (_, 0) => "Please choose what you wish to do and press \"Next\" button.\nFor example, if you need to extract contents of RAR, ZIP or other archive file, select \"Unpack an archive\".",
            (0, 1) => "Please select the archive you wish to unpack and press \"Next\" button.",
            (2, 1) => "Please select the existing archive to which you wish to add files and press \"Next\" button.",
            (0, 2) => "Please choose the folder where the files will be extracted and press \"Finish\" button.",
            (1, 1) => "Please add the files and folders you wish to place into the new archive and press \"Next\" button.",
            (2, 2) => "Please add the files and folders you wish to place into the archive and press \"Finish\" button.",
            _ => "Please enter the archive name and choose its parameters, then press \"Finish\" button.",
        }
    }

    fn can_next(&self) -> bool {
        match (self.op, self.step) {
            (_, 0) => true,
            (0, 1) | (2, 1) => Path::new(self.archive.trim()).is_file(),
            (0, 2) => !self.dest.trim().is_empty(),
            (1, 1) | (2, 2) => !self.files.is_empty(),
            _ => !self.name.trim().is_empty(),
        }
    }
}

fn file_list(ui: &mut egui::Ui, ctx: &egui::Context, w: &mut Wiz, st: UiStyle, dark: bool, show: bool) {
    egui::Frame::none()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(Stroke::new(1.0, ui.visuals().window_stroke.color))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(150.0).min_scrolled_height(150.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_min_width(440.0);
                for (i, f) in w.files.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Image::new(crate::icon_for(f.is_dir(), &f.to_string_lossy())).fit_to_exact_size(Vec2::splat(16.0)));
                        if ui.selectable_label(w.picked == Some(i), crate::rtl::display(&f.display().to_string())).clicked() {
                            w.picked = Some(i);
                        }
                    });
                }
            });
        });
    ui.horizontal(|ui| {
        // Alt+A = Add files, Alt+O = Add folder, Alt+R = Remove
        if ui.add(wbtn(ui, st, dark, "Add files…", Some(0), show, false)).clicked() || alt_key(ctx, Key::A) {
            if let Some(p) = rfd::FileDialog::new().pick_files() { add_paths(w, p); }
        }
        if ui.add(wbtn(ui, st, dark, "Add folder…", Some(5), show, false)).clicked() || alt_key(ctx, Key::O) {
            if let Some(p) = rfd::FileDialog::new().pick_folder() { add_paths(w, vec![p]); }
        }
        let can_remove = w.picked.is_some();
        if ui.add_enabled(can_remove, wbtn(ui, st, dark, "Remove", Some(0), show, false)).clicked() || (can_remove && alt_key(ctx, Key::R)) {
            if let Some(i) = w.picked.take() { if i < w.files.len() { w.files.remove(i); } }
        }
    });
    if crate::plan_groups(&w.files).iter().any(|g| !g.prefix.is_empty()) {
        let note = RichText::new("Items with the same name from different folders are stored in a subfolder named after their source folder.").small();
        ui.label(if st == UiStyle::MacOs { note.color(Color32::from_rgb(142, 142, 147)) } else { note.weak() });
    }
}

fn add_paths(w: &mut Wiz, paths: Vec<PathBuf>) {
    for p in paths {
        if !w.files.contains(&p) { w.files.push(p); }
    }
}

/// `label_idx`/`label_key`: accelerator that focuses the edit box. Alt+R = Browse.
fn path_row(ui: &mut egui::Ui, ctx: &egui::Context, st: UiStyle, dark: bool, show: bool, label: &str, label_key: Key, value: &mut String, folder: bool) {
    let job = ul(ui, label, 0, show);
    ui.label(job);
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(value).desired_width(330.0));
        if alt_key(ctx, label_key) { r.request_focus(); }
        if ui.add(wbtn(ui, st, dark, "Browse…", Some(1), show, false)).clicked() || alt_key(ctx, Key::R) {
            let d = rfd::FileDialog::new();
            let res = if folder { d.pick_folder() } else { d.pick_file() };
            if let Some(p) = res { *value = p.to_string_lossy().to_string(); }
        }
    });
}

pub fn show(ctx: &egui::Context, st: UiStyle, dark: bool, w: &mut Wiz) -> WizAct {
    let mut act = WizAct::Keep;
    let title = format!("Wizard:  {}", w.title());
    let mut go_next = false;
    let mut go_back = false;

    let closed = crate::native_window(ctx, "wizard_window", &title, [700.0, 560.0], |ui| {
            let ctx = ui.ctx().clone();
            let ctx = &ctx;
            let show_ul = ctx.input(|i| i.modifiers.alt);

            // On macOS Option+letter also sends a typed character (å, ∫ ...); drop it when the keystroke was an accelerator
            const ACCEL_KEYS: [Key; 15] = [Key::A, Key::B, Key::C, Key::D, Key::F, Key::H, Key::M, Key::N, Key::O, Key::P, Key::R, Key::S, Key::U, Key::V, Key::Z];
            if ACCEL_KEYS.iter().any(|k| alt_key(ctx, *k)) {
                ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
            }
            // ---- keyboard accelerators (handled before drawing so the page updates this frame)
            if w.step == 0 {
                if alt_key(ctx, Key::U) { w.op = 0; }
                if alt_key(ctx, Key::C) { w.op = 1; }
                if alt_key(ctx, Key::A) { w.op = 2; }
            }
                      let last = w.step == LAST_STEP;
            go_next = alt_key(ctx, Key::N) && !last || alt_key(ctx, Key::F) && last;
            go_back = alt_key(ctx, Key::B);
            if ctx.input(|i| i.key_pressed(Key::Enter)) && !ctx.wants_keyboard_input() { go_next = true; }
            if alt_key(ctx, Key::H) {
                let _ = std::process::Command::new("open").arg("https://www.rarlab.com/rar_add.htm").spawn();
            }
            if ctx.input(|i| i.key_pressed(Key::Escape)) { act = WizAct::Cancel; }

            // ---- top: magic wand + explanation (text column starts at x = 141 like the original)
            ui.horizontal_top(|ui| {
                ui.add_space(12.0);
                ui.add(egui::Image::new(crate::theme::image("WizardLogo.png", egui::include_image!("../assets/wizard_wand.png"))).fit_to_exact_size(Vec2::new(100.0, 95.0)));
                ui.add_space(21.0);
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.set_width(480.0);
                    ui.add(egui::Label::new(RichText::new(w.intro()).size(14.5)).wrap());
                });
            });
            ui.add_space(50.0);

            // ---- body
            ui.horizontal_top(|ui| {
                ui.add_space(133.0);
                ui.vertical(|ui| {
                    ui.set_min_height(210.0);
                    match (w.op, w.step) {
                        (_, 0) => {
                            ui.spacing_mut().item_spacing.y = 14.0;
                            for (i, t) in ["Unpack an archive", "Create a new archive", "Add files to already existing archive"].iter().enumerate() {
                                let lbl = ul(ui, t, 0, show_ul);
                                ui.radio_value(&mut w.op, i, lbl);
                            }
                        }
                        (0, 1) | (2, 1) => {
                            ui.add_space(20.0);
                            path_row(ui, ctx, st, dark, show_ul, "Archive name", Key::A, &mut w.archive, false);
                        }
                        (0, 2) => {
                            ui.add_space(20.0);
                            path_row(ui, ctx, st, dark, show_ul, "Destination folder", Key::D, &mut w.dest, true);
                            ui.add_space(6.0);
                            // Alt+C toggles the checkbox
                            let lbl = ul(ui, "Create a subfolder named after the archive", 0, show_ul);
                            ui.checkbox(&mut w.subfolder, lbl);
                            if alt_key(ctx, Key::C) { w.subfolder = !w.subfolder; }
                        }
                        (1, 1) | (2, 2) => file_list(ui, ctx, w, st, dark, show_ul),
                        _ => {
                            // Alt+A name, Alt+R RAR, Alt+Z ZIP, Alt+M method, Alt+S SFX, Alt+V recovery record, Alt+P password
                            let lbl = ul(ui, "Archive name", 0, show_ul);
                            ui.label(lbl);
                            let r = ui.add(egui::TextEdit::singleline(&mut w.name).desired_width(330.0));
                            if alt_key(ctx, Key::A) { r.request_focus(); }
                            ui.horizontal(|ui| {
                                ui.label("Archive format");
                                let l1 = ul(ui, "RAR", 0, show_ul);
                                ui.radio_value(&mut w.format, 0, l1);
                                let l2 = ul(ui, "ZIP", 0, show_ul);
                                ui.radio_value(&mut w.format, 2, l2);
                            });
                            if alt_key(ctx, Key::R) { w.format = 0; }
                            if alt_key(ctx, Key::Z) { w.format = 2; }
                            ui.horizontal(|ui| {
                                let lbl = ul(ui, "Compression method", 12, show_ul);
                                ui.label(lbl);
                                let cb = egui::ComboBox::from_id_salt("wiz_method").selected_text(rar::METHODS[w.method]).show_ui(ui, |ui| {
                                    for (i, m) in rar::METHODS.iter().enumerate() { ui.selectable_value(&mut w.method, i, *m); }
                                });
                                if alt_key(ctx, Key::M) { cb.response.request_focus(); }
                            });
                            let rar_only = w.format != 2;
                            let l3 = ul(ui, "Create SFX archive", 7, show_ul);
                            ui.add_enabled(rar_only, egui::Checkbox::new(&mut w.sfx, l3));
                            if rar_only && alt_key(ctx, Key::S) { w.sfx = !w.sfx; }
                            let l4 = ul(ui, "Add recovery record", 8, show_ul);
                            ui.add_enabled(rar_only, egui::Checkbox::new(&mut w.recovery, l4));
                            if rar_only && alt_key(ctx, Key::V) { w.recovery = !w.recovery; }
                            ui.horizontal(|ui| {
                                let lbl = ul(ui, "Password", 0, show_ul);
                                ui.label(lbl);
                                let r = ui.add(egui::TextEdit::singleline(&mut w.password).password(true).desired_width(200.0));
                                if alt_key(ctx, Key::P) { r.request_focus(); }
                            });
                        }
                    }
                });
            });

            // ---- bottom: separator + buttons
            let rest = ui.available_height() - 56.0;
            if rest > 0.0 { ui.add_space(rest); }
            ui.separator();
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 11.0;
                ui.add_space(8.0);
                if ui.add(wbtn(ui, st, dark, "Help", Some(0), show_ul, false)).clicked() {
                    let _ = std::process::Command::new("open").arg("https://www.rarlab.com/rar_add.htm").spawn();
                }
                if ui.add(wbtn(ui, st, dark, "Cancel", None, show_ul, false)).clicked() { act = WizAct::Cancel; }
                let (next_text, next_idx) = if last { ("Finish", 0) } else { ("Next >", 0) };
                if ui.add_enabled(w.can_next(), wbtn(ui, st, dark, next_text, Some(next_idx), show_ul, true)).clicked() { go_next = true; }
                if ui.add_enabled(w.step > 0, wbtn(ui, st, dark, "< Back", Some(2), show_ul, false)).clicked() { go_back = true; }
            });
        });

    let last = w.step == LAST_STEP;
    if go_back && w.step > 0 { w.step -= 1; }
    if go_next && w.can_next() {
        if last { act = WizAct::Finish; } else { w.step += 1; }
    }
    if closed { act = WizAct::Cancel; }
    act
}
