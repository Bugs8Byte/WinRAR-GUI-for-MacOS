//! Two interchangeable looks:
//!  * Classic – a faithful copy of the Windows WinRAR look (flat, square, small rows,
//!    Windows-blue selection, white dialog buttons even in dark mode).
//!  * MacOs   – softer macOS look (rounded corners, roomier rows, Apple palette).

use eframe::egui::{self, Color32, FontId, Rounding, Stroke, TextStyle, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UiStyle {
    Classic,
    MacOs,
}

impl UiStyle {
    pub fn key(self) -> &'static str {
        match self { UiStyle::Classic => "classic", UiStyle::MacOs => "macos" }
    }
    pub fn from_key(s: &str) -> UiStyle {
        if s.trim() == "macos" { UiStyle::MacOs } else { UiStyle::Classic }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }

/// (header height, row height)
pub fn heights(st: UiStyle) -> (f32, f32) {
    match st { UiStyle::Classic => (22.0, 18.0), UiStyle::MacOs => (28.0, 24.0) }
}

/// Colour of progress bars: WinRAR green vs. Apple blue.
pub fn bar_color(st: UiStyle, dark: bool) -> Color32 {
    match st {
        UiStyle::Classic => rgb(6, 176, 37),
        UiStyle::MacOs => if dark { rgb(10, 132, 255) } else { rgb(0, 122, 255) },
    }
}

static CURRENT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Style that was last applied (lets free-standing dialog helpers pick the right button look).
pub fn current() -> UiStyle {
    if CURRENT.load(std::sync::atomic::Ordering::Relaxed) == 1 { UiStyle::MacOs } else { UiStyle::Classic }
}

pub fn apply(ctx: &egui::Context, st: UiStyle, dark: bool) {
    CURRENT.store(if st == UiStyle::MacOs { 1 } else { 0 }, std::sync::atomic::Ordering::Relaxed);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };

    // palette: (panel/window, list & text-edit background, text, selection, line, button, button-hover, button-down, accent-line)
    let (panel, extreme, text, sel, line) = match (st, dark) {
        (UiStyle::Classic, false) => (rgb(240, 240, 240), Color32::WHITE, Color32::BLACK, rgb(0, 120, 215), rgb(160, 160, 160)),
        (UiStyle::Classic, true) => (rgb(38, 38, 38), rgb(30, 30, 30), Color32::WHITE, rgb(0, 120, 215), rgb(90, 90, 90)),
        (UiStyle::MacOs, false) => (rgb(242, 242, 247), Color32::WHITE, rgb(28, 28, 30), rgb(0, 122, 255), rgb(216, 216, 220)),
        (UiStyle::MacOs, true) => (rgb(42, 42, 42), rgb(51, 51, 51), rgb(242, 242, 247), rgb(52, 120, 246), rgb(74, 74, 77)),
    };
    v.panel_fill = panel;
    v.window_fill = panel;
    v.extreme_bg_color = extreme;
    v.faint_bg_color = if st == UiStyle::MacOs {
        // subtle alternating rows (Finder-like). Note: Color32 is premultiplied, so use *_alpha constructors
        if dark { Color32::from_white_alpha(9) } else { Color32::from_black_alpha(8) }
    } else if dark {
        rgb(255, 255, 255).linear_multiply(0.04)
    } else {
        rgb(0, 0, 0).linear_multiply(0.035)
    };
    v.selection.bg_fill = sel;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = sel;
    v.window_stroke = Stroke::new(1.0, line);

    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.fg_stroke.color = text;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line);

    match st {
        UiStyle::Classic => {
            let r = Rounding::ZERO;
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.rounding = r;
            }
            v.window_rounding = r;
            v.menu_rounding = r;
            v.window_shadow = egui::epaint::Shadow::NONE;
            v.popup_shadow = egui::epaint::Shadow::NONE;
            if dark {
                v.widgets.inactive.weak_bg_fill = rgb(60, 60, 60);
                v.widgets.inactive.bg_fill = rgb(60, 60, 60);
                v.widgets.hovered.weak_bg_fill = rgb(75, 75, 75);
                v.widgets.active.weak_bg_fill = rgb(90, 90, 90);
                v.widgets.inactive.bg_stroke = Stroke::new(1.0, rgb(110, 110, 110));
            } else {
                v.widgets.inactive.weak_bg_fill = rgb(225, 225, 225);
                v.widgets.inactive.bg_stroke = Stroke::new(1.0, rgb(173, 173, 173));
                v.widgets.hovered.weak_bg_fill = rgb(229, 241, 251);
                v.widgets.hovered.bg_stroke = Stroke::new(1.0, rgb(0, 120, 215));
                v.widgets.active.weak_bg_fill = rgb(204, 228, 247);
                v.widgets.active.bg_stroke = Stroke::new(1.0, rgb(0, 84, 153));
            }
        }
        UiStyle::MacOs => {
            // modelled on MacPacker: dark rounded cards, soft grey buttons, blue accent
            let r = Rounding::same(8.0);
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.rounding = r;
                w.expansion = 0.0;
            }
            v.window_rounding = Rounding::same(12.0);
            v.menu_rounding = Rounding::same(10.0);
            if dark {
                v.widgets.inactive.weak_bg_fill = rgb(60, 60, 62);
                v.widgets.inactive.bg_fill = rgb(60, 60, 62);
                v.widgets.hovered.weak_bg_fill = rgb(76, 76, 79);
                v.widgets.active.weak_bg_fill = rgb(90, 90, 94);
            } else {
                v.widgets.inactive.weak_bg_fill = Color32::WHITE;
                v.widgets.hovered.weak_bg_fill = rgb(232, 232, 237);
                v.widgets.active.weak_bg_fill = rgb(214, 214, 220);
            }
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, line);
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, line);
            v.widgets.active.bg_stroke = Stroke::new(1.0, sel);
        }
    }

    set_fonts(ctx, st);
    ctx.style_mut(|s| {
        s.visuals = v;
        // file / folder names (and all other labels) must not be selectable or show a text cursor
        s.interaction.selectable_labels = false;
        let (body, small, head) = match st { UiStyle::Classic => (13.0, 11.0, 16.0), UiStyle::MacOs => (14.0, 12.0, 18.0) };
        // Settings > File list > font size (0 = default)
        let custom = crate::settings::font_size();
        let (body, small, head) = if custom >= 8.0 { (custom, (custom - 2.0).max(8.0), custom + 3.0) } else { (body, small, head) };
        s.text_styles.insert(TextStyle::Body, FontId::proportional(body));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(body));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(small));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(head));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(body - 1.0));
        match st {
            UiStyle::Classic => {
                s.spacing.item_spacing = Vec2::new(6.0, 4.0);
                s.spacing.button_padding = Vec2::new(8.0, 2.0);
                s.spacing.interact_size.y = 20.0;
            }
            UiStyle::MacOs => {
                s.spacing.item_spacing = Vec2::new(10.0, 8.0);
                s.spacing.button_padding = Vec2::new(14.0, 6.0);
                s.spacing.interact_size.y = 28.0;
                s.spacing.window_margin = egui::Margin::same(16.0);
            }
        }
    });
}

