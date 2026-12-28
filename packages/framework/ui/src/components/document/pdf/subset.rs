//! Pure-Rust TrueType (`.ttf`) font subsetter, `/ToUnicode` CMap generator, and real glyph
//! advance width metrics for ISO 32000-1 `Type0` / `CIDFontType2` / `Identity-H` embedding.
//!
//! Subsets `head`, `hhea`, `maxp`, `hmtx`, `loca`, `glyf`, `cmap`, `post`, and optional `name` /
//! `OS/2` tables, remapping original glyph IDs to contiguous subset GIDs `0..N` while recursively
//! pulling in and rewriting composite glyph component indices.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt::Write as _;

use ttf_parser::{Face, GlyphId, name_id};

use super::encode::{sanitize_ps_name, subset_tag};

const MAX_SUBSET_GLYPHS: usize = 65_534;
const MAX_COMPOSITE_COMPONENTS: usize = 256;

/// Subsetted TrueType font ready to embed as PDF `Type0` + `CIDFontType2` + `/ToUnicode` CMap.
#[derive(Debug, Clone)]
pub(crate) struct EmbeddedFontSubset {
    /// ISO 32000-1 §9.6.4 tagged PostScript name (`ABCDEF+FontName`).
    pub(crate) base_font: String,
    pub(crate) bbox: [i16; 4],
    pub(crate) ascent: i16,
    pub(crate) descent: i16,
    pub(crate) cap_height: i16,
    pub(crate) italic_angle: f32,
    pub(crate) stem_v: i16,
    pub(crate) flags: u32,
    pub(crate) char_to_new_gid: HashMap<char, u16>,
    /// Advance widths in 1000-unit PDF glyph space, indexed by contiguous subset GID `0..N`.
    pub(crate) widths_1000: Vec<u16>,
    /// Valid minimal TrueType (`sfnt`) binary for `/FontFile2`.
    pub(crate) ttf_bytes: Vec<u8>,
    /// ISO 32000-1 §9.10.3 `/ToUnicode` CMap stream bytes.
    pub(crate) tounicode_cmap: Vec<u8>,
}

impl EmbeddedFontSubset {
    /// Maps UTF-8 `text` into contiguous subset glyph IDs for `<XXXX...>` `Identity-H` strings.
    pub(crate) fn encode_text_gids(&self, text: &str) -> Vec<u16> {
        let mut gids = Vec::with_capacity(text.chars().count());
        for ch in text.chars() {
            let gid = self.char_to_new_gid.get(&ch).copied().unwrap_or(0);
            gids.push(gid);
        }
        gids
    }

    /// Computes exact horizontal advance width in points using real TrueType glyph metrics.
    pub(crate) fn measure_text_width(&self, text: &str, font_size: f32) -> f32 {
        let scale = font_size / 1000.0;
        let mut total_units = 0u64;
        for ch in text.chars() {
            let gid = self.char_to_new_gid.get(&ch).copied().unwrap_or(0) as usize;
            let w = self.widths_1000.get(gid).copied().unwrap_or(0);
            total_units = total_units.saturating_add(u64::from(w));
        }
        total_units as f32 * scale
    }

    /// Formats the PDF CIDFont `/W` width array (`[ 0 [ w0 w1 ... ] ]`).
    pub(crate) fn format_widths_array(&self) -> String {
        let mut out = String::with_capacity(self.widths_1000.len() * 5 + 16);
        out.push_str("[ 0 [");
        for &w in &self.widths_1000 {
            let _ = write!(out, " {w}");
        }
        out.push_str(" ] ]");
        out
    }
}

/// Measures `text` advance width in points directly from raw TrueType bytes.
/// Returns `None` if `font_data` is not a valid TrueType/OpenType face.
pub fn measure_ttf_text_width(font_data: &[u8], text: &str, font_size: f32) -> Option<f32> {
    if !font_size.is_finite() || font_size <= 0.0 {
        return None;
    }
    let face = Face::parse(font_data, 0).ok()?;
    let upem = f32::from(face.units_per_em());
    if upem <= 0.0 {
        return None;
    }
    let mut total = 0u64;
    for ch in text.chars() {
        let gid = face.glyph_index(ch).unwrap_or(GlyphId(0));
        let adv = face.glyph_hor_advance(gid).unwrap_or(0);
        total = total.saturating_add(u64::from(adv));
    }
    Some((total as f32 / upem) * font_size)
}

