/// Builds a compact, spec-compliant TrueType font in memory supporting printable ASCII
/// (`U+0020..=U+007E`) and Hebrew (`U+05D0..=U+05EA`) with deterministic metrics (1000 UPM,
/// 600-unit advance for glyphs, 300-unit space).
pub(crate) fn build_minimal_test_ttf(
    family: &str,
    weight: u16,
    italic: bool,
    monospaced: bool,
) -> Vec<u8> {
    build_test_ttf(family, weight, italic, monospaced, None)
}

pub(super) fn build_test_ttf(
    family: &str, weight: u16, italic: bool, monospaced: bool, weight_bounds: Option<(u16, u16)>,
) -> Vec<u8> {
    const NUM_GLYPHS: u16 = 123;
    fn push_u16(b: &mut Vec<u8>, v: u16) {
        b.extend_from_slice(&v.to_be_bytes());
    }
    fn push_i16(b: &mut Vec<u8>, v: i16) {
        b.extend_from_slice(&v.to_be_bytes());
    }
    fn push_u32(b: &mut Vec<u8>, v: u32) {
        b.extend_from_slice(&v.to_be_bytes());
    }
    fn checksum(data: &[u8]) -> u32 {
        let mut sum = 0u32;
        for chunk in data.chunks(4) {
            let mut arr = [0u8; 4];
            arr[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(arr));
        }
        sum
    }

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[16..18].copy_from_slice(&0x000Bu16.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[36..38].copy_from_slice(&0i16.to_be_bytes());
    head[38..40].copy_from_slice(&(-200i16).to_be_bytes());
    head[40..42].copy_from_slice(&600i16.to_be_bytes());
    head[42..44].copy_from_slice(&800i16.to_be_bytes());
    let mac_style = u16::from(weight >= 600) | (u16::from(italic) << 1);
    head[44..46].copy_from_slice(&mac_style.to_be_bytes());
    head[46..48].copy_from_slice(&8u16.to_be_bytes());

    let mut hhea = Vec::with_capacity(36);
    push_u32(&mut hhea, 0x0001_0000);
    push_i16(&mut hhea, 800);
    push_i16(&mut hhea, -200);
    push_i16(&mut hhea, 0);
    push_u16(&mut hhea, 600);
    hhea.extend_from_slice(&[0u8; 22]);
    push_u16(&mut hhea, NUM_GLYPHS);

    let mut maxp = Vec::with_capacity(32);
    push_u32(&mut maxp, 0x0001_0000);
    push_u16(&mut maxp, NUM_GLYPHS);
    push_u16(&mut maxp, 4);
    push_u16(&mut maxp, 1);
    maxp.resize(32, 0);

    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[2..4].copy_from_slice(&600i16.to_be_bytes());
    os2[4..6].copy_from_slice(&weight.to_be_bytes());
    os2[6..8].copy_from_slice(&5u16.to_be_bytes());
    let fs_sel: u16 = match (weight >= 600, italic) {
        (true, true) => 0x0021,
        (true, false) => 0x0020,
        (false, true) => 0x0001,
        (false, false) => 0x0040,
    };
    os2[62..64].copy_from_slice(&fs_sel.to_be_bytes());
    os2[64..66].copy_from_slice(&0x0020u16.to_be_bytes());
    os2[66..68].copy_from_slice(&0x05EAu16.to_be_bytes());
    os2[68..70].copy_from_slice(&800i16.to_be_bytes());
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes());
    os2[74..76].copy_from_slice(&800u16.to_be_bytes());
    os2[76..78].copy_from_slice(&200u16.to_be_bytes());
    os2[86..88].copy_from_slice(&500i16.to_be_bytes());
    os2[88..90].copy_from_slice(&700i16.to_be_bytes());

    let mut hmtx = Vec::with_capacity(usize::from(NUM_GLYPHS) * 4);
    for gid in 0..NUM_GLYPHS {
        push_u16(&mut hmtx, if gid == 1 && !monospaced { 300 } else { 600 });
        push_i16(&mut hmtx, 0);
    }

    let mut fmt4 = Vec::new();
    let seg_count = 3u16;
    push_u16(&mut fmt4, 4);
    push_u16(&mut fmt4, 16 + seg_count * 8);
    push_u16(&mut fmt4, 0);
    push_u16(&mut fmt4, seg_count * 2);
    push_u16(&mut fmt4, 4);
    push_u16(&mut fmt4, 1);
    push_u16(&mut fmt4, 2);
    for end in [0x007Eu16, 0x05EAu16, 0xFFFFu16] {
        push_u16(&mut fmt4, end);
    }
    push_u16(&mut fmt4, 0);
    for start in [0x0020u16, 0x05D0u16, 0xFFFFu16] {
        push_u16(&mut fmt4, start);
    }
    for delta in [1i16 - 0x0020i16, 96i16 - 0x05D0i16, 1i16] {
        push_i16(&mut fmt4, delta);
    }
    for _ in 0..seg_count {
        push_u16(&mut fmt4, 0);
    }
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&fmt4);

    let mut glyf = Vec::new();
    push_i16(&mut glyf, 1);
    push_i16(&mut glyf, 50);
    push_i16(&mut glyf, 0);
    push_i16(&mut glyf, 550);
    push_i16(&mut glyf, 700);
    push_u16(&mut glyf, 3);
    push_u16(&mut glyf, 0);
    glyf.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    push_i16(&mut glyf, 50);
    push_i16(&mut glyf, 500);
    push_i16(&mut glyf, 0);
    push_i16(&mut glyf, -500);
    push_i16(&mut glyf, 0);
    push_i16(&mut glyf, 0);
    push_i16(&mut glyf, 700);
    push_i16(&mut glyf, 0);
    while glyf.len() % 4 != 0 {
        glyf.push(0);
    }
    let g_off = (glyf.len() / 2) as u16;
    let mut loca = Vec::with_capacity((usize::from(NUM_GLYPHS) + 1) * 2);
    push_u16(&mut loca, 0);
    for _ in 1..=NUM_GLYPHS {
        push_u16(&mut loca, g_off);
    }

    let subfam = match (weight >= 600, italic) {
        (true, true) => "Bold Italic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    };
    let entries: [(u16, &str); 4] = [(1, family), (2, subfam), (4, family), (6, family)];
    let mut name_strings = Vec::new();
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, entries.len() as u16);
    push_u16(&mut name, 6 + (entries.len() as u16) * 12);
    for (nid, s) in entries {
        let off = name_strings.len() as u16;
        for u in s.encode_utf16() {
            push_u16(&mut name_strings, u);
        }
        let len = (name_strings.len() as u16) - off;
        push_u16(&mut name, 3);
        push_u16(&mut name, 1);
        push_u16(&mut name, 0x0409);
        push_u16(&mut name, nid);
        push_u16(&mut name, len);
        push_u16(&mut name, off);
    }
    name.extend_from_slice(&name_strings);

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    if monospaced {
        post[12..16].copy_from_slice(&1u32.to_be_bytes());
    }

    let mut tables = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    if let Some((min, max)) = weight_bounds {
        let mut fvar = Vec::new();
        // OpenType 1.0 header, one 20-byte axis, zero named instances.
        for value in [1, 0, 16, 2, 1, 20, 0, 8] {
            push_u16(&mut fvar, value);
        }
        fvar.extend_from_slice(b"wght");
        for value in [min, weight, max] {
            push_u32(&mut fvar, u32::from(value) << 16);
        }
        push_u16(&mut fvar, 0);
        push_u16(&mut fvar, 256);
        tables.insert(2, (*b"fvar", fvar));
    }
    let n = tables.len() as u16;
    let mut out = Vec::new();
    push_u32(&mut out, 0x0001_0000);
    push_u16(&mut out, n);
    push_u16(&mut out, 128);
    push_u16(&mut out, 3);
    push_u16(&mut out, n * 16 - 128);

    let mut offset = 12usize + usize::from(n) * 16;
    let mut head_offset = 0usize;
    for (tag, data) in &tables {
        if tag == b"head" {
            head_offset = offset;
        }
        out.extend_from_slice(tag);
        push_u32(&mut out, checksum(data));
        push_u32(&mut out, offset as u32);
        push_u32(&mut out, data.len() as u32);
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_offset + 8..head_offset + 12].copy_from_slice(&adj.to_be_bytes());
    out
}