/// Dialog button. In Classic + dark mode Windows (and Wine) draw white buttons with black text.
pub fn button(st: UiStyle, dark: bool, text: &str) -> egui::Button<'static> {
    let min = match st { UiStyle::Classic => Vec2::new(86.0, 26.0), UiStyle::MacOs => Vec2::new(86.0, 30.0) };
    if st == UiStyle::Classic && dark {
        egui::Button::new(egui::RichText::new(text.to_string()).color(Color32::BLACK))
            .fill(Color32::WHITE)
            .stroke(Stroke::new(1.0, rgb(173, 173, 173)))
            .min_size(min)
    } else {
        egui::Button::new(text.to_string()).min_size(min)
    }
}

pub fn progress_bar(ui: &mut egui::Ui, st: UiStyle, dark: bool, frac: f32) {
    let h = match st { UiStyle::Classic => 16.0, UiStyle::MacOs => 10.0 };
    let r = match st { UiStyle::Classic => 0.0, UiStyle::MacOs => 5.0 };
    ui.add(
        egui::ProgressBar::new(frac.clamp(0.0, 1.0))
            .fill(bar_color(st, dark))
            .desired_height(h)
            .rounding(r)
            .desired_width(ui.available_width()),
    );
}


// ---------------------------------------------------------------- macOS-only extras

