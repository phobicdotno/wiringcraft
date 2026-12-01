//! Text metrics of the fonts the PDF and the editor print with, so everything that fits text
//! into a box measures it the same way: Helvetica for what WinAnsi can encode, and the bundled
//! Inter for every other character it has a glyph for (Cyrillic, Greek, ...).

use std::sync::OnceLock;

/// Inter Regular (SIL Open Font License, see `assets/fonts/Inter-LICENSE.txt`): the interface
/// font, and the font the PDF embeds (as a subset) for text Helvetica's WinAnsi cannot encode.
pub static UNICODE_FONT: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

/// A character's glyph in [`UNICODE_FONT`]: its glyph id and advance width (per 1000 em).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnicodeGlyph {
    pub id: u16,
    pub width: f64,
}

fn unicode_face() -> Option<&'static ttf_parser::Face<'static>> {
    static FACE: OnceLock<Option<ttf_parser::Face<'static>>> = OnceLock::new();
    FACE.get_or_init(|| ttf_parser::Face::parse(UNICODE_FONT, 0).ok())
        .as_ref()
}

/// The glyph the PDF prints `c` with when WinAnsi has no code for it (the PDF prints with
/// Helvetica whenever it can). `None` for a character WinAnsi encodes, a control character, and
/// one the bundled font has no glyph for: those print as before (`?`). Only characters of the
/// Basic Multilingual Plane: the PDF addresses them by their two-byte code point.
pub fn unicode_glyph(c: char) -> Option<UnicodeGlyph> {
    if c.is_control() || c == '\u{2192}' || u32::from(c) > 0xFFFF || winansi_code(c).is_some() {
        return None;
    }
    let face = unicode_face()?;
    let id = face.glyph_index(c).filter(|g| g.0 != 0)?;
    let advance = face.glyph_hor_advance(id)?;
    let per_em = f64::from(face.units_per_em());
    (per_em > 0.0).then(|| UnicodeGlyph {
        id: id.0,
        width: f64::from(advance) * 1000.0 / per_em,
    })
}

/// Helvetica advance widths (per 1000 em) for the printable ASCII characters, from Adobe's
/// font metrics (WinAnsi: `'` is the straight quote).
const HELVETICA_ASCII: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
    556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833,
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556,
    556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334,
    260, 334, 584,
];

/// Helvetica advance widths (per 1000 em) for the Latin-1 characters U+00A0 to U+00FF, which
/// `pdf_text` writes as the same WinAnsi codes.
const HELVETICA_LATIN1: [u16; 96] = [
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 584, 333, 333, 333, 556, 537,
    278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278,
    278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556, 556,
    556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556,
    556, 500, 556, 500,
];

/// The characters WinAnsi puts at codes 0x80 to 0x9F (euro, curly quotes, ellipsis, dashes,
/// Œ Š Ž and so on), with their code and Helvetica advance width (per 1000 em). 0x81, 0x8D, 0x8F, 0x90
/// and 0x9D are unused.
const WINANSI_HIGH: [(char, u8, u16); 27] = [
    ('\u{20ac}', 0x80, 556),  // euro
    ('\u{201a}', 0x82, 222),  // single low quote
    ('\u{0192}', 0x83, 556),  // florin
    ('\u{201e}', 0x84, 333),  // double low quote
    ('\u{2026}', 0x85, 1000), // ellipsis
    ('\u{2020}', 0x86, 556),  // dagger
    ('\u{2021}', 0x87, 556),  // double dagger
    ('\u{02c6}', 0x88, 333),  // circumflex
    ('\u{2030}', 0x89, 1000), // per mille
    ('\u{0160}', 0x8a, 667),  // S caron
    ('\u{2039}', 0x8b, 333),  // single left angle quote
    ('\u{0152}', 0x8c, 1000), // OE
    ('\u{017d}', 0x8e, 611),  // Z caron
    ('\u{2018}', 0x91, 222),  // left single quote
    ('\u{2019}', 0x92, 222),  // right single quote
    ('\u{201c}', 0x93, 333),  // left double quote
    ('\u{201d}', 0x94, 333),  // right double quote
    ('\u{2022}', 0x95, 350),  // bullet
    ('\u{2013}', 0x96, 556),  // en dash
    ('\u{2014}', 0x97, 1000), // em dash
    ('\u{02dc}', 0x98, 333),  // small tilde
    ('\u{2122}', 0x99, 1000), // trade mark
    ('\u{0161}', 0x9a, 500),  // s caron
    ('\u{203a}', 0x9b, 333),  // single right angle quote
    ('\u{0153}', 0x9c, 944),  // oe
    ('\u{017e}', 0x9e, 500),  // z caron
    ('\u{0178}', 0x9f, 667),  // Y diaeresis
];

