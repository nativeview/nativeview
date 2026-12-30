//! The one decision whether a font can be embedded. Layout measures with a [`TrueType`] and export
//! subsets the same one, so a font that is not embeddable shapes no line that Helvetica prints.
use ttf_parser::{Face, GlyphId};

use super::super::super::chars::{is_default_ignorable, join_accents};
use super::glyf::Outlines;
use super::{BTreeMap, read_be_i16, read_be_u16, read_be_u32};

/// A TrueType font whose tables are complete enough to become a `/FontFile2` subset.
pub(crate) struct TrueType<'a> {
    pub(super) face: Face<'a>,
    pub(super) tables: BTreeMap<[u8; 4], &'a [u8]>,
    pub(super) head: &'a [u8],
    pub(super) hhea: &'a [u8],
    pub(super) maxp: &'a [u8],
    pub(super) outlines: Outlines<'a>,
}

impl<'a> TrueType<'a> {
    /// Returns `None` for OpenType/CFF outlines, font collections, and missing or truncated tables.
    pub(crate) fn parse(data: &'a [u8]) -> Option<Self> {
        let tables = parse_sfnt_tables(data)?;
        let table = |tag: &[u8; 4]| tables.get(tag).copied();
        let head = table(b"head")?.get(..54)?;
        let hhea = table(b"hhea")?.get(..36)?;
        let maxp = table(b"maxp").filter(|t| t.len() >= 32)?;
        let format = read_be_i16(head, 50).filter(|format| matches!(format, 0 | 1))?;
        if read_be_u32(maxp, 0)? != 0x10000 {
            return None;
        }
        let face = Face::parse(data, 0).ok()?;
        // The parser tolerates absent bearings, a missing hmtx and a missing cmap. Those faces
        // cannot provide reliable advances for layout or complete tables for embedding.
        let metrics = face.tables().hmtx?;
        let count = face.number_of_glyphs();
        if metrics.metrics.len() > count
            || metrics.bearings.len() != count - metrics.metrics.len()
            || face.tables().cmap.is_none()
            || face.units_per_em() == 0
        {
            return None;
        }
        let outlines = Outlines::new(table(b"glyf")?, table(b"loca")?, format, count)?;
        Some(Self {
            face,
            head,
            hhea,
            maxp,
            outlines,
            tables,
        })
    }

    /// Whether every outline can be copied. It reads the whole font, so [`super::super::PdfFontSet`]
    /// asks once, before anything is measured.
    pub(crate) fn is_sound(&self) -> bool {
        self.outlines.collect(0..self.outlines.count).is_some()
    }

    /// The glyph of `ch`: `.notdef` when the font has none, and nothing for an invisible character,
    /// which must not print a box.
    pub(super) fn glyph(&self, ch: char) -> Option<GlyphId> {
        self.face
            .glyph_index(ch)
            .filter(|gid| gid.0 < self.outlines.count)
            .or_else(|| (!is_default_ignorable(ch)).then_some(GlyphId(0)))
    }

    /// The characters that print `text` in this font.
    pub(crate) fn chars(&self, text: &str) -> impl Iterator<Item = char> {
        join_accents(text, move |ch| self.glyph(ch).is_some_and(|gid| gid.0 != 0))
    }

    /// Advance width in the thousandths of the font size the `/W` array holds.
    pub(super) fn advance_1000(&self, gid: GlyphId) -> u16 {
        let advance = u64::from(self.face.glyph_hor_advance(gid).unwrap_or(0));
        let upem = u64::from(self.face.units_per_em());
        ((advance * 1000 + upem / 2) / upem).min(65535) as u16
    }

    /// Advance width of `text` in points.
    pub(crate) fn text_width(&self, text: &str, size: f32) -> f32 {
        let units: u64 = self
            .chars(text)
            .filter_map(|ch| self.glyph(ch))
            .map(|gid| u64::from(self.advance_1000(gid)))
            .sum();
        units as f32 / 1000.0 * size
    }
}

pub(super) fn parse_sfnt_tables(data: &[u8]) -> Option<BTreeMap<[u8; 4], &[u8]>> {
    if data.len() < 12 {
        return None;
    }
    let sfnt_ver = read_be_u32(data, 0)?;
    // Accept TrueType sfnt (0x00010000 or 'true'). 'OTTO' has CFF outlines instead of glyf/loca,
    // and 'ttcf' is a collection that `/FontFile2` cannot hold.
    if sfnt_ver != 0x0001_0000 && sfnt_ver != u32::from_be_bytes(*b"true") {
        return None;
    }
    let num_tables = usize::from(read_be_u16(data, 4)?);
    let dir_end = 12usize.checked_add(num_tables.checked_mul(16)?)?;
    if dir_end > data.len() {
        return None;
    }
    let mut tables = BTreeMap::new();
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        let tag = [data[rec], data[rec + 1], data[rec + 2], data[rec + 3]];
        let offset = read_be_u32(data, rec + 8)? as usize;
        let length = read_be_u32(data, rec + 12)? as usize;
        let end = offset.checked_add(length)?;
        let slice = data.get(offset..end)?;
        if offset < dir_end || tables.insert(tag, slice).is_some() {
            return None;
        }
    }
    Some(tables)
}
