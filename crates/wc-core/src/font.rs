//! Text metrics of the fonts the PDF and the editor print with, so everything that fits text
//! into a box measures it the same way: Helvetica for what WinAnsi can encode, the bundled Inter
//! for every other character it has a glyph for (Cyrillic, Greek, ...), and a Chinese, Japanese
//! and Korean font found on the computer ([`cjk_font`]) for what Inter lacks.

use std::sync::OnceLock;

/// Inter Regular (SIL Open Font License, see `assets/fonts/Inter-LICENSE.txt`): the interface
/// font, and the font the PDF embeds (as a subset) for text Helvetica's WinAnsi cannot encode.
pub static UNICODE_FONT: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

/// Which embedded font prints a character Helvetica cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Embedded {
    /// The bundled Inter ([`UNICODE_FONT`]).
    Inter,
    /// A Chinese, Japanese and Korean font found on the computer ([`cjk_font_at`]), by its
    /// place in the list looked through: a character the first lacks (Hangul in a font made for
    /// Chinese, say) comes from the next that has it.
    Cjk(u8),
}

/// A character's glyph in an embedded font: the font, its glyph id there and its advance width
/// (per 1000 em).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnicodeGlyph {
    pub font: Embedded,
    pub id: u16,
    pub width: f64,
}

fn unicode_face() -> Option<&'static ttf_parser::Face<'static>> {
    static FACE: OnceLock<Option<ttf_parser::Face<'static>>> = OnceLock::new();
    FACE.get_or_init(|| ttf_parser::Face::parse(UNICODE_FONT, 0).ok())
        .as_ref()
}

/// The environment variable that names the Chinese, Japanese and Korean font files to print with
/// (each a TrueType `.ttf`, or the first font of a `.ttc` collection; several separated as in
/// `PATH`, first first), in place of the ones looked for in the usual places. Set but empty, no
/// such font is used: those characters print as `?`.
pub const CJK_FONT_ENV: &str = "WIRINGCRAFT_CJK_FONT";

/// Where the Chinese, Japanese and Korean font is looked for, first found first: fonts with
/// TrueType outlines that the PDF can embed as a subset (Noto Sans CJK and other OpenType/CFF
/// fonts are not among them).
fn cjk_candidates() -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    if cfg!(windows) {
        let dir = std::env::var_os("WINDIR")
            .map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from);
        for name in ["msyh.ttc", "simsun.ttc", "msgothic.ttc", "malgun.ttf", "mingliub.ttc"] {
            out.push(dir.join("Fonts").join(name));
        }
    } else if cfg!(target_os = "macos") {
        for path in [
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/Library/Fonts/Arial Unicode.ttf",
            "/System/Library/Fonts/STHeiti Medium.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
        ] {
            out.push(path.into());
        }
    } else {
        for path in [
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            "/usr/share/fonts/wqy-zenhei/wqy-zenhei.ttc",
            "/usr/share/fonts/TTF/wqy-zenhei.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/wqy-microhei/wqy-microhei.ttc",
            "/usr/share/fonts/TTF/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/truetype/arphic/uming.ttc",
        ] {
            out.push(path.into());
        }
    }
    out
}

/// A Chinese, Japanese and Korean font the PDF can embed: its bytes as one TrueType font (the
/// first font of a collection, copied out), and its PostScript name.
#[derive(Debug)]
pub struct CjkFont {
    pub data: Vec<u8>,
    pub name: String,
    pub path: std::path::PathBuf,
}

struct Loaded {
    font: &'static CjkFont,
    face: ttf_parser::Face<'static>,
}

/// The most fonts looked through for Chinese, Japanese and Korean (each gets its own PDF font).
pub const MAX_CJK_FONTS: usize = 8;

/// The font files looked through, first first: [`CJK_FONT_ENV`], or the usual places.
fn cjk_paths() -> &'static [std::path::PathBuf] {
    static PATHS: OnceLock<Vec<std::path::PathBuf>> = OnceLock::new();
    PATHS.get_or_init(|| {
        let mut paths: Vec<std::path::PathBuf> = match std::env::var_os(CJK_FONT_ENV) {
            Some(p) if p.is_empty() => Vec::new(),
            Some(p) => std::env::split_paths(&p)
                .filter(|p| !p.as_os_str().is_empty())
                .collect(),
            None => cjk_candidates().into_iter().filter(|p| p.is_file()).collect(),
        };
        paths.truncate(MAX_CJK_FONTS);
        paths
    })
}

/// How many fonts are looked through for Chinese, Japanese and Korean (each read only once a
/// character the ones before it lack is printed).
pub fn cjk_font_count() -> usize {
    cjk_paths().len()
}