#[inline]
fn read_be_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

#[inline]
fn read_be_i16(b: &[u8], off: usize) -> Option<i16> {
    read_be_u16(b, off).map(|v| v as i16)
}

#[inline]
fn read_be_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn parse_sfnt_tables(data: &[u8]) -> Option<BTreeMap<[u8; 4], &[u8]>> {
    if data.len() < 12 {
        return None;
    }
    let sfnt_ver = read_be_u32(data, 0)?;
    // Accept TrueType sfnt (0x00010000 or 'true'). CFF ('OTTO') uses CFF outlines, not glyf/loca.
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
        tables.insert(tag, slice);
    }
    Some(tables)
}

fn glyph_range(loca: &[u8], index_to_loc_format: i16, orig_gid: u16) -> Option<(usize, usize)> {
    let idx = usize::from(orig_gid);
    match index_to_loc_format {
        0 => {
            let a = usize::from(read_be_u16(loca, idx.checked_mul(2)?)?) * 2;
            let b = usize::from(read_be_u16(loca, idx.checked_add(1)?.checked_mul(2)?)?) * 2;
            (b >= a).then_some((a, b))
        }
        1 => {
            let a = read_be_u32(loca, idx.checked_mul(4)?)? as usize;
            let b = read_be_u32(loca, idx.checked_add(1)?.checked_mul(4)?)? as usize;
            (b >= a).then_some((a, b))
        }
        _ => None,
    }
}

/// Walks a composite `glyf` record, returning component original GIDs and their byte offsets.
fn composite_component_refs(glyph_bytes: &[u8]) -> Vec<(usize, u16)> {
    let mut refs = Vec::new();
    let Some(num_contours) = read_be_i16(glyph_bytes, 0) else {
        return refs;
    };
    if num_contours >= 0 || glyph_bytes.len() < 10 {
        return refs;
    }
    let mut pos = 10usize;
    for _ in 0..MAX_COMPOSITE_COMPONENTS {
        let Some(flags) = read_be_u16(glyph_bytes, pos) else {
            break;
        };
        let Some(comp_gid) = read_be_u16(glyph_bytes, pos + 2) else {
            break;
        };
        refs.push((pos + 2, comp_gid));
        pos += 4;
        pos += if (flags & 0x0001) != 0 { 4 } else { 2 }; // ARG_1_AND_2_ARE_WORDS
        if (flags & 0x0008) != 0 {
            pos += 2; // WE_HAVE_A_SCALE
        } else if (flags & 0x0040) != 0 {
            pos += 4; // WE_HAVE_AN_X_AND_Y_SCALE
        } else if (flags & 0x0080) != 0 {
            pos += 8; // WE_HAVE_A_TWO_BY_TWO
        }
        if pos > glyph_bytes.len() || (flags & 0x0020) == 0 {
            break; // MORE_COMPONENTS not set
        }
    }
    refs
}

fn build_tounicode_cmap(new_gid_to_char: &BTreeMap<u16, char>) -> Vec<u8> {
    let mut s = String::with_capacity(512 + new_gid_to_char.len() * 24);
    s.push_str(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n",
    );
    let entries: Vec<(u16, char)> = new_gid_to_char.iter().map(|(&g, &c)| (g, c)).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for &(gid, ch) in chunk {
            let mut u16_buf = [0u16; 2];
            let units = ch.encode_utf16(&mut u16_buf);
            let _ = write!(s, "<{gid:04X}> <");
            for &unit in units.iter() {
                let _ = write!(s, "{unit:04X}");
            }
            s.push_str(">\n");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n",
    );
    s.into_bytes()
}