static FONT_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);

/// Fonts. macOS style puts the system font (San Francisco) first; Classic keeps egui's default font.
/// Both styles get a system font with Arabic letters appended as a fallback, so Arabic names are not squares.
pub fn set_fonts(ctx: &egui::Context, st: UiStyle) {
    use std::sync::atomic::Ordering;
    let want = if st == UiStyle::MacOs { 1 } else { 0 };
    if FONT_MODE.load(Ordering::Relaxed) == want { return; }
    let mut fonts = egui::FontDefinitions::default();
    if st == UiStyle::MacOs {
        if let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
            // validate first: egui panics on a font it cannot parse
            if ab_glyph::FontArc::try_from_vec(bytes.clone()).is_ok() {
                fonts.font_data.insert("system-sf".into(), egui::FontData::from_owned(bytes));
                if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                    list.insert(0, "system-sf".into());
                }
            }
        }
    }
    add_arabic_fallback(&mut fonts);
    ctx.set_fonts(fonts);
    FONT_MODE.store(want, Ordering::Relaxed);
}

fn add_arabic_fallback(fonts: &mut egui::FontDefinitions) {
    use ab_glyph::Font;
    use std::sync::atomic::Ordering;
    const CANDIDATES: &[&str] = &[
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/Library/Fonts/Arial Unicode.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Tahoma.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        "/System/Library/Fonts/Supplemental/GeezaPro.ttc",
        "/System/Library/Fonts/GeezaPro.ttc",
        "/System/Library/Fonts/SFArabic.ttf",
    ];
    // prefer a font that has the joined presentation forms (U+FE91); otherwise any font with the base letters
    let mut best: Option<(Vec<u8>, bool)> = None;
    for path in CANDIDATES {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(font) = ab_glyph::FontArc::try_from_vec(bytes.clone()) else { continue };
        let has_forms = font.glyph_id('\u{FE91}').0 != 0;
        let has_base = font.glyph_id('\u{0628}').0 != 0;
        if has_forms { best = Some((bytes, true)); break; }
        if has_base && best.is_none() { best = Some((bytes, false)); }
    }
    if let Some((bytes, shaped)) = best {
        crate::rtl::SHAPING.store(shaped, Ordering::Relaxed);
        fonts.font_data.insert("arabic-fallback".into(), egui::FontData::from_owned(bytes));
        for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            if let Some(list) = fonts.families.get_mut(&fam) { list.push("arabic-fallback".into()); }
        }
    }
}

/// Frame for the toolbar / address bar / status bar panels. Classic = egui's normal panel frame (unchanged).
pub fn bar_frame(ctx: &egui::Context, st: UiStyle, dark: bool) -> egui::Frame {
    match st {
        UiStyle::Classic => egui::Frame::side_top_panel(&ctx.style()),
        UiStyle::MacOs => egui::Frame::none()
            .fill(if dark { rgb(56, 56, 58) } else { rgb(232, 232, 237) })
            .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
    }
}

/// Frame for the central panel. Classic = egui's normal frame (unchanged).
pub fn central_frame(ctx: &egui::Context, st: UiStyle) -> egui::Frame {
    match st {
        UiStyle::Classic => egui::Frame::central_panel(&ctx.style()),
        UiStyle::MacOs => egui::Frame::none().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin::same(14.0)),
    }
}

/// Rounded card that holds the file list in macOS style; Classic = no frame at all.
pub fn card(st: UiStyle, dark: bool) -> egui::Frame {
    match st {
        UiStyle::Classic => egui::Frame::none(),
        UiStyle::MacOs => egui::Frame::none()
            .fill(if dark { rgb(51, 51, 51) } else { Color32::WHITE })
            .stroke(Stroke::new(1.0, if dark { rgb(74, 74, 77) } else { rgb(216, 216, 220) }))
            .rounding(Rounding::same(12.0))
            .inner_margin(egui::Margin::same(6.0)),
    }
}

/// Secondary (grey) text. macOS style uses Apple's secondary label grey; Classic leaves the text untouched.
pub fn secondary(st: UiStyle, text: impl Into<String>) -> egui::RichText {
    let r = egui::RichText::new(text.into());
    if st == UiStyle::MacOs { r.color(rgb(142, 142, 147)) } else { r }
}