fn loaded_cjk_result(index: usize) -> Option<&'static Result<&'static Loaded, String>> {
    static LOADED: OnceLock<Vec<OnceLock<Result<&'static Loaded, String>>>> = OnceLock::new();
    let slots = LOADED.get_or_init(|| cjk_paths().iter().map(|_| OnceLock::new()).collect());
    let path = cjk_paths().get(index)?;
    Some(slots.get(index)?.get_or_init(|| {
        // Loaded once for the life of the program, like the bundled font.
        let font: &'static CjkFont = Box::leak(Box::new(read_cjk_font(path)?));
        let face = ttf_parser::Face::parse(&font.data, 0)
            .map_err(|e| format!("{}: not a font the PDF can embed ({e})", path.display()))?;
        let loaded: &'static Loaded = Box::leak(Box::new(Loaded { font, face }));
        Ok(loaded)
    }))
}

fn loaded_cjk(index: usize) -> Option<&'static Loaded> {
    loaded_cjk_result(index)?.as_ref().ok().copied()
}

/// Why each Chinese, Japanese and Korean font looked through ([`CJK_FONT_ENV`] or the usual
/// places) that could not be used was left out: its path and the reason, so a font named in
/// [`CJK_FONT_ENV`] that does not read can be put right. Reads every font in the list.
pub fn cjk_font_problems() -> Vec<String> {
    (0..cjk_font_count())
        .filter_map(|i| loaded_cjk_result(i)?.as_ref().err().cloned())
        .collect()
}

/// The Chinese, Japanese and Korean font at `index` in the list looked through, read once from
/// [`CJK_FONT_ENV`] or the usual places of the system. `None` when there is none there, or it
/// cannot be used.
pub fn cjk_font_at(index: usize) -> Option<&'static CjkFont> {
    loaded_cjk(index).map(|l| l.font)
}

/// Whether the Chinese, Japanese and Korean font at `index` has a glyph for `c`.
pub fn cjk_font_has(index: usize, c: char) -> bool {
    loaded_cjk(index).is_some_and(|l| l.face.glyph_index(c).is_some_and(|g| g.0 != 0))
}

/// The first Chinese, Japanese and Korean font the PDF prints with ([`cjk_font_at`]). `None`
/// when there is none: those characters print as `?`, and the export says so.
pub fn cjk_font() -> Option<&'static CjkFont> {
    (0..cjk_font_count()).find_map(cjk_font_at)
}

