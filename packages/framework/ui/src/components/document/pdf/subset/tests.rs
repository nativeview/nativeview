use super::*;
use std::collections::BTreeSet;

type Tables = BTreeMap<[u8; 4], Vec<u8>>;

fn fixture(short: bool) -> Tables {
    let mut head = vec![0; 54];
    head[..4].copy_from_slice(&0x10000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[50..52].copy_from_slice(&i16::from(!short).to_be_bytes());
    let mut maxp = vec![0; 32];
    maxp[..4].copy_from_slice(&0x10000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&6u16.to_be_bytes());
    let mut hhea = vec![0; 36];
    hhea[..4].copy_from_slice(&0x10000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&6u16.to_be_bytes());
    let mut hmtx = Vec::new();
    for width in [400u16, 100, 800, 600, 1000, 0] {
        hmtx.extend(width.to_be_bytes());
        hmtx.extend(0i16.to_be_bytes());
    }
    let glyph = |id: u16| {
        let mut bytes = vec![0xff, 0xff, 0, 0, 0, 0, 0, 10, 0, 10, 0, 2];
        bytes.extend(id.to_be_bytes());
        bytes.extend([0, 0]);
        bytes
    };
    let mut glyf = vec![0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 0, 0x31, 0x37, 1, 1];
    glyf.extend(glyph(2));
    glyf.extend(glyph(3));
    let mut loca = Vec::new();
    for v in [0u32, 0, 0, 18, 34, 50, 50] {
        if short {
            loca.extend(((v / 2) as u16).to_be_bytes());
        } else {
            loca.extend(v.to_be_bytes());
        }
    }
    let cmap = build_minimal_cmap(&BTreeMap::from([
        ('A', 2),
        ('Α', 2),
        ('🚀', 4),
        ('日', 4),
        ('א', 3),
        ('\u{301}', 5),
    ]));
    BTreeMap::from([
        (*b"head", head),
        (*b"maxp", maxp),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"glyf", glyf),
        (*b"cmap", cmap),
    ])
}

fn font(tables: Tables) -> Vec<u8> {
    assemble_sfnt(tables).expect("fixture")
}

#[test]
fn nested_closure_widths_surrogate_pair_and_sfnt_checksums() {
    for short in [false, true] {
        let data = font(fixture(short));
        let subset = subset_truetype(&data, &['🚀', '\u{301}']).expect("subset");
        assert_eq!(subset.widths_1000, [400, 800, 600, 1000, 0]);
        assert_eq!(subset.measure_text_width("🚀\u{301}", 10.), 10.);
        assert_eq!(measure_ttf_text_width(&data, "日א\u{301}", 10.), Some(16.));
        assert!(String::from_utf8_lossy(&subset.tounicode_cmap).contains("<0003> <D83DDE80>"));
        let bytes = subset.ttf_bytes;
        assert_eq!(sfnt_checksum(&bytes), 0xB1B0_AFBA);
        let tables = parse_sfnt_tables(&bytes).expect("tables");
        for (i, (tag, table)) in tables.iter().enumerate() {
            let at = 12 + 16 * i;
            let offset = read_be_u32(&bytes, at + 8).expect("offset") as usize;
            assert_eq!(offset % 4, 0);
            let end = offset + table.len();
            assert!(bytes[end..end.next_multiple_of(4)].iter().all(|b| *b == 0));
            let mut raw = table.to_vec();
            if tag == b"head" {
                raw[8..12].fill(0);
            }
            assert_eq!(read_be_u32(&bytes, at + 4), Some(sfnt_checksum(&raw)));
        }
        let format = read_be_i16(tables[b"head"], 50).expect("loca format");
        for gid in [2, 3] {
            let (start, _) = glyph_range(tables[b"loca"], format, gid).expect("range");
            assert_eq!(read_be_u16(tables[b"glyf"], start + 12), Some(gid - 1));
        }
        assert_eq!(read_be_u16(tables[b"hhea"], 34), Some(5));
        assert_eq!(read_be_u16(tables[b"maxp"], 4), Some(5));
    }
}

