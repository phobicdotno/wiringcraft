//! A TrueType subset of the bundled Inter for the PDF: the glyphs the document prints, and the
//! ones they are built from, keep their outlines; every other glyph is left empty. Glyph ids do
//! not change, so the PDF's `CIDToGIDMap` can name them as the bundled font numbers them.

use std::collections::BTreeSet;

/// The tables a PDF reader needs to draw a TrueType font embedded in a `CIDFontType2`; layout
/// tables (`GPOS`, `GSUB`), `cmap` and names are left out.
const KEEP: [&[u8; 4]; 9] = [
    b"cvt ", b"fpgm", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp", b"prep",
];

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// The font's tables by tag.
fn tables(font: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    let count = usize::from(u16_at(font, 4)?);
    (0..count)
        .map(|i| {
            let rec = 12 + 16 * i;
            let tag: [u8; 4] = font.get(rec..rec + 4)?.try_into().ok()?;
            let offset = usize::try_from(u32_at(font, rec + 8)?).ok()?;
            let len = usize::try_from(u32_at(font, rec + 12)?).ok()?;
            Some((tag, font.get(offset..offset.checked_add(len)?)?))
        })
        .collect()
}

fn table<'a>(all: &[([u8; 4], &'a [u8])], tag: &[u8; 4]) -> Option<&'a [u8]> {
    all.iter().find(|(t, _)| t == tag).map(|(_, d)| *d)
}

/// What a PDF font descriptor says about a font, per 1000 em.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub bbox: [f64; 4],
    pub ascent: f64,
    pub descent: f64,
    pub cap_height: f64,
}

/// The bounding box, ascent, descent and cap height of `font`, from its `head`, `hhea` and
/// `OS/2` tables. A font whose `OS/2` has no cap height gets its ascent as the cap height.
pub fn metrics(font: &[u8]) -> Option<Metrics> {
    let all = tables(font)?;
    let head = table(&all, b"head")?;
    let hhea = table(&all, b"hhea")?;
    let per_em = f64::from(u16_at(head, 18)?);
    if per_em <= 0.0 {
        return None;
    }
    let signed = |d: &[u8], at: usize| u16_at(d, at).map(|v| f64::from(v as i16) * 1000.0 / per_em);
    let ascent = signed(hhea, 4)?;
    let cap_height = table(&all, b"OS/2")
        .filter(|os2| u16_at(os2, 0).is_some_and(|version| version >= 2))
        .and_then(|os2| signed(os2, 88))
        .unwrap_or(ascent);
    Some(Metrics {
        bbox: [
            signed(head, 36)?,
            signed(head, 38)?,
            signed(head, 40)?,
            signed(head, 42)?,
        ],
        ascent,
        descent: signed(hhea, 6)?,
        cap_height,
    })
}

/// The glyph ids a composite glyph is built from; none for a simple glyph.
fn components(glyph: &[u8]) -> Vec<u16> {
    const WORDS: u16 = 0x0001;
    const SCALE: u16 = 0x0008;
    const MORE: u16 = 0x0020;
    const X_AND_Y: u16 = 0x0040;
    const TWO_BY_TWO: u16 = 0x0080;
    let mut out = Vec::new();
    if u16_at(glyph, 0).is_none_or(|n| n as i16 >= 0) {
        return out;
    }
    let mut at = 10;
    while let (Some(flags), Some(id)) = (u16_at(glyph, at), u16_at(glyph, at + 2)) {
        out.push(id);
        at += 4 + if flags & WORDS != 0 { 4 } else { 2 };
        at += if flags & SCALE != 0 {
            2
        } else if flags & X_AND_Y != 0 {
            4
        } else if flags & TWO_BY_TWO != 0 {
            8
        } else {
            0
        };
        if flags & MORE == 0 {
            break;
        }
    }
    out
}