/// The WinAnsi code the built-in PDF font prints `c` with: printable ASCII and Latin-1 map to
/// themselves, and the euro, curly quotes, ellipsis, dashes and the other 0x80 to 0x9F glyphs to
/// their codes there. `None` when the font has no glyph for `c`.
pub fn winansi_code(c: char) -> Option<u8> {
    match c {
        ' '..='~' | '\u{a0}'..='\u{ff}' => u8::try_from(u32::from(c)).ok(),
        _ => WINANSI_HIGH.iter().find(|(h, _, _)| *h == c).map(|(_, code, _)| *code),
    }
}

/// The width of `s` drawn at `height_mm` (cap height), from the fonts' advance widths: the
/// glyphs WinAnsi encodes (ASCII, Latin-1 and the rest of WinAnsi) at Helvetica's AFM widths,
/// the characters the PDF prints with the bundled Inter ([`unicode_glyph`]) at Inter's widths,
/// and anything else as the `?` it prints as. It measures the text as drawn ([`drawn_text`]): a
/// tab as a space, format characters as nothing.
pub fn text_width_mm(s: &str, height_mm: f64) -> f64 {
    let em = height_mm / 0.72;
    let units: f64 = drawn_text(s)
        .chars()
        .map(|c| {
            let code = c as u32;
            match c {
                ' '..='~' => code
                    .checked_sub(32)
                    .and_then(|i| HELVETICA_ASCII.get(i as usize))
                    .map_or(556.0, |w| f64::from(*w)),
                '\u{a0}'..='\u{ff}' => code
                    .checked_sub(0xa0)
                    .and_then(|i| HELVETICA_LATIN1.get(i as usize))
                    .map_or(556.0, |w| f64::from(*w)),
                // `pdf_text` writes `>` for an arrow.
                '\u{2192}' => 584.0,
                // The rest of WinAnsi at its own widths, then Inter's glyphs; anything else is
                // written as `?`.
                _ => WINANSI_HIGH
                    .iter()
                    .find(|(h, _, _)| *h == c)
                    .map(|(_, _, w)| f64::from(*w))
                    .or_else(|| unicode_glyph(c).map(|g| g.width))
                    .unwrap_or(556.0),
            }
        })
        .sum();
    units / 1000.0 * em
}

/// The Unicode format characters (general category Cf), as inclusive ranges, from
/// `DerivedGeneralCategory.txt` of Unicode 16.0: soft hyphen, the Arabic and Syriac marks,
/// zero-width space and joiners, the direction marks, embeddings, overrides and isolates, word
/// joiner and invisible operators, the byte order mark, the interlinear annotation marks and the
/// tags. They have no glyph of their own.
const FORMAT_CHARS: [(char, char); 21] = [
    ('\u{00ad}', '\u{00ad}'),
    ('\u{0600}', '\u{0605}'),
    ('\u{061c}', '\u{061c}'),
    ('\u{06dd}', '\u{06dd}'),
    ('\u{070f}', '\u{070f}'),
    ('\u{0890}', '\u{0891}'),
    ('\u{08e2}', '\u{08e2}'),
    ('\u{180e}', '\u{180e}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{202a}', '\u{202e}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{2066}', '\u{206f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{fff9}', '\u{fffb}'),
    ('\u{110bd}', '\u{110bd}'),
    ('\u{110cd}', '\u{110cd}'),
    ('\u{13430}', '\u{1343f}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0001}', '\u{e0001}'),
    ('\u{e0020}', '\u{e007f}'),
];

/// Whether `c` is a Unicode format character (general category Cf), such as a left-to-right
/// mark, a zero-width space or a byte order mark: invisible, so a drawing leaves it out.
pub fn is_format_char(c: char) -> bool {
    FORMAT_CHARS.iter().any(|&(a, b)| (a..=b).contains(&c))
}

/// `s` as the PDF, SVG and DXF exports draw it: a tab as one space (a text is one run with no
/// tab stops, so there is no column to line up with) and the format characters
/// ([`is_format_char`]) left out.
pub fn drawn_text(s: &str) -> std::borrow::Cow<'_, str> {
    if s.chars().all(|c| c != '\t' && !is_format_char(c)) {
        return std::borrow::Cow::Borrowed(s);
    }
    std::borrow::Cow::Owned(
        s.chars()
            .filter(|&c| !is_format_char(c))
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect(),
    )
}

