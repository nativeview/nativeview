//! Zero-panic, fuzz-safe pure-Rust TrueType / OpenType / TTC / WOFF / WOFF2 metadata inspector.
//!
//! Reads SFNT `head`, `name`, `OS/2`, and `fvar` tables with checked bounds and arithmetic so
//! arbitrary untrusted bytes never panic.

use crate::spec::{FontAxis, FontFormat, FontMetadata, FontStyle};

/// Errors produced by [`validate_font_container`] and [`inspect_font`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontInspectError {
    EmptyInput,
    UnrecognizedFormat,
    TruncatedHeader,
    InvalidFaceIndex,
    CorruptTableDirectory,
}

#[inline]
fn be_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

#[inline]
fn be_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn be_i32(b: &[u8], off: usize) -> Option<i32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// Detects the binary font container format from its leading magic bytes with zero allocations.
#[must_use]
pub fn detect_font_format(bytes: &[u8]) -> FontFormat {
    let Some(magic) = bytes.get(0..4) else {
        return FontFormat::Unknown;
    };
    match magic {
        [0x00, 0x01, 0x00, 0x00] | b"true" | b"typ1" => FontFormat::TrueType,
        b"OTTO" => FontFormat::OpenType,
        b"wOFF" => FontFormat::Woff,
        b"wOF2" => FontFormat::Woff2,
        b"ttcf" => FontFormat::TrueTypeCollection,
        _ => FontFormat::Unknown,
    }
}

/// Validates container header structure with zero heap allocations.
pub fn validate_font_container(bytes: &[u8]) -> Result<FontFormat, FontInspectError> {
    if bytes.is_empty() {
        return Err(FontInspectError::EmptyInput);
    }
    let fmt = detect_font_format(bytes);
    match fmt {
        FontFormat::Unknown => Err(FontInspectError::UnrecognizedFormat),
        FontFormat::TrueType | FontFormat::OpenType => {
            let num_tables = be_u16(bytes, 4).ok_or(FontInspectError::TruncatedHeader)?;
            let dir_end = 12usize
                .checked_add(usize::from(num_tables).checked_mul(16).ok_or(FontInspectError::CorruptTableDirectory)?)
                .ok_or(FontInspectError::CorruptTableDirectory)?;
            if num_tables == 0 || dir_end > bytes.len() {
                return Err(FontInspectError::TruncatedHeader);
            }
            Ok(fmt)
        }
        FontFormat::TrueTypeCollection => {
            let num_fonts = be_u32(bytes, 8).ok_or(FontInspectError::TruncatedHeader)?;
            if num_fonts == 0 || bytes.len() < 16 {
                return Err(FontInspectError::TruncatedHeader);
            }
            let first_off = be_u32(bytes, 12).ok_or(FontInspectError::TruncatedHeader)? as usize;
            if first_off >= bytes.len() {
                return Err(FontInspectError::TruncatedHeader);
            }
            Ok(fmt)
        }
        FontFormat::Woff => {
            if bytes.len() < 44 {
                return Err(FontInspectError::TruncatedHeader);
            }
            Ok(fmt)
        }
        FontFormat::Woff2 => {
            if bytes.len() < 48 {
                return Err(FontInspectError::TruncatedHeader);
            }
            Ok(fmt)
        }
    }
}

struct TableDir<'a> {
    data: &'a [u8],
    offset_table: usize,
    num_tables: u16,
}

impl<'a> TableDir<'a> {
    fn open(bytes: &'a [u8], offset_table: usize) -> Result<Self, FontInspectError> {
        let num_tables = be_u16(bytes, offset_table.checked_add(4).ok_or(FontInspectError::TruncatedHeader)?)
            .ok_or(FontInspectError::TruncatedHeader)?;
        let records_start = offset_table.checked_add(12).ok_or(FontInspectError::TruncatedHeader)?;
        let records_len = usize::from(num_tables)
            .checked_mul(16)
            .ok_or(FontInspectError::CorruptTableDirectory)?;
        let end = records_start
            .checked_add(records_len)
            .ok_or(FontInspectError::CorruptTableDirectory)?;
        if num_tables == 0 || end > bytes.len() {
            return Err(FontInspectError::TruncatedHeader);
        }
        Ok(Self {
            data: bytes,
            offset_table,
            num_tables,
        })
    }