/// The checksum of a table, as the font's table directory records it.
fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, c| {
        let mut word = [0u8; 4];
        word[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// `font` with only the outlines of `glyphs` (and glyph 0, the missing-glyph box) kept, and only
/// the tables a PDF needs. `None` when `font` is not a TrueType font this can read.
pub fn subset(font: &[u8], glyphs: &BTreeSet<u16>) -> Option<Vec<u8>> {
    let all = tables(font)?;
    let head = table(&all, b"head")?;
    let glyf = table(&all, b"glyf")?;
    let loca = table(&all, b"loca")?;
    let count = usize::from(u16_at(table(&all, b"maxp")?, 4)?);
    let long = u16_at(head, 50)? == 1;
    let offset = |id: usize| -> Option<usize> {
        if long {
            usize::try_from(u32_at(loca, 4 * id)?).ok()
        } else {
            Some(usize::from(u16_at(loca, 2 * id)?) * 2)
        }
    };
    let glyph = |id: usize| -> Option<&[u8]> { glyf.get(offset(id)?..offset(id + 1)?) };
    // Keep the glyphs asked for and, in turn, every glyph a composite one is built from.
    let mut keep: BTreeSet<u16> = BTreeSet::new();
    let mut todo: Vec<u16> = glyphs.iter().copied().chain([0]).collect();
    while let Some(id) = todo.pop() {
        if usize::from(id) < count && keep.insert(id) {
            todo.extend(glyph(usize::from(id)).map(components).unwrap_or_default());
        }
    }
    let mut new_glyf = Vec::new();
    let mut new_loca = Vec::with_capacity(4 * (count + 1));
    for id in 0..count {
        new_loca.extend_from_slice(&u32::try_from(new_glyf.len()).ok()?.to_be_bytes());
        if keep.contains(&u16::try_from(id).ok()?) {
            new_glyf.extend_from_slice(glyph(id)?);
            new_glyf.resize(new_glyf.len().next_multiple_of(4), 0);
        }
    }
    new_loca.extend_from_slice(&u32::try_from(new_glyf.len()).ok()?.to_be_bytes());
    // `loca` is now in the long format; the whole-font checksum is filled in at the end.
    let mut new_head = head.to_vec();
    new_head.get_mut(8..12)?.copy_from_slice(&[0; 4]);
    new_head.get_mut(50..52)?.copy_from_slice(&1u16.to_be_bytes());

    let mut out_tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for tag in KEEP {
        let data = match tag {
            b"glyf" => std::mem::take(&mut new_glyf),
            b"loca" => std::mem::take(&mut new_loca),
            b"head" => std::mem::take(&mut new_head),
            _ => match table(&all, tag) {
                Some(d) => d.to_vec(),
                // Hinting tables are optional.
                None if matches!(tag, b"cvt " | b"fpgm" | b"prep") => continue,
                None => return None,
            },
        };
        out_tables.push((*tag, data));
    }
    let n = u16::try_from(out_tables.len()).ok()?;
    let power = 1u16 << (15 - n.leading_zeros());
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&(power * 16).to_be_bytes());
    out.extend_from_slice(&(15 - power.leading_zeros() as u16).to_be_bytes());
    out.extend_from_slice(&((n - power) * 16).to_be_bytes());
    let mut at = 12 + 16 * out_tables.len();
    for (tag, data) in &out_tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(data).to_be_bytes());
        out.extend_from_slice(&u32::try_from(at).ok()?.to_be_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
        at += data.len().next_multiple_of(4);
    }
    let mut head_at = None;
    for (tag, data) in &out_tables {
        if tag == b"head" {
            head_at = Some(out.len());
        }
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out.get_mut(head_at? + 8..head_at? + 12)?
        .copy_from_slice(&adjust.to_be_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph_id(c: char) -> u16 {
        let Some(g) = wc_core::font::unicode_glyph(c) else {
            unreachable!("no glyph for {c}");
        };
        g.id
    }

    #[test]
    fn the_subset_is_a_readable_font_with_only_the_glyphs_asked_for() {
        let font = wc_core::font::UNICODE_FONT;
        let want: BTreeSet<u16> = "ШΩ".chars().map(glyph_id).collect();
        let Some(small) = subset(font, &want) else {
            unreachable!("Inter could not be subset");
        };
        assert!(small.len() < font.len() / 4, "{} of {} bytes", small.len(), font.len());
        // The whole file sums to the magic number, as the head checksum adjustment promises.
        assert_eq!(checksum(&small), 0xB1B0_AFBA);
        let Some(all) = tables(&small) else {
            unreachable!("the subset has no table directory");
        };
        let tags: Vec<&[u8; 4]> = all.iter().map(|(t, _)| t).collect();
        assert_eq!(tags, KEEP.to_vec());
        for (tag, data) in &all {
            let rec = 12 + 16 * all.iter().position(|(t, _)| t == tag).unwrap_or_default();
            if tag != b"head" {
                assert_eq!(u32_at(&small, rec + 4), Some(checksum(data)), "{tag:?}");
            }
        }
        // Glyph ids are kept: the glyphs asked for have outlines, others are empty.
        let Some(loca) = table(&all, b"loca") else {
            unreachable!("no loca");
        };
        let size = |id: u16| {
            let id = usize::from(id);
            u32_at(loca, 4 * id + 4).unwrap_or_default() - u32_at(loca, 4 * id).unwrap_or_default()
        };
        assert!(want.iter().all(|g| size(*g) > 0));
        assert_eq!(size(glyph_id('Ж')), 0);
        let Some(full) = tables(font) else {
            unreachable!("Inter has no tables");
        };
        assert_eq!(
            table(&all, b"maxp"),
            table(&full, b"maxp"),
            "every glyph id is still there"
        );
    }

    #[test]
    fn composite_glyphs_keep_the_glyphs_they_are_built_from() {
        // Cyrillic Й is built from И and a breve in most fonts; whatever it is built from must
        // keep its outline too.
        let font = wc_core::font::UNICODE_FONT;
        let Some(all) = tables(font) else {
            unreachable!("Inter has no tables");
        };
        let Some(composite) = "ЙЁёйΆΈ".chars().map(glyph_id).find(|id| {
            let small = subset(font, &BTreeSet::from([*id])).unwrap_or_default();
            let Some(sub) = tables(&small) else { return false };
            let Some(loca) = table(&sub, b"loca") else { return false };
            let Some(glyf) = table(&sub, b"glyf") else { return false };
            let at = |i: usize| usize::try_from(u32_at(loca, 4 * i).unwrap_or_default()).unwrap_or_default();
            let i = usize::from(*id);
            let parts = components(glyf.get(at(i)..at(i + 1)).unwrap_or_default());
            !parts.is_empty() && parts.iter().all(|p| at(usize::from(*p) + 1) > at(usize::from(*p)))
        }) else {
            unreachable!("no composite glyph among the accented letters of {} tables", all.len());
        };
        assert!(composite > 0);
    }

    #[test]
    fn inter_metrics_are_read_per_1000_em() {
        let Some(m) = metrics(wc_core::font::UNICODE_FONT) else {
            unreachable!("Inter has no metrics");
        };
        // Inter's caps are about as tall as Helvetica's (718).
        assert!((700.0..760.0).contains(&m.cap_height), "{m:?}");
        assert!(m.ascent > m.cap_height && m.descent < 0.0, "{m:?}");
        assert!(
            m.bbox[0] < 0.0 && m.bbox[1] < 0.0 && m.bbox[2] > 1000.0 && m.bbox[3] > m.ascent,
            "{m:?}"
        );
        assert_eq!(metrics(b"nope"), None);
    }

    #[test]
    fn a_font_that_is_not_truetype_is_not_subset() {
        assert_eq!(subset(b"not a font", &BTreeSet::new()), None);
        assert_eq!(subset(&[], &BTreeSet::from([1])), None);
    }
}