/// Builds a minimal valid `cmap` table containing a Format 12 (Unicode full repertoire) subtable
/// so any external TrueType parser inspecting `/FontFile2` resolves every subset character cleanly.
fn build_minimal_cmap(char_to_new_gid: &HashMap<char, u16>) -> Vec<u8> {
    let mut pairs: Vec<(u32, u32)> = char_to_new_gid
        .iter()
        .map(|(&ch, &gid)| (ch as u32, u32::from(gid)))
        .collect();
    pairs.sort_unstable_by_key(|&(cp, _)| cp);

    // Coalesce contiguous runs where both codepoint and GID step by +1.
    let mut groups: Vec<(u32, u32, u32)> = Vec::new();
    for (cp, gid) in pairs {
        if let Some(last) = groups.last_mut()
            && cp == last.1 + 1
            && gid == last.2 + (last.1 - last.0) + 1
        {
            last.1 = cp;
        } else {
            groups.push((cp, cp, gid));
        }
    }

    let subtable_len = (16 + groups.len() * 12) as u32;
    let mut out = Vec::with_capacity(12 + subtable_len as usize);
    // cmap header: version 0, 1 encoding record (Platform 3 Microsoft, Encoding 10 UCS-4)
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&10u16.to_be_bytes());
    out.extend_from_slice(&12u32.to_be_bytes());
    // Format 12 subtable
    out.extend_from_slice(&12u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&subtable_len.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(groups.len() as u32).to_be_bytes());
    for (start, end, start_gid) in groups {
        out.extend_from_slice(&start.to_be_bytes());
        out.extend_from_slice(&end.to_be_bytes());
        out.extend_from_slice(&start_gid.to_be_bytes());
    }
    out
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let (chunks, rem) = data.as_chunks::<4>();
    for c in chunks {
        sum = sum.wrapping_add(u32::from_be_bytes(*c));
    }
    if !rem.is_empty() {
        let mut last = [0u8; 4];
        last[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(last));
    }
    sum
}