    fn table(&self, tag: &[u8; 4]) -> Option<&'a [u8]> {
        let base = self.offset_table.checked_add(12)?;
        for i in 0..usize::from(self.num_tables) {
            let rec = base.checked_add(i.checked_mul(16)?)?;
            if self.data.get(rec..rec + 4) == Some(tag.as_slice()) {
                let off = be_u32(self.data, rec + 8)? as usize;
                let len = be_u32(self.data, rec + 12)? as usize;
                let end = off.checked_add(len)?;
                return self.data.get(off..end);
            }
        }
        None
    }
}

fn decode_utf16be(raw: &[u8]) -> Option<String> {
    if raw.len() < 2 {
        return None;
    }
    let units = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]));
    let mut out = String::with_capacity(raw.len() / 2);
    for ch in char::decode_utf16(units) {
        match ch {
            Ok(c) if c != '\0' => out.push(c),
            Ok(_) => {}
            Err(_) => out.push('\u{FFFD}'),
        }
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn decode_mac_roman(raw: &[u8]) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    for &b in raw {
        if b == 0 {
            continue;
        }
        if b < 0x80 {
            out.push(char::from(b));
        } else {
            out.push('\u{FFFD}');
        }
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn read_name_id(name_table: &[u8], target_id: u16) -> Option<String> {
    let count = be_u16(name_table, 2)?;
    let storage_off = be_u16(name_table, 4)? as usize;
    if storage_off > name_table.len() {
        return None;
    }
    let mut best_rank: u8 = 0;
    let mut best_val: Option<String> = None;

    for i in 0..usize::from(count) {
        let Some(rec) = 6usize.checked_add(i.checked_mul(12)?) else {
            break;
        };
        if rec + 12 > name_table.len() {
            break;
        }
        let platform_id = be_u16(name_table, rec)?;
        let encoding_id = be_u16(name_table, rec + 2)?;
        let language_id = be_u16(name_table, rec + 4)?;
        let name_id = be_u16(name_table, rec + 6)?;
        if name_id != target_id {
            continue;
        }
        let length = be_u16(name_table, rec + 8)? as usize;
        let offset = be_u16(name_table, rec + 10)? as usize;
        let Some(start) = storage_off.checked_add(offset) else {
            continue;
        };
        let Some(end) = start.checked_add(length) else {
            continue;
        };
        let Some(slice) = name_table.get(start..end) else {
            continue;
        };

        let (rank, decoded) = match (platform_id, encoding_id, language_id) {
            // Windows Unicode BMP English (US) — highest priority.
            (3, 1 | 10, 0x0409) => (5, decode_utf16be(slice)),
            // Any Windows Unicode BMP.
            (3, 1 | 10, _) => (4, decode_utf16be(slice)),
            // Unicode platform.
            (0, _, _) => (3, decode_utf16be(slice)),
            // Mac Roman English.
            (1, 0, 0) => (2, decode_mac_roman(slice)),
            // Any Mac Roman.
            (1, 0, _) => (1, decode_mac_roman(slice)),
            _ => (0, None),
        };
        if rank > best_rank
            && let Some(val) = decoded
        {
            best_rank = rank;
            best_val = Some(val);
            if best_rank == 5 {
                break;
            }
        }
    }
    best_val
}

fn fixed_16_16(raw: i32) -> f32 {
    (f64::from(raw) / 65_536.0) as f32
}

fn parse_fvar_axes(fvar: &[u8], name_table: Option<&[u8]>) -> Vec<FontAxis> {
    let Some(axes_off) = be_u16(fvar, 4).map(usize::from) else {
        return Vec::new();
    };
    let Some(axis_count) = be_u16(fvar, 8).map(usize::from) else {
        return Vec::new();
    };
    let Some(axis_size) = be_u16(fvar, 10).map(usize::from) else {
        return Vec::new();
    };
    if axis_size < 20 || axis_count == 0 {
        return Vec::new();
    }
    // Cap axis count to a sane bound against maliciously crafted headers.
    let capped = axis_count.min(64);
    let mut axes = Vec::with_capacity(capped);
    for i in 0..capped {
        let Some(off) = axes_off.checked_add(i.saturating_mul(axis_size)) else {
            break;
        };
        let Some(tag_bytes) = fvar.get(off..off.saturating_add(4)) else {
            break;
        };
        let (Some(min_raw), Some(def_raw), Some(max_raw), Some(name_id)) = (
            be_i32(fvar, off + 4),
            be_i32(fvar, off + 8),
            be_i32(fvar, off + 12),
            be_u16(fvar, off + 18),
        ) else {
            break;
        };
        let tag: String = tag_bytes
            .iter()
            .map(|&b| if b.is_ascii_graphic() { char::from(b) } else { '?' })
            .collect();
        let name = name_table
            .and_then(|nt| read_name_id(nt, name_id))
            .unwrap_or_default();
        axes.push(FontAxis {
            tag,
            name,
            min_value: fixed_16_16(min_raw),
            default_value: fixed_16_16(def_raw),
            max_value: fixed_16_16(max_raw),
        });
    }
    axes
}

/// Inspects metadata for face `face_index` (0 for standalone TTF/OTF/WOFF/WOFF2, `0..numFonts`
/// for TrueType Collections). Never panics on malformed or truncated inputs.
pub fn inspect_font_face(bytes: &[u8], face_index: u32) -> Result<FontMetadata, FontInspectError> {
    let format = validate_font_container(bytes)?;
    if matches!(format, FontFormat::Woff | FontFormat::Woff2) {
        if face_index != 0 {
            return Err(FontInspectError::InvalidFaceIndex);
        }
        return Ok(FontMetadata {
            family: String::new(),
            subfamily: String::new(),
            postscript_name: String::new(),
            format,
            weight: 400,
            style: FontStyle::Normal,
            is_variable: false,
            units_per_em: 0,
            axes: Vec::new(),
        });
    }

    let sfnt_offset = if format == FontFormat::TrueTypeCollection {
        let num_fonts = be_u32(bytes, 8).ok_or(FontInspectError::TruncatedHeader)?;
        if face_index >= num_fonts {
            return Err(FontInspectError::InvalidFaceIndex);
        }
        let table_pos = 12usize
            .checked_add((face_index as usize).checked_mul(4).ok_or(FontInspectError::InvalidFaceIndex)?)
            .ok_or(FontInspectError::InvalidFaceIndex)?;
        be_u32(bytes, table_pos).ok_or(FontInspectError::TruncatedHeader)? as usize
    } else {
        if face_index != 0 {
            return Err(FontInspectError::InvalidFaceIndex);
        }
        0
    };

    let dir = TableDir::open(bytes, sfnt_offset)?;
    let name_table = dir.table(b"name");
    let head_table = dir.table(b"head");
    let os2_table = dir.table(b"OS/2");
    let fvar_table = dir.table(b"fvar");

    let family = name_table
        .and_then(|nt| read_name_id(nt, 16).or_else(|| read_name_id(nt, 1)))
        .unwrap_or_default();
    let subfamily = name_table
        .and_then(|nt| read_name_id(nt, 17).or_else(|| read_name_id(nt, 2)))
        .unwrap_or_default();
    let postscript_name = name_table
        .and_then(|nt| read_name_id(nt, 6))
        .unwrap_or_default();

    let units_per_em = head_table.and_then(|h| be_u16(h, 18)).unwrap_or(0);
    let mac_style = head_table.and_then(|h| be_u16(h, 44)).unwrap_or(0);

    let weight = os2_table
        .and_then(|o| be_u16(o, 4))
        .map(|w| w.clamp(1, 1000))
        .unwrap_or(400);
    let fs_selection = os2_table.and_then(|o| be_u16(o, 62)).unwrap_or(0);
    let style = if (fs_selection & 0x0200) != 0 {
        FontStyle::Oblique
    } else if (fs_selection & 0x0001) != 0 || (mac_style & 0x0002) != 0 {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    };

    let axes = fvar_table
        .map(|fv| parse_fvar_axes(fv, name_table))
        .unwrap_or_default();

    Ok(FontMetadata {
        family,
        subfamily,
        postscript_name,
        format,
        weight,
        style,
        is_variable: !axes.is_empty(),
        units_per_em,
        axes,
    })
}

/// Inspects metadata for the primary face (`face_index == 0`) of a font payload.
pub fn inspect_font(bytes: &[u8]) -> Result<FontMetadata, FontInspectError> {
    inspect_font_face(bytes, 0)
}