/// `path` as a [`CjkFont`], when it is a TrueType font (or collection) with TrueType outlines,
/// which the PDF can embed as a subset. Otherwise the reason, with the path. A font need not
/// have any particular character: one that only adds the characters the fonts before it lack
/// (rare Chinese ones, say) is used for those.
pub fn read_cjk_font(path: &std::path::Path) -> Result<CjkFont, String> {
    let at = path.display();
    let file = std::fs::read(path).map_err(|e| format!("{at}: cannot be read ({e})"))?;
    let data = first_face(&file).ok_or_else(|| format!("{at}: not a TrueType font or collection"))?;
    let face = ttf_parser::Face::parse(&data, 0).map_err(|e| format!("{at}: not a font ({e})"))?;
    let tables = face.raw_face();
    if tables.table(ttf_parser::Tag::from_bytes(b"glyf")).is_none()
        || tables.table(ttf_parser::Tag::from_bytes(b"loca")).is_none()
    {
        return Err(format!(
            "{at}: has no TrueType outlines (an OpenType/CFF font), which the PDF cannot embed"
        ));
    }
    let name = face
        .names()
        .into_iter()
        .filter(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME)
        .find_map(|n| n.to_string())
        .map(|n| {
            n.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect::<String>()
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "CJK".to_owned());
    Ok(CjkFont {
        data,
        name,
        path: path.to_owned(),
    })
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// `file` as one font: unchanged when it is a single font, or the first font of a TrueType
/// collection (`ttcf`) copied out with its own table directory, whose offsets then count from
/// its start.
fn first_face(file: &[u8]) -> Option<Vec<u8>> {
    if file.get(0..4)? != b"ttcf" {
        return Some(file.to_vec());
    }
    let dir = usize::try_from(be32(file, 12)?).ok()?;
    let count = usize::from(be16(file, dir + 4)?);
    let mut records: Vec<([u8; 4], u32, &[u8])> = Vec::with_capacity(count);
    for i in 0..count {
        let rec = dir + 12 + 16 * i;
        let tag: [u8; 4] = file.get(rec..rec + 4)?.try_into().ok()?;
        let sum = be32(file, rec + 4)?;
        let at = usize::try_from(be32(file, rec + 8)?).ok()?;
        let len = usize::try_from(be32(file, rec + 12)?).ok()?;
        records.push((tag, sum, file.get(at..at.checked_add(len)?)?));
    }
    let mut out = file.get(dir..dir + 12)?.to_vec();
    let mut at = 12 + 16 * count;
    for (tag, sum, data) in &records {
        out.extend_from_slice(tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&u32::try_from(at).ok()?.to_be_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
        at += data.len().next_multiple_of(4);
    }
    for (_, _, data) in &records {
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

fn glyph_in(face: &ttf_parser::Face<'_>, font: Embedded, c: char) -> Option<UnicodeGlyph> {
    let id = face.glyph_index(c).filter(|g| g.0 != 0)?;
    let advance = face.glyph_hor_advance(id)?;
    let per_em = f64::from(face.units_per_em());
    (per_em > 0.0).then(|| UnicodeGlyph {
        font,
        id: id.0,
        width: f64::from(advance) * 1000.0 / per_em,
    })
}

/// The glyph the PDF prints `c` with when WinAnsi has no code for it (the PDF prints with
/// Helvetica whenever it can): from the bundled Inter, or else from the first Chinese, Japanese
/// and Korean font that has it ([`cjk_font_at`]). `None` for a character WinAnsi encodes, a control character, and
/// one neither font has a glyph for: those print as before (`?`). Characters of the first four
/// planes count, up to U+3FFFF (Extension B and later ideographs, emoji, mathematical letters):
/// the PDF prints each plane from a font of its own ([`MAX_PLANE`]).
pub fn unicode_glyph(c: char) -> Option<UnicodeGlyph> {
    if c.is_control() || c == '\u{2192}' || u32::from(c) >> 16 > u32::from(MAX_PLANE) || winansi_code(c).is_some() {
        return None;
    }
    unicode_face()
        .and_then(|face| glyph_in(face, Embedded::Inter, c))
        .or_else(|| glyph_in_chain((0..cjk_font_count()).map(|i| loaded_cjk(i).map(|l| &l.face)), c))
}

/// The highest Unicode plane the PDF prints from an embedded font: the Basic Multilingual Plane
/// (0), the Supplementary Multilingual Plane (1: emoji, mathematical letters) and the two
/// ideographic planes (2 and 3: the CJK extensions). Planes 14 to 16 hold only tags, variation
/// selectors and private characters.
pub const MAX_PLANE: u8 = 3;

/// `c`'s glyph from the first of `faces` (the CJK fonts in the order looked through, `None` for
/// one that could not be used) that has it, as [`Embedded::Cjk`] with that font's place.
fn glyph_in_chain<'a>(
    faces: impl IntoIterator<Item = Option<&'a ttf_parser::Face<'a>>>,
    c: char,
) -> Option<UnicodeGlyph> {
    faces
        .into_iter()
        .enumerate()
        .find_map(|(i, face)| glyph_in(face?, Embedded::Cjk(u8::try_from(i).ok()?), c))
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
/// the characters the PDF prints with the bundled Inter or the CJK font ([`unicode_glyph`]) at
/// that font's widths, and anything else as the `?` it prints as. It measures the text as drawn ([`drawn_text`]): a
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
                // The rest of WinAnsi at its own widths, then Inter's and the CJK font's glyphs;
                // anything else is written as `?`.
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
/// character the bundled Inter (Cyrillic, Greek, ...) or the CJK font ([`cjk_font`]: Chinese,
/// Japanese, Korean) has a glyph for. Anything else comes out as `?` or a stand-in.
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
        // A character no font can give does not print, and is measured, as `?`. One beyond
        // `MAX_PLANE` (plane 15, private) never prints, whatever fonts there are; an emoji
        // (plane 1) would, with a CJK font named that has it.
        assert!(!pdf_prints('\u{F0000}'));
        assert!((text_width_mm("\u{F0000}", 0.72) - 0.556).abs() < 1e-9);
    }

    /// `font` wrapped as the only font of a TrueType collection, its table offsets counted from
    /// the start of the collection as in a real `.ttc`.
    fn as_collection(font: &[u8]) -> Vec<u8> {
        let shift = 16u32;
        let mut out = b"ttcf".to_vec();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(&shift.to_be_bytes());
        let mut face = font.to_vec();
        let count = usize::from(be16(font, 4).unwrap_or_default());
        for i in 0..count {
            let at = 12 + 16 * i + 8;
            let Some(offset) = be32(font, at) else {
                unreachable!("no table record {i}");
            };
            face.splice(at..at + 4, (offset + shift).to_be_bytes());
        }
        out.extend_from_slice(&face);
        out
    }

    #[test]
    fn the_first_font_of_a_collection_is_copied_out_as_one_font() {
        let ttc = as_collection(UNICODE_FONT);
        let Some(single) = first_face(&ttc) else {
            unreachable!("the collection's first font is not read");
        };
        let (Ok(face), Ok(inter)) = (
            ttf_parser::Face::parse(&single, 0),
            ttf_parser::Face::parse(UNICODE_FONT, 0),
        ) else {
            unreachable!("the copied font does not parse");
        };
        assert_eq!(face.number_of_glyphs(), inter.number_of_glyphs());
        for c in "AЖΩ".chars() {
            assert_eq!(face.glyph_index(c), inter.glyph_index(c), "{c}");
        }
        // Its tables are where its own directory says, from its own start.
        assert_eq!(&single[..4], &UNICODE_FONT[..4]);
        // A single font is taken as it is; anything else is no font.
        assert_eq!(first_face(UNICODE_FONT).as_deref(), Some(UNICODE_FONT));
        assert_eq!(first_face(b"ttcf"), None);
    }

    #[test]
    fn a_cjk_font_needs_truetype_outlines_and_says_why_it_cannot_be_used() {
        let Ok(tmp) = tempfile::tempdir() else {
            unreachable!("no temporary folder");
        };
        let dir = tmp.path();
        // Any TrueType font reads (as a collection too), even one without Chinese: it can still
        // add the characters the fonts before it lack.
        let inter = dir.join("Inter.ttc");
        let _ = std::fs::write(&inter, as_collection(UNICODE_FONT));
        assert!(read_cjk_font(&inter).is_ok());
        // Anything else is left out with its path and the reason.
        let missing = dir.join("missing.ttf");
        let Err(why) = read_cjk_font(&missing) else {
            unreachable!("a missing file reads");
        };
        assert!(
            why.starts_with(&missing.display().to_string()) && why.contains("cannot be read"),
            "{why}"
        );
        let junk = dir.join("junk.ttf");
        let _ = std::fs::write(&junk, b"not a font");
        let Err(why) = read_cjk_font(&junk) else {
            unreachable!("junk reads as a font");
        };
        assert!(why.starts_with(&junk.display().to_string()), "{why}");
    }

    #[test]
    fn each_character_comes_from_the_first_font_in_the_chain_that_has_it() {
        let Ok(inter) = ttf_parser::Face::parse(UNICODE_FONT, 0) else {
            unreachable!("the bundled font does not parse");
        };
        // Two fonts: Inter first (Cyrillic, no Chinese), then a CJK font from the computer.
        let Some(cjk) = (0..cjk_font_count())
            .find_map(|i| loaded_cjk(i).filter(|l| l.face.glyph_index('\u{4e2d}').is_some_and(|g| g.0 != 0)))
        else {
            return;
        };
        let chain = || [Some(&inter), None, Some(&cjk.face)];
        // A character both have comes from the first.
        if let Some(shared) = "A1Ж"
            .chars()
            .find(|&c| cjk.face.glyph_index(c).is_some_and(|g| g.0 != 0))
        {
            assert_eq!(glyph_in_chain(chain(), shared).map(|g| g.font), Some(Embedded::Cjk(0)));
        }
        // One the first lacks comes from the next that has it, past one that could not be used.
        let Some(g) = glyph_in_chain(chain(), '\u{4e2d}') else {
            unreachable!("{} has 中", cjk.font.path.display());
        };
        assert_eq!(g.font, Embedded::Cjk(2));
        assert_eq!(Some(g.id), cjk.face.glyph_index('\u{4e2d}').map(|g| g.0));
        // One none has is no glyph.
        assert_eq!(glyph_in_chain(chain(), '\u{fffe}'), None);
    }

    #[test]
    fn a_cjk_font_found_on_the_computer_prints_chinese_japanese_and_korean() {
        let Some(cjk) = cjk_font() else {
            return;
        };
        assert!(
            cjk.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
            "{}",
            cjk.name
        );
        // Whichever of Chinese, Japanese and Korean the fonts found have.
        let Some((c, g)) = ['\u{4e2d}', '\u{3042}', '\u{ac00}']
            .into_iter()
            .find_map(|c| unicode_glyph(c).map(|g| (c, g)))
        else {
            return;
        };
        assert!(matches!(g.font, Embedded::Cjk(_)), "{g:?}");
        assert!(pdf_prints(c));
        assert!((text_width_mm(&c.to_string(), 0.72) - g.width / 1000.0).abs() < 1e-9);
        // Inter keeps the characters it has.
        assert_eq!(unicode_glyph('Ж').map(|g| g.font), Some(Embedded::Inter));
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