#[test]
fn aliases_and_missing_characters_keep_distinct_unicode_and_advances() {
    let data = font(fixture(true));
    let subset = subset_truetype(&data, &['A', 'Α', '🚀', '日', '雨', '雪']).expect("subset");
    let codes = subset.encode_text_cids("AΑ🚀日雨雪");
    let map = subset.cid_to_gid.as_deref().expect("explicit CID mapping");
    let glyphs: Vec<_> = codes
        .iter()
        .map(|&cid| read_be_u16(map, usize::from(cid) * 2).expect("GID"))
        .collect();
    assert_eq!(glyphs, [1, 1, 3, 3, 0, 0]);
    assert_eq!(codes.iter().collect::<BTreeSet<_>>().len(), 6);
    let cmap = String::from_utf8_lossy(&subset.tounicode_cmap);
    for (cid, unicode) in codes
        .iter()
        .zip(["0041", "0391", "D83DDE80", "65E5", "96E8", "96EA"])
    {
        assert!(cmap.contains(&format!("<{cid:04X}> <{unicode}>")));
    }
    assert_eq!(subset.measure_text_width("AΑ🚀日雨雪", 10.), 44.);
}

#[test]
fn empty_outlines_do_not_point_into_padding() {
    let subset = subset_truetype(&font(fixture(true)), &['\u{301}']).expect("subset");
    let tables = parse_sfnt_tables(&subset.ttf_bytes).expect("tables");
    assert!(tables[b"loca"].iter().all(|v| *v == 0));
}

#[test]
fn truncated_font_tables_fall_back_instead_of_fabricating_zero_metrics_or_outlines() {
    for tag in [b"loca", b"maxp", b"hmtx", b"glyf"] {
        let mut tables = fixture(false);
        tables.get_mut(tag).expect("table").pop();
        assert!(subset_truetype(&font(tables), &['🚀']).is_none(), "{tag:?}");
    }
    let data = font(fixture(true));
    for len in 0..data.len() {
        let _ = measure_ttf_text_width(&data[..len], "字", 10.);
        let _ = subset_truetype(&data[..len], &['A']);
    }
}

#[test]
fn malformed_component_records_are_not_embedded() {
    for (field, value) in [(12, 6u16), (10, 0x22), (10, 0x82), (10, 0x102), (10, 0x4a)] {
        let mut tables = fixture(true);
        tables.get_mut(b"glyf").expect("glyf")[34 + field..36 + field]
            .copy_from_slice(&value.to_be_bytes());
        assert!(
            subset_truetype(&font(tables), &['🚀']).is_none(),
            "offset {field} = {value}"
        );
    }
}

#[test]
fn cyclic_component_graph_never_survives_embedding() {
    let mut tables = fixture(true);
    tables.get_mut(b"glyf").expect("glyf")[30..32].copy_from_slice(&4u16.to_be_bytes());
    let subset = subset_truetype(&font(tables), &['🚀']).expect("salvage valid metrics");
    let tables = parse_sfnt_tables(&subset.ttf_bytes).expect("tables");
    assert!(tables[b"loca"].iter().all(|v| *v == 0));
}

#[test]
fn missing_metrics_and_unrepresentable_measurements_do_not_escape() {
    let mut tables = fixture(false);
    tables.remove(b"hmtx");
    let missing = font(tables);
    assert_eq!(measure_ttf_text_width(&missing, "AAAA", 12.), None);
    assert_eq!(
        super::super::super::wrap_text_lines_with_ttf(
            "AAAA",
            super::super::super::PdfFont::Sans,
            10.,
            8.,
            Some(&missing)
        )
        .len(),
        4
    );
    assert_eq!(
        measure_ttf_text_width(&font(fixture(false)), "日雨", f32::MAX),
        None
    );
}

#[test]
fn corrupted_simple_outline_is_rejected() {
    let mut tables = fixture(false);
    tables.get_mut(b"glyf").expect("glyf")[12..14].copy_from_slice(&0xffffu16.to_be_bytes());
    assert!(subset_truetype(&font(tables), &['A']).is_none());
}

#[test]
fn retains_hint_tables_referenced_by_glyphs() {
    let mut tables = fixture(true);
    for (tag, bytes) in [
        (*b"fpgm", vec![0xb0, 0, 0x2c, 0x2d]),
        (*b"prep", vec![0xb0, 0, 0x2b]),
        (*b"cvt ", vec![0, 1]),
    ] {
        tables.insert(tag, bytes);
    }
    let subset = subset_truetype(&font(tables.clone()), &['A']).expect("subset");
    let result = parse_sfnt_tables(&subset.ttf_bytes).expect("tables");
    for tag in [b"fpgm", b"prep", b"cvt "] {
        assert_eq!(result.get(tag).copied(), Some(tables[tag].as_slice()));
    }
}

