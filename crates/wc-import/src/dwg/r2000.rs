//! The container of AutoCAD 2000 drawings (`AC1015`, R15) (#2028).
//!
//! Unlike the 2004 and later files, an R15 file has no pages, no compression and no
//! scrambling: the sections lie in the file as they are, found through the *section locator
//! records* in the file header. [`read_sections`] returns them under the names the later
//! versions use, so the object decoding reads them the same way.
//!
//! The layout below is from the Open Design Specification for .dwg files (chapter 3, "R13-R15
//! DWG file format organization", and chapter 23.1, the R13-R15 object map); what was also seen
//! in two real AutoCAD 2000 drawings is marked "observed":
//!
//! - `0x00`: the version, `AC1015`.
//! - `0x0B`: the maintenance release (specification: five zero bytes then this byte in R14; the
//!   two real files have 6 here).
//! - `0x13`: the code page (RS) the drawing's texts are stored in (observed: 30, Windows-1252).
//! - `0x15`: the number of section locator records (RL; observed: 6), then each record as a
//!   record number (RC), a seeker (RL, an absolute file address) and a size (RL). Record 0 is
//!   the header variables, 1 the classes, 2 the object map; 3 to 5 (an unknown table, the
//!   MEASUREMENT variable, and one the specification does not know) are not needed.
//! - After the records: a CRC (RS) and a 16-byte sentinel (both observed where the
//!   specification puts them). The CRC is not checked; the sentinel is.
//!
//! The classes section is laid out as in 2004 (a sentinel, a size and the class data), but
//! its classes are shorter (see `classes`). The object map has the same layout as the
//! decompressed 2004 one, but its object offsets are absolute file addresses (specification,
//! 23.2): the objects section returned here is therefore the whole file.

use super::{Section, Sections, Version, bad};
use crate::Result;

/// Where the number of section locator records is.
const RECORDS_AT: usize = 0x15;
/// The most section locator records a file may have (the specification has seen 6).
const MAX_RECORDS: u32 = 64;
/// The sentinel after the section locator records and their CRC.
pub(crate) const HEADER_SENTINEL: [u8; 16] = [
    0x95, 0xA0, 0x4E, 0x28, 0x99, 0x82, 0x1A, 0xE5, 0x5E, 0x41, 0xE0, 0x5F, 0x9D, 0x3A, 0x4D, 0x00,
];

/// The names the sections of records 0, 1 and 2 are returned under.
const NAMES: [(u8, &str); 3] = [(0, "AcDb:Header"), (1, "AcDb:Classes"), (2, "AcDb:Handles")];

/// Read the sections of an AutoCAD 2000 file. `max_total` bounds what they may hold in all:
/// the whole file (the objects) and the sections read from it.
pub fn read_sections(bytes: &[u8], max_total: usize) -> Result<Sections> {
    let cut = || bad("the file header is cut off");
    let u32_at = |at: usize| -> Result<u32> {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or_else(cut)
    };
    let count = u32_at(RECORDS_AT)?;
    if count > MAX_RECORDS {
        return Err(bad(format!("the file header lists {count} sections")));
    }
    let records_at = RECORDS_AT + 4;
    let end = records_at + count as usize * 9;
    // The CRC, then the sentinel.
    let sentinel = bytes.get(end + 2..end + 2 + HEADER_SENTINEL.len()).ok_or_else(cut)?;
    if sentinel != HEADER_SENTINEL {
        return Err(bad("the file header is damaged (its sentinel is wrong)"));
    }
    let mut total = bytes.len();
    if total > max_total {
        return Err(bad("the file is too large"));
    }
    let mut sections = Vec::new();
    for i in 0..count as usize {
        let at = records_at + i * 9;
        let number = *bytes.get(at).ok_or_else(cut)?;
        let Some((_, name)) = NAMES.iter().find(|(n, _)| *n == number) else {
            continue;
        };
        if sections.iter().any(|s: &Section| s.name == *name) {
            return Err(bad(format!("section {name} is listed twice in the file header")));
        }
        let seeker = u32_at(at + 1)? as usize;
        let size = u32_at(at + 5)? as usize;
        let data = seeker
            .checked_add(size)
            .and_then(|e| bytes.get(seeker..e))
            .ok_or_else(|| bad(format!("section {name} reaches past the end of the file")))?;
        total = total
            .checked_add(size)
            .filter(|t| *t <= max_total)
            .ok_or_else(|| bad("the file's sections hold too much to read"))?;
        sections.push(Section {
            name: (*name).to_owned(),
            id: u32::from(number),
            data: data.to_vec(),
        });
    }
    // The object map's offsets count from the start of the file.
    sections.push(Section {
        name: "AcDb:AcDbObjects".to_owned(),
        id: u32::MAX,
        data: bytes.to_vec(),
    });
    Ok(Sections {
        version: Version::R2000,
        sections,
        skipped: Vec::new(),
        maint: bytes.get(0x0B).copied().unwrap_or(0),
        codepage: bytes.get(0x13..0x15).map_or(0, |b| u16::from_le_bytes([b[0], b[1]])),
    })
}
