//! Arabic (and other right-to-left) file names.
//! egui draws text strictly left-to-right and does no letter joining, so names are prepared here:
//! 1. Arabic letters are replaced by their joined presentation forms (isolated / final / initial / medial,
//!    plus the lam-alef ligatures),
//! 2. the string is reordered into visual order with the Unicode bidi algorithm (left-to-right base direction).
//! Only the *displayed* text is changed; the real file name is never touched.

use std::sync::atomic::{AtomicBool, Ordering};

/// Set to false when the available system font has no Arabic presentation forms (letters are then shown unjoined).
pub static SHAPING: AtomicBool = AtomicBool::new(true);

fn is_arabic(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

/// (letter, isolated, final, initial, medial); initial == 0 -> right-joining only; final == 0 -> never joins.
const FORMS: &[(u32, u32, u32, u32, u32)] = &[
    (0x0621, 0xFE80, 0, 0, 0),
    (0x0622, 0xFE81, 0xFE82, 0, 0),
    (0x0623, 0xFE83, 0xFE84, 0, 0),
    (0x0624, 0xFE85, 0xFE86, 0, 0),
    (0x0625, 0xFE87, 0xFE88, 0, 0),
    (0x0626, 0xFE89, 0xFE8A, 0xFE8B, 0xFE8C),
    (0x0627, 0xFE8D, 0xFE8E, 0, 0),
    (0x0628, 0xFE8F, 0xFE90, 0xFE91, 0xFE92),
    (0x0629, 0xFE93, 0xFE94, 0, 0),
    (0x062A, 0xFE95, 0xFE96, 0xFE97, 0xFE98),
    (0x062B, 0xFE99, 0xFE9A, 0xFE9B, 0xFE9C),
    (0x062C, 0xFE9D, 0xFE9E, 0xFE9F, 0xFEA0),
    (0x062D, 0xFEA1, 0xFEA2, 0xFEA3, 0xFEA4),
    (0x062E, 0xFEA5, 0xFEA6, 0xFEA7, 0xFEA8),
    (0x062F, 0xFEA9, 0xFEAA, 0, 0),
    (0x0630, 0xFEAB, 0xFEAC, 0, 0),
    (0x0631, 0xFEAD, 0xFEAE, 0, 0),
    (0x0632, 0xFEAF, 0xFEB0, 0, 0),
    (0x0633, 0xFEB1, 0xFEB2, 0xFEB3, 0xFEB4),
    (0x0634, 0xFEB5, 0xFEB6, 0xFEB7, 0xFEB8),
    (0x0635, 0xFEB9, 0xFEBA, 0xFEBB, 0xFEBC),
    (0x0636, 0xFEBD, 0xFEBE, 0xFEBF, 0xFEC0),
    (0x0637, 0xFEC1, 0xFEC2, 0xFEC3, 0xFEC4),
    (0x0638, 0xFEC5, 0xFEC6, 0xFEC7, 0xFEC8),
    (0x0639, 0xFEC9, 0xFECA, 0xFECB, 0xFECC),
    (0x063A, 0xFECD, 0xFECE, 0xFECF, 0xFED0),
    (0x0640, 0x0640, 0x0640, 0x0640, 0x0640),
    (0x0641, 0xFED1, 0xFED2, 0xFED3, 0xFED4),
    (0x0642, 0xFED5, 0xFED6, 0xFED7, 0xFED8),
    (0x0643, 0xFED9, 0xFEDA, 0xFEDB, 0xFEDC),
    (0x0644, 0xFEDD, 0xFEDE, 0xFEDF, 0xFEE0),
    (0x0645, 0xFEE1, 0xFEE2, 0xFEE3, 0xFEE4),
    (0x0646, 0xFEE5, 0xFEE6, 0xFEE7, 0xFEE8),
    (0x0647, 0xFEE9, 0xFEEA, 0xFEEB, 0xFEEC),
    (0x0648, 0xFEED, 0xFEEE, 0, 0),
    (0x0649, 0xFEEF, 0xFEF0, 0, 0),
    (0x064A, 0xFEF1, 0xFEF2, 0xFEF3, 0xFEF4),
    // Persian / Urdu / Kurdish extras
    (0x067E, 0xFB56, 0xFB57, 0xFB58, 0xFB59),
    (0x0686, 0xFB7A, 0xFB7B, 0xFB7C, 0xFB7D),
    (0x0698, 0xFB8A, 0xFB8B, 0, 0),
    (0x06A4, 0xFB6A, 0xFB6B, 0xFB6C, 0xFB6D),
    (0x06A9, 0xFB8E, 0xFB8F, 0xFB90, 0xFB91),
    (0x06AF, 0xFB92, 0xFB93, 0xFB94, 0xFB95),
    (0x06CC, 0xFBFC, 0xFBFD, 0xFBFE, 0xFBFF),
];

fn forms(c: char) -> Option<(u32, u32, u32, u32)> {
    FORMS
        .binary_search_by_key(&(c as u32), |f| f.0)
        .ok()
        .map(|i| (FORMS[i].1, FORMS[i].2, FORMS[i].3, FORMS[i].4))
}

/// Diacritics (harakat) do not break joining.
fn transparent(c: char) -> bool {
    matches!(c as u32, 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7 | 0x06E8 | 0x06EA..=0x06ED)
}

/// Can this letter connect to the letter that follows it?
fn joins_next(c: char) -> bool {
    forms(c).map_or(false, |f| f.2 != 0)
}

/// Can this letter connect to the letter before it?
fn joins_prev(c: char) -> bool {
    forms(c).map_or(false, |f| f.1 != 0)
}

fn shape(s: &str) -> String {
    let ch: Vec<char> = s.chars().collect();
    let n = ch.len();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < n {
        let c = ch[i];
        let Some((iso, fin, ini, med)) = forms(c) else {
            out.push(c);
            i += 1;
            continue;
        };
        // previous letter (skipping diacritics) that connects forward?
        let mut prev_joins = false;
        let mut j = i;
        while j > 0 {
            j -= 1;
            if transparent(ch[j]) { continue; }
            prev_joins = joins_next(ch[j]);
            break;
        }
        // lam + alef ligature
        if c == '\u{0644}' && i + 1 < n {
            let lig = match ch[i + 1] {
                '\u{0622}' => (0xFEF5, 0xFEF6),
                '\u{0623}' => (0xFEF7, 0xFEF8),
                '\u{0625}' => (0xFEF9, 0xFEFA),
                '\u{0627}' => (0xFEFB, 0xFEFC),
                _ => (0, 0),
            };
            if lig.0 != 0 {
                let g = if prev_joins { lig.1 } else { lig.0 };
                out.push(char::from_u32(g).unwrap_or(c));
                i += 2;
                continue;
            }
        }
        // next letter (skipping diacritics) that connects backward?
        let mut next_joins = false;
        let mut k = i + 1;
        while k < n {
            if transparent(ch[k]) { k += 1; continue; }
            next_joins = joins_prev(ch[k]);
            break;
        }
        let g = if ini != 0 {
            match (prev_joins, next_joins) {
                (false, false) => iso,
                (true, false) => fin,
                (false, true) => ini,
                (true, true) => med,
            }
        } else if prev_joins && fin != 0 {
            fin
        } else {
            iso
        };
        out.push(char::from_u32(g).unwrap_or(c));
        i += 1;
    }
    out
}

fn reorder(s: &str) -> String {
    use unicode_bidi::{BidiInfo, Level};
    let info = BidiInfo::new(s, Some(Level::ltr()));
    let mut out = String::with_capacity(s.len());
    for p in &info.paragraphs {
        out.push_str(&info.reorder_line(p, p.range.clone()));
    }
    out
}

/// Text to draw for a file name. Names without right-to-left letters are returned unchanged.
pub fn display(s: &str) -> String {
    if !s.chars().any(is_arabic) {
        return s.to_string();
    }
    let shaped = if SHAPING.load(Ordering::Relaxed) { shape(s) } else { s.to_string() };
    reorder(&shaped)
}