/// Whether the PDF writer prints `c` as itself: printable ASCII, Latin-1 and the rest of WinAnsi
/// (euro, curly quotes, ellipsis, dashes, bullet, Œ Š Ž ...) in Helvetica, and any other
/// character the bundled Inter has a glyph for (Cyrillic, Greek, ...). Anything else comes out
/// as `?` or a stand-in.
pub fn pdf_prints(c: char) -> bool {
    winansi_code(c).is_some() || unicode_glyph(c).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_letters_are_measured_at_their_own_widths() {
        // Helvetica's i-grave is as narrow as an i, not a wide default.
        assert!((text_width_mm("ì", 0.72) - 0.278).abs() < 1e-9);
        assert!((text_width_mm("Æ", 0.72) - 1.0).abs() < 1e-9);
        assert!((text_width_mm("ø", 0.72) - 0.611).abs() < 1e-9);
        assert!((text_width_mm("\u{bd}", 0.72) - 0.834).abs() < 1e-9);
    }

    #[test]
    fn the_pdf_prints_ascii_and_latin1_in_helvetica() {
        assert!("A01P1æøåÆØÅ".chars().all(pdf_prints));
        assert!("A01P1æøåÆØÅ€".chars().all(|c| unicode_glyph(c).is_none()));
        // An arrow prints as `>` on purpose, and a control character as `?`.
        assert!(!pdf_prints('\u{2192}'));
        assert!(!pdf_prints('\u{1}'));
    }

    #[test]
    fn cyrillic_and_greek_print_with_the_bundled_font_at_its_widths() {
        for c in "ДШжΩωαβΣ".chars() {
            assert!(pdf_prints(c), "{c}");
            let Some(g) = unicode_glyph(c) else {
                unreachable!("{c} has no glyph");
            };
            assert!(g.id > 0 && g.width > 100.0 && g.width < 1500.0, "{c}: {g:?}");
            assert!((text_width_mm(&c.to_string(), 0.72) - g.width / 1000.0).abs() < 1e-9);
        }
        // Different letters, different glyphs and widths: not all measured as `?`.
        let (Some(i), Some(w)) = (unicode_glyph('і'), unicode_glyph('Ж')) else {
            unreachable!("Inter has Cyrillic");
        };
        assert_ne!(i.id, w.id);
        assert!(i.width < w.width);
        // A character the font lacks still prints, and is measured, as `?`.
        assert!(!pdf_prints('日'));
        assert!((text_width_mm("日", 0.72) - 0.556).abs() < 1e-9);
    }

    #[test]
    fn the_rest_of_winansi_prints_at_its_own_widths() {
        assert!("€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ".chars().all(pdf_prints));
        assert_eq!(winansi_code('€'), Some(0x80));
        assert_eq!(winansi_code('Ž'), Some(0x8e));
        assert_eq!(winansi_code('‘'), Some(0x91));
        assert_eq!(winansi_code('Ÿ'), Some(0x9f));
        assert_eq!(winansi_code('Д'), None);
        assert!((text_width_mm("€", 0.72) - 0.556).abs() < 1e-9);
        assert!((text_width_mm("…", 0.72) - 1.0).abs() < 1e-9);
        assert!((text_width_mm("’", 0.72) - 0.222).abs() < 1e-9);
        assert!((text_width_mm("œ", 0.72) - 0.944).abs() < 1e-9);
    }

    #[test]
    fn a_tab_is_drawn_as_a_space_and_format_characters_not_at_all() {
        assert_eq!(drawn_text("a\tb"), "a b");
        assert_eq!(
            drawn_text("\u{feff}\u{200e}K1\u{200b}\u{00ad}\u{202e}\u{2060}\u{2066}\u{e0041}"),
            "K1"
        );
        assert!(matches!(drawn_text("plain"), std::borrow::Cow::Borrowed("plain")));
        for c in [
            '\u{200b}',
            '\u{200f}',
            '\u{202a}',
            '\u{2064}',
            '\u{feff}',
            '\u{00ad}',
            '\u{110bd}',
            '\u{e007f}',
        ] {
            assert!(is_format_char(c), "{c:?}");
        }
        // Neighbours of the ranges and visible spaces are not format characters.
        for c in [
            '\u{00ac}',
            '\u{2010}',
            '\u{2065}',
            '\u{00a0}',
            ' ',
            '\t',
            '\u{fefe}',
            '\u{e0080}',
        ] {
            assert!(!is_format_char(c), "{c:?}");
        }
        // Measured as drawn: a tab as wide as a space, a format character as nothing.
        assert!((text_width_mm("a\tb", 0.72) - text_width_mm("a b", 0.72)).abs() < 1e-9);
        assert!((text_width_mm("\u{200e}ab\u{feff}", 0.72) - text_width_mm("ab", 0.72)).abs() < 1e-9);
    }
}