fn assemble_sfnt(tables: BTreeMap<[u8; 4], Vec<u8>>) -> Option<Vec<u8>> {
    let num_tables = u16::try_from(tables.len()).ok()?;
    if num_tables == 0 {
        return None;
    }
    let entry_selector = (15u16).saturating_sub(num_tables.leading_zeros() as u16);
    let search_range = (1u16 << entry_selector).saturating_mul(16);
    let range_shift = num_tables.saturating_mul(16).saturating_sub(search_range);

    let header_len = 12usize + usize::from(num_tables) * 16;
    let total_data: usize = tables.values().map(|v| (v.len() + 3) & !3).sum();
    let mut out = Vec::with_capacity(header_len + total_data);

    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&num_tables.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());

    let mut cur_offset = header_len;
    let mut head_offset = None;
    for (&tag, data) in &tables {
        let csum = sfnt_checksum(data);
        if tag == *b"head" {
            head_offset = Some(cur_offset);
        }
        out.extend_from_slice(&tag);
        out.extend_from_slice(&csum.to_be_bytes());
        out.extend_from_slice(&(cur_offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        cur_offset += (data.len() + 3) & !3;
    }

    for data in tables.values() {
        out.extend_from_slice(data);
        let pad = (4 - (data.len() % 4)) % 4;
        out.resize(out.len() + pad, 0);
    }

    if let Some(hoff) = head_offset
        && let Some(adj_slot) = out.get_mut(hoff + 8..hoff + 12)
    {
        adj_slot.copy_from_slice(&0u32.to_be_bytes());
        let whole_sum = sfnt_checksum(&out);
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(whole_sum);
        if let Some(slot) = out.get_mut(hoff + 8..hoff + 12) {
            slot.copy_from_slice(&adjustment.to_be_bytes());
        }
    }
    Some(out)
}

/// Subsets TrueType `font_data` to only the glyphs required by `used_chars` (plus `.notdef` and
/// composite component dependencies). Returns `None` cleanly on corrupt, empty, or CFF-only fonts.
pub(crate) fn subset_truetype(font_data: &[u8], used_chars: &[char]) -> Option<EmbeddedFontSubset> {
    if font_data.is_empty() {
        return None;
    }
    let face = Face::parse(font_data, 0).ok()?;
    let tables = parse_sfnt_tables(font_data)?;
    let orig_head = *tables.get(b"head")?;
    let orig_hhea = *tables.get(b"hhea")?;
    let orig_maxp = *tables.get(b"maxp")?;
    let orig_loca = *tables.get(b"loca")?;
    let orig_glyf = *tables.get(b"glyf")?;
    if orig_head.len() < 54 || orig_hhea.len() < 36 || orig_maxp.len() < 6 {
        return None;
    }

    let upem = face.units_per_em();
    if upem == 0 {
        return None;
    }
    let index_to_loc_format = read_be_i16(orig_head, 50)?;
    if index_to_loc_format != 0 && index_to_loc_format != 1 {
        return None;
    }
    let orig_num_glyphs = face.number_of_glyphs();

    // 1. Collect original GIDs needed by used characters + recursive composite glyph closure.
    let mut included_orig: BTreeSet<u16> = BTreeSet::new();
    let mut queue: VecDeque<u16> = VecDeque::new();
    included_orig.insert(0);
    queue.push_back(0);

    let mut char_to_orig: BTreeMap<char, u16> = BTreeMap::new();
    for &ch in used_chars {
        let orig_gid = face.glyph_index(ch).map(|g| g.0).unwrap_or(0);
        char_to_orig.insert(ch, orig_gid);
        if included_orig.len() < MAX_SUBSET_GLYPHS && included_orig.insert(orig_gid) {
            queue.push_back(orig_gid);
        }
    }

    while let Some(gid) = queue.pop_front() {
        if gid >= orig_num_glyphs {
            continue;
        }
        let Some((start, end)) = glyph_range(orig_loca, index_to_loc_format, gid) else {
            continue;
        };
        if start == end || end > orig_glyf.len() {
            continue;
        }
        for (_, comp_gid) in composite_component_refs(&orig_glyf[start..end]) {
            if comp_gid < orig_num_glyphs
                && included_orig.len() < MAX_SUBSET_GLYPHS
                && included_orig.insert(comp_gid)
            {
                queue.push_back(comp_gid);
            }
        }
    }

    // 2. Map original GIDs -> contiguous subset GIDs `0..N` (0 stays 0).
    let orig_list: Vec<u16> = included_orig.into_iter().collect();
    let mut orig_to_new: HashMap<u16, u16> = HashMap::with_capacity(orig_list.len());
    for (new_idx, &orig_gid) in orig_list.iter().enumerate() {
        orig_to_new.insert(orig_gid, u16::try_from(new_idx).ok()?);
    }

    let mut char_to_new_gid: HashMap<char, u16> = HashMap::with_capacity(char_to_orig.len());
    let mut new_gid_to_char: BTreeMap<u16, char> = BTreeMap::new();
    for (ch, orig_gid) in char_to_orig {
        let new_gid = orig_to_new.get(&orig_gid).copied().unwrap_or(0);
        char_to_new_gid.insert(ch, new_gid);
        if new_gid != 0 {
            new_gid_to_char.entry(new_gid).or_insert(ch);
        }
    }

    // 3. Rebuild `glyf`, `loca` (32-bit long format), `hmtx`, and PDF 1000-unit widths.
    let num_glyphs = u16::try_from(orig_list.len()).ok()?;
    let mut new_glyf: Vec<u8> = Vec::with_capacity(orig_list.len() * 64);
    let mut new_loca: Vec<u8> = Vec::with_capacity((orig_list.len() + 1) * 4);
    let mut new_hmtx: Vec<u8> = Vec::with_capacity(orig_list.len() * 4);
    let mut widths_1000: Vec<u16> = Vec::with_capacity(orig_list.len());

    for &orig_gid in &orig_list {
        let glyf_start = u32::try_from(new_glyf.len()).ok()?;
        new_loca.extend_from_slice(&glyf_start.to_be_bytes());

        if orig_gid < orig_num_glyphs
            && let Some((start, end)) = glyph_range(orig_loca, index_to_loc_format, orig_gid)
            && start < end
            && end <= orig_glyf.len()
        {
            let mut record = orig_glyf[start..end].to_vec();
            for (gid_off, comp_orig) in composite_component_refs(&record) {
                let remapped = orig_to_new.get(&comp_orig).copied().unwrap_or(0);
                if let Some(slot) = record.get_mut(gid_off..gid_off + 2) {
                    slot.copy_from_slice(&remapped.to_be_bytes());
                }
            }
            new_glyf.extend_from_slice(&record);
            while !new_glyf.len().is_multiple_of(4) {
                new_glyf.push(0);
            }
        }

        let adv = face.glyph_hor_advance(GlyphId(orig_gid)).unwrap_or(0);
        let lsb = face.glyph_hor_side_bearing(GlyphId(orig_gid)).unwrap_or(0);
        new_hmtx.extend_from_slice(&adv.to_be_bytes());
        new_hmtx.extend_from_slice(&lsb.to_be_bytes());
        let scaled = ((u64::from(adv) * 1000 + u64::from(upem) / 2) / u64::from(upem)).min(65535);
        widths_1000.push(scaled as u16);
    }
    // Ensure non-empty `glyf` stream even if all referenced glyphs are whitespace/empty outlines,
    // keeping every glyph's empty range (`start == end == 0`) strictly bounded by `glyf.len()`.
    if new_glyf.is_empty() {
        new_glyf.extend_from_slice(&[0u8; 4]);
    }
    let glyf_end = u32::try_from(new_glyf.len()).ok()?;
    new_loca.extend_from_slice(&glyf_end.to_be_bytes());

    // 4. Patch `head`, `hhea`, `maxp`, emit minimal `post` v3.0 & `cmap` Format 12.
    let mut new_head = orig_head[..54].to_vec();
    new_head[8..12].copy_from_slice(&0u32.to_be_bytes());
    new_head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long 32-bit `loca`

    let mut new_hhea = orig_hhea[..36].to_vec();
    new_hhea[34..36].copy_from_slice(&num_glyphs.to_be_bytes());

    let mut new_maxp = orig_maxp.to_vec();
    new_maxp[4..6].copy_from_slice(&num_glyphs.to_be_bytes());

    let mut new_post = vec![0u8; 32];
    new_post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    if let Some(orig_post) = tables.get(b"post")
        && orig_post.len() >= 16
    {
        new_post[4..16].copy_from_slice(&orig_post[4..16]);
    }

    let mut out_tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    out_tables.insert(*b"head", new_head);
    out_tables.insert(*b"hhea", new_hhea);
    out_tables.insert(*b"maxp", new_maxp);
    out_tables.insert(*b"hmtx", new_hmtx);
    out_tables.insert(*b"loca", new_loca);
    out_tables.insert(*b"glyf", new_glyf);
    out_tables.insert(*b"post", new_post);
    out_tables.insert(*b"cmap", build_minimal_cmap(&char_to_new_gid));
    if let Some(os2) = tables.get(b"OS/2") {
        out_tables.insert(*b"OS/2", os2.to_vec());
    }
    if let Some(name_tbl) = tables.get(b"name")
        && name_tbl.len() <= 16_384
    {
        out_tables.insert(*b"name", name_tbl.to_vec());
    }

    let ttf_bytes = assemble_sfnt(out_tables)?;
    let tounicode_cmap = build_tounicode_cmap(&new_gid_to_char);

    // 5. Extract PDF FontDescriptor metrics in 1000-unit space.
    let scale_i16 = |v: i16| -> i16 {
        let scaled = (i64::from(v) * 1000) / i64::from(upem);
        scaled.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
    };
    let gb = face.global_bounding_box();
    let bbox = [
        scale_i16(gb.x_min),
        scale_i16(gb.y_min),
        scale_i16(gb.x_max),
        scale_i16(gb.y_max),
    ];
    let ascent = scale_i16(face.ascender());
    let descent = scale_i16(face.descender());
    let cap_height = face.capital_height().map(scale_i16).unwrap_or(ascent);
    let italic_angle = face.italic_angle();
    let stem_v = if face.is_bold() { 120 } else { 80 };
    // PDF FontDescriptor Flags: Nonsymbolic (1 << 5 = 32), FixedPitch (1 << 0), Italic (1 << 6).
    let mut flags = 32u32;
    if face.is_monospaced() {
        flags |= 1;
    }
    if face.is_italic() {
        flags |= 64;
    }

    let ps_raw = face
        .names()
        .into_iter()
        .find(|n| n.name_id == name_id::POST_SCRIPT_NAME)
        .and_then(|n| n.to_string())
        .or_else(|| {
            face.names()
                .into_iter()
                .find(|n| n.name_id == name_id::FULL_NAME)
                .and_then(|n| n.to_string())
        })
        .unwrap_or_else(|| "EmbeddedFont".to_owned());
    let ps_name = sanitize_ps_name(&ps_raw);
    let tag = subset_tag(&ttf_bytes);
    let tag_str = std::str::from_utf8(&tag).unwrap_or("AAAAAA");
    let base_font = format!("{tag_str}+{ps_name}");

    Some(EmbeddedFontSubset {
        base_font,
        bbox,
        ascent,
        descent,
        cap_height,
        italic_angle,
        stem_v,
        flags,
        char_to_new_gid,
        widths_1000,
        ttf_bytes,
        tounicode_cmap,
    })
}