#[test]
fn short_loca_promotes_when_alignment_pushes_offsets_past_u16() {
    // Each 18-byte glyph needs two more bytes when realigned to a 4-byte boundary.
    let mut tables = fixture(true);
    let count = 7000u16;
    let glyph = tables[b"glyf"][..18].to_owned();
    tables.insert(*b"glyf", glyph.repeat(usize::from(count)));
    tables.insert(
        *b"loca",
        (0..=count).flat_map(|i| (i * 9).to_be_bytes()).collect(),
    );
    tables.insert(*b"hmtx", [1, 0, 0, 0].repeat(usize::from(count)));
    tables.get_mut(b"maxp").expect("maxp")[4..6].copy_from_slice(&count.to_be_bytes());
    tables.get_mut(b"hhea").expect("hhea")[34..36].copy_from_slice(&count.to_be_bytes());
    let chars: Vec<_> = (1..count)
        .filter_map(|i| char::from_u32(u32::from(i) + 0x4e00))
        .collect();
    let mapping = chars.iter().copied().zip(1..count).collect();
    tables.insert(*b"cmap", build_minimal_cmap(&mapping));
    let subset = subset_truetype(&font(tables), &chars).expect("large font");
    let result = parse_sfnt_tables(&subset.ttf_bytes).expect("font");
    assert_eq!(read_be_i16(result[b"head"], 50), Some(1));
    let (_, end) = glyph_range(result[b"loca"], 1, count - 1).expect("last");
    assert!(end > usize::from(u16::MAX) * 2);
    assert_eq!(end, result[b"glyf"].len());
    assert_eq!(&result[b"glyf"][..18], glyph);
}

#[test]
fn remaps_components_after_the_256th_and_checks_out_of_range_cmap() {
    let mut tables = fixture(false);
    let glyf = tables.get_mut(b"glyf").expect("glyf");
    glyf.truncate(44);
    for _ in 0..256 {
        glyf.extend([0, 0x22, 0, 3, 0, 0]);
    }
    glyf.extend([0, 2, 0, 2, 0, 0]);
    let len = glyf.len() as u32;
    tables.insert(
        *b"loca",
        [0u32, 0, 0, 18, 34, len, len]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect(),
    );
    let sub = subset_truetype(&font(tables.clone()), &['🚀']).expect("wide composite");
    let result = parse_sfnt_tables(&sub.ttf_bytes).expect("tables");
    let (start, _) = glyph_range(result[b"loca"], 1, 3).expect("composite");
    assert_eq!(read_be_u16(result[b"glyf"], start + 12 + 256 * 6), Some(1));
    tables.insert(*b"cmap", build_minimal_cmap(&BTreeMap::from([('A', 6)])));
    assert!(subset_truetype(&font(tables), &['A']).is_none());
}

#[test]
fn invalid_offsets_cannot_overlap_or_escape_glyf() {
    for invalid in [19u32, u32::MAX] {
        let mut tables = fixture(false);
        tables.get_mut(b"loca").expect("loca")[8..12].copy_from_slice(&invalid.to_be_bytes());
        assert!(subset_truetype(&font(tables), &['A']).is_none());
    }
}

#[test]
fn absent_text_does_not_emit_empty_subsets_for_unused_roles() {
    let data = font(fixture(true));
    assert!(subset_truetype(&data, &[]).is_none());
}

#[test]
fn truncated_tail_metrics_cannot_be_substituted_with_zero() {
    let mut tables = fixture(true);
    tables.get_mut(b"hhea").expect("hhea")[34..].copy_from_slice(&2u16.to_be_bytes());
    tables.get_mut(b"hmtx").expect("metrics").truncate(16);
    let sub = subset_truetype(&font(tables.clone()), &['🚀']).expect("one shared tail advance");
    assert_eq!(sub.measure_text_width("🚀", 10.), 1.);
    tables.get_mut(b"hmtx").expect("metrics").pop();
    assert!(subset_truetype(&font(tables), &['🚀']).is_none());
}
