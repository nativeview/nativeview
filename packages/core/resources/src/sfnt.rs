//! Pure, bounds-checked, zero-unsafe SFNT / TrueType Collection (TTC) inspection and single-face
//! extraction helpers (`wasm32`-clean).

use crate::font::FontFormat;

#[inline]
fn read_be_u16(bytes: &[u8], off: usize) -> Option<u16> {
    let s = bytes.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

#[inline]
fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn sfnt_table_dir_offset(bytes: &[u8], face_index: u32) -> Option<usize> {
    if bytes.get(0..4) == Some(b"ttcf") {
        let num_fonts = read_be_u32(bytes, 8)?;
        if face_index >= num_fonts {
            return None;
        }
        let off_pos = 12usize.checked_add((face_index as usize).checked_mul(4)?)?;
        return Some(read_be_u32(bytes, off_pos)? as usize);
    }
    (face_index == 0 && FontFormat::sniff(bytes).is_sfnt()).then_some(0)
}

/// Reads `maxp.numGlyphs` for `face_index` in an SFNT (`.ttf`/`.otf`) or TTC (`ttcf`) buffer.
pub fn sfnt_glyph_count(bytes: &[u8], face_index: u32) -> Option<usize> {
    let dir_off = sfnt_table_dir_offset(bytes, face_index)?;
    let num_tables = usize::from(read_be_u16(bytes, dir_off.checked_add(4)?)?);
    let recs_start = dir_off.checked_add(12)?;
    let recs_end = recs_start.checked_add(num_tables.checked_mul(16)?)?;
    if recs_end > bytes.len() {
        return None;
    }
    for i in 0..num_tables {
        let rec = recs_start + i * 16;
        if bytes.get(rec..rec + 4) == Some(b"maxp") {
            let off = read_be_u32(bytes, rec + 8)? as usize;
            let len = read_be_u32(bytes, rec + 12)? as usize;
            if len < 6 || off.checked_add(len)? > bytes.len() {
                return None;
            }
            return Some(usize::from(read_be_u16(bytes, off.checked_add(4)?)?));
        }
    }
    None
}

/// Extracts the `face_index`-th sub-face from a TrueType/OpenType Collection (`ttcf`) into a
/// standalone, 4-byte-aligned single-face SFNT buffer loadable at `face_index == 0`.
pub fn extract_ttc_face(ttc: &[u8], face_index: u32) -> Option<Vec<u8>> {
    if ttc.get(0..4) != Some(b"ttcf") {
        return None;
    }
    let dir_off = sfnt_table_dir_offset(ttc, face_index)?;
    let num_tables = usize::from(read_be_u16(ttc, dir_off.checked_add(4)?)?);
    if num_tables == 0 {
        return None;
    }
    let recs_start = dir_off.checked_add(12)?;
    let recs_len = num_tables.checked_mul(16)?;
    let recs_end = recs_start.checked_add(recs_len)?;
    if recs_end > ttc.len() {
        return None;
    }
    let header_len = 12usize.checked_add(recs_len)?;
    let mut total_len = header_len;
    for i in 0..num_tables {
        let rec = recs_start + i * 16;
        let off = read_be_u32(ttc, rec + 8)? as usize;
        let len = read_be_u32(ttc, rec + 12)? as usize;
        if off.checked_add(len)? > ttc.len() {
            return None;
        }
        let padded = len.checked_add(3)? & !3;
        total_len = total_len.checked_add(padded)?;
    }
    if total_len > u32::MAX as usize {
        return None;
    }
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&ttc[dir_off..recs_start]);
    let mut write_off = header_len;
    for i in 0..num_tables {
        let rec = recs_start + i * 16;
        let len = read_be_u32(ttc, rec + 12)? as usize;
        out.extend_from_slice(&ttc[rec..rec + 8]);
        out.extend_from_slice(&(write_off as u32).to_be_bytes());
        out.extend_from_slice(&(len as u32).to_be_bytes());
        write_off += (len + 3) & !3;
    }
    for i in 0..num_tables {
        let rec = recs_start + i * 16;
        let off = read_be_u32(ttc, rec + 8)? as usize;
        let len = read_be_u32(ttc, rec + 12)? as usize;
        out.extend_from_slice(&ttc[off..off + len]);
        let pad = (4 - (len & 3)) & 3;
        out.resize(out.len() + pad, 0);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_two_face_ttc() -> Vec<u8> {
        let mut ttc = Vec::new();
        // TTC header: tag, version 1.0, numFonts=2, offsets[2]
        let dir0: u32 = 20;
        let dir1: u32 = dir0 + 12 + 16;
        let maxp0_off: u32 = dir1 + 12 + 16;
        let maxp1_off: u32 = maxp0_off + 8; // 4-byte aligned (6 bytes + 2 pad)
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        ttc.extend_from_slice(&2u32.to_be_bytes());
        ttc.extend_from_slice(&dir0.to_be_bytes());
        ttc.extend_from_slice(&dir1.to_be_bytes());
        for off in [maxp0_off, maxp1_off] {
            ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
            ttc.extend_from_slice(&1u16.to_be_bytes());
            ttc.extend_from_slice(&16u16.to_be_bytes());
            ttc.extend_from_slice(&0u16.to_be_bytes());
            ttc.extend_from_slice(&0u16.to_be_bytes());
            ttc.extend_from_slice(b"maxp");
            ttc.extend_from_slice(&0u32.to_be_bytes());
            ttc.extend_from_slice(&off.to_be_bytes());
            ttc.extend_from_slice(&6u32.to_be_bytes());
        }
        // maxp face 0: 42 glyphs + 2 pad bytes
        ttc.extend_from_slice(&0x0000_5000u32.to_be_bytes());
        ttc.extend_from_slice(&42u16.to_be_bytes());
        ttc.extend_from_slice(&[0, 0]);
        // maxp face 1: 99 glyphs (unpadded end of file)
        ttc.extend_from_slice(&0x0000_5000u32.to_be_bytes());
        ttc.extend_from_slice(&99u16.to_be_bytes());
        ttc
    }

    #[test]
    fn extracts_each_ttc_subface_and_reads_glyph_counts() {
        let ttc = build_two_face_ttc();
        assert_eq!(sfnt_glyph_count(&ttc, 0), Some(42));
        assert_eq!(sfnt_glyph_count(&ttc, 1), Some(99));
        assert_eq!(sfnt_glyph_count(&ttc, 2), None);

        let f0 = extract_ttc_face(&ttc, 0).expect("face 0");
        let f1 = extract_ttc_face(&ttc, 1).expect("face 1");
        assert_eq!(FontFormat::sniff(&f0), FontFormat::TrueType);
        assert_eq!(FontFormat::sniff(&f1), FontFormat::TrueType);
        assert_eq!(sfnt_glyph_count(&f0, 0), Some(42));
        assert_eq!(sfnt_glyph_count(&f1, 0), Some(99));
        assert_eq!(f1.len() % 4, 0);
        assert!(extract_ttc_face(&ttc, 2).is_none());
        assert!(extract_ttc_face(&f0, 0).is_none());
        assert!(extract_ttc_face(b"ttcf\x00", 0).is_none());
    }
}
