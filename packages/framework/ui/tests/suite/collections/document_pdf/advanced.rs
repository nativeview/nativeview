//! Advanced PDF & pagination regression tests: short `loca` (`indexToLocFormat = 0`), invalid
//! `indexToLocFormat`, cyclic composite glyphs, multi-chunk `/ToUnicode` CMap (`> 100` entries),
//! 1-bit / 4-bit indexed PNG, Gray/RGB `tRNS`, Adam7 interlaced PNG, 12-bit JPEG rejection parity,
//! PNG decompression bomb rejection, CJK/fullwidth/emoji wrapping, and TTF-aware pagination.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use nativeview_ui::{
    estimate_text_width, export_document_pdf, export_document_pdf_with_options,
    export_pdf_with_options, paginate_document, paginate_document_with_fonts, wrap_text_lines,
    wrap_text_lines_with_ttf, DocumentBlock, DocumentSpec, PageSpec, PdfExportOptions, PdfFont,
    PdfFontSet, PdfImage,
};

fn make_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(payload.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn build_png(
    w: u32,
    h: u32,
    depth: u8,
    color_type: u8,
    interlace: u8,
    plte: Option<&[u8]>,
    trns: Option<&[u8]>,
    raw_scanlines: &[u8],
) -> Vec<u8> {
    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[depth, color_type, 0, 0, interlace]);
    make_png_chunk(&mut png, b"IHDR", &ihdr);
    if let Some(p) = plte {
        make_png_chunk(&mut png, b"PLTE", p);
    }
    if let Some(t) = trns {
        make_png_chunk(&mut png, b"tRNS", t);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw_scanlines).unwrap();
    make_png_chunk(&mut png, b"IDAT", &enc.finish().unwrap());
    make_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn extract_streams(pdf: &[u8]) -> Vec<(String, Vec<u8>)> {
    let (mut out, mut pos) = (Vec::new(), 0usize);
    while let Some(rel) = pdf[pos..].windows(8).position(|w| w == b"\nstream\n") {
        let dict_start = pdf[..pos + rel].windows(2).rposition(|w| w == b"<<").unwrap_or(pos);
        let dict = String::from_utf8_lossy(&pdf[dict_start..pos + rel]).into_owned();
        let data_start = pos + rel + 8;
        let end_rel = pdf[data_start..].windows(10).position(|w| w == b"\nendstream").unwrap();
        let raw = &pdf[data_start..data_start + end_rel];
        let payload = if dict.contains("/FlateDecode") {
            let mut buf = Vec::new();
            ZlibDecoder::new(raw).read_to_end(&mut buf).unwrap();
            buf
        } else {
            raw.to_vec()
        };
        out.push((dict, payload));
        pos = data_start + end_rel + 10;
    }
    out
}

/// Builds a configurable TrueType font for edge-case testing (short `loca`, invalid `loca`
/// format, cyclic composite glyphs, or `n_chars` distinct mapped codepoints).
fn build_edge_ttf(index_to_loc_format: i16, cyclic_composite: bool, n_chars: u16) -> Vec<u8> {
    let num_glyphs = n_chars.max(3) + 1;
    let simple = |x_max: i16| -> Vec<u8> {
        let mut g = Vec::with_capacity(20);
        for v in [1i16, 0, 0, x_max, 700, 0, 0] { g.extend_from_slice(&v.to_be_bytes()); }
        g.extend_from_slice(&[0x01, 0, 0, 0, 0, 0]);
        g
    };
    let comp_to = |target_gid: u16| -> Vec<u8> {
        let mut c = Vec::with_capacity(20);
        for v in [-1i16, 0, 0, 500, 700] { c.extend_from_slice(&v.to_be_bytes()); }
        c.extend_from_slice(&0x0002u16.to_be_bytes()); // ARGS_ARE_XY_VALUES
        c.extend_from_slice(&target_gid.to_be_bytes());
        c.extend_from_slice(&[0u8, 0, 0, 0]);
        c
    };

    let (mut glyf, mut loca) = (Vec::new(), Vec::new());
    let push_loca = |loca: &mut Vec<u8>, off: usize| {
        if index_to_loc_format == 0 {
            loca.extend_from_slice(&((off / 2) as u16).to_be_bytes());
        } else {
            loca.extend_from_slice(&(off as u32).to_be_bytes());
        }
    };
    for gid in 0..num_glyphs {
        push_loca(&mut loca, glyf.len());
        if cyclic_composite && gid == 1 {
            glyf.extend_from_slice(&comp_to(2));
        } else if cyclic_composite && gid == 2 {
            glyf.extend_from_slice(&comp_to(1));
        } else {
            glyf.extend_from_slice(&simple(500));
        }
    }
    push_loca(&mut loca, glyf.len());

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[40..42].copy_from_slice(&1000i16.to_be_bytes());
    head[42..44].copy_from_slice(&900i16.to_be_bytes());
    head[50..52].copy_from_slice(&index_to_loc_format.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    hhea[34..36].copy_from_slice(&num_glyphs.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&num_glyphs.to_be_bytes());

    let mut hmtx = Vec::new();
    for g in 0..num_glyphs {
        let adv: u16 = if g == 0 { 500 } else { 900 };
        hmtx.extend_from_slice(&adv.to_be_bytes());
        hmtx.extend_from_slice(&0i16.to_be_bytes());
    }
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

    // Map codepoints 0x0100 .. 0x0100 + n_chars to GIDs 1..=n_chars in one Format 12 group.
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 10] { cmap.extend_from_slice(&v.to_be_bytes()); }
    cmap.extend_from_slice(&12u32.to_be_bytes());
    for v in [12u16, 0] { cmap.extend_from_slice(&v.to_be_bytes()); }
    for v in [28u32, 0, 1] { cmap.extend_from_slice(&v.to_be_bytes()); }
    for v in [0x0100u32, 0x0100 + u32::from(n_chars) - 1, 1] {
        cmap.extend_from_slice(&v.to_be_bytes());
    }

    let tables = BTreeMap::from([
        (*b"cmap", cmap), (*b"glyf", glyf), (*b"head", head), (*b"hhea", hhea),
        (*b"hmtx", hmtx), (*b"loca", loca), (*b"maxp", maxp), (*b"post", post),
    ]);
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    for v in [tables.len() as u16, 128, 3, 0] { out.extend_from_slice(&v.to_be_bytes()); }
    let mut off = 12 + tables.len() * 16;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        for v in [0u32, off as u32, data.len() as u32] { out.extend_from_slice(&v.to_be_bytes()); }
        off += (data.len() + 3) & !3;
    }
    for data in tables.values() {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 { out.push(0); }
    }
    out
}

#[test]
fn pdf_subset_handles_short_loca_cyclic_composites_multichunk_cmap_and_bad_loca_format() {
    // 1. Short loca (indexToLocFormat = 0) with 125 distinct characters -> 2 beginbfchar chunks (100 + 25).
    let ttf_short = build_edge_ttf(0, false, 125);
    let sample: String = (0..125u32).filter_map(|i| char::from_u32(0x0100 + i)).collect();
    let spec = DocumentSpec::new("Short Loca + >100 CMap", PageSpec::A4)
        .push(DocumentBlock::paragraph(sample));
    let opts = PdfExportOptions::new().with_fonts(PdfFontSet::new().with_sans(ttf_short));
    let pdf = export_document_pdf_with_options(&spec, &opts);
    let streams = extract_streams(&pdf);
    let cmap = streams
        .iter()
        .find_map(|(_, d)| {
            let s = String::from_utf8_lossy(d);
            s.contains("beginbfchar").then(|| s.into_owned())
        })
        .expect("ToUnicode CMap");
    assert_eq!(cmap.matches("beginbfchar").count(), 2, "125 glyphs must split into 100 + 25 bfchar blocks");
    assert!(cmap.contains("100 beginbfchar") && cmap.contains("25 beginbfchar"));

    // 2. Cyclic composite glyph (GID 1 -> GID 2 -> GID 1) terminates cleanly without infinite loop.
    let ttf_cyclic = build_edge_ttf(1, true, 4);
    let cyc_doc = paginate_document(&DocumentSpec::new("Cycle", PageSpec::A4).push(DocumentBlock::paragraph("\u{0100}")));
    let cyc_pdf = export_pdf_with_options(
        &cyc_doc,
        &PdfExportOptions::new().with_fonts(PdfFontSet::new().with_sans(ttf_cyclic)),
    );
    assert!(String::from_utf8_lossy(&cyc_pdf).contains("/Subtype /Type0"));

    // 3. Invalid indexToLocFormat = 2 falls back cleanly to Standard 14 font.
    let ttf_bad_loca = build_edge_ttf(2, false, 4);
    let fallback_pdf = export_document_pdf_with_options(
        &DocumentSpec::new("BadLoca", PageSpec::A4).push(DocumentBlock::paragraph("Fallback")),
        &PdfExportOptions::new().with_fonts(PdfFontSet::new().with_sans(ttf_bad_loca)),
    );
    let txt = String::from_utf8_lossy(&fallback_pdf);
    assert!(txt.contains("/BaseFont /Helvetica") && !txt.contains("/Subtype /Type0"));
}

#[test]
fn pdf_png_supports_1bit_4bit_plte_trns_adam7_rejects_12bit_jpeg_and_zlib_bombs() {
    // 1-bit Grayscale 2x1 (black, white) + Gray tRNS color-key 0 -> transparent first pixel
    let png_1bit = build_png(2, 1, 1, 0, 0, None, Some(&[0, 0]), &[0, 0b0100_0000]);
    let img_1bit = PdfImage::png(png_1bit);
    assert_eq!(img_1bit.dimensions(), Some((2, 1)));

    // 4-bit Indexed 2x1 with 2-entry PLTE + tRNS alpha
    let plte = [255, 0, 0, 0, 0, 255];
    let png_4bit = build_png(2, 1, 4, 3, 0, Some(&plte), Some(&[255, 64]), &[0, 0x01]);
    let img_4bit = PdfImage::png(png_4bit);
    assert_eq!(img_4bit.dimensions(), Some((2, 1)));

    // 8-bit RGB 2x1 with 6-byte RGB tRNS color-key (first pixel 10,20,30 -> alpha 0)
    let png_rgb_trns = build_png(2, 1, 8, 2, 0, None, Some(&[0, 10, 0, 20, 0, 30]), &[0, 10, 20, 30, 1, 2, 3]);
    let img_rgb_trns = PdfImage::png(png_rgb_trns);
    assert_eq!(img_rgb_trns.dimensions(), Some((2, 1)));

    // Adam7 interlaced 2x2 RGB PNG:
    // Pass 1 (x0=0,y0=0,sx=8,sy=8 -> 1x1), Pass 6 (x0=1,y0=0,sx=2,sy=2 -> 1x1), Pass 7 (x0=0,y0=1,sx=1,sy=2 -> 2x1)
    let adam7_raw = [
        0, 255, 0, 0, // pass 1: (0,0) red
        0, 0, 255, 0, // pass 6: (1,0) green
        0, 0, 0, 255, 255, 255, 0, // pass 7: (0,1) blue, (1,1) yellow
    ];
    let img_adam7 = PdfImage::png(build_png(2, 2, 8, 2, 1, None, None, &adam7_raw));
    assert_eq!(img_adam7.dimensions(), Some((2, 2)));

    // Non-8-bit (12-bit) JPEG rejected identically by dimensions() and export_pdf()!
    let jpeg_12bit = PdfImage::jpeg(vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 12, 0, 2, 0, 4, 3,
        1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9,
    ]);
    assert_eq!(jpeg_12bit.dimensions(), None);

    // Zlib decompression bomb (claims 1x1 RGB = 4 bytes inflated, actually inflates to 4096 bytes)
    let bomb_png = PdfImage::png(build_png(1, 1, 8, 2, 0, None, None, &vec![0u8; 4096]));
    assert_eq!(bomb_png.dimensions(), None, "zlib bomb PNG must fail dimensions() identically to encode_png");

    // Valid IHDR + corrupt IDAT payload must ALSO return None from dimensions()!
    let mut corrupt_idat = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    make_png_chunk(&mut corrupt_idat, b"IHDR", &ihdr);
    make_png_chunk(&mut corrupt_idat, b"IDAT", b"not-valid-zlib");
    make_png_chunk(&mut corrupt_idat, b"IEND", &[]);
    assert_eq!(PdfImage::png(corrupt_idat).dimensions(), None, "corrupt IDAT must fail dimensions() parity");

    let spec = DocumentSpec::new("PNG Formats", PageSpec::A4)
        .push(DocumentBlock::image(img_1bit, Some(40.0), None))
        .push(DocumentBlock::image(img_4bit, Some(40.0), None))
        .push(DocumentBlock::image(img_rgb_trns, Some(40.0), None))
        .push(DocumentBlock::image(img_adam7, Some(40.0), None))
        .push(DocumentBlock::image(jpeg_12bit, Some(40.0), None))
        .push(DocumentBlock::image(bomb_png, Some(40.0), None));
    let pdf = export_document_pdf(&spec);
    let txt = String::from_utf8_lossy(&pdf);
    // 4 valid PNGs embedded, 3 with SMask (1-bit gray tRNS, 4-bit PLTE tRNS, RGB tRNS), Adam7 without SMask;
    // 12-bit JPEG and bomb PNG skipped cleanly!
    assert_eq!(txt.matches("/Subtype /Image").count(), 7); // 4 images + 3 SMasks
    assert_eq!(txt.matches("/SMask ").count(), 3);
    assert!(!txt.contains("/DCTDecode"));

    // Verify Adam7 decoded pixels exactly: (0,0)=R, (1,0)=G, (0,1)=B, (1,1)=Y!
    let streams = extract_streams(&pdf);
    assert!(
        streams.iter().any(|(_, data)| data.as_slice() == [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]),
        "Adam7 RGB pixel scatter mismatch"
    );
}

#[test]
fn cjk_and_ttf_wrapping_respect_wide_widths_and_embedded_font_metrics() {
    // 10 CJK characters at 10pt = ~100pt wide -> inside 50pt width must wrap into >= 2 lines!
    let cjk = "日本語印刷テスト文書";
    assert!(estimate_text_width(cjk, PdfFont::Sans, 10.0) >= 99.0);
    let wrapped = wrap_text_lines(cjk, PdfFont::Sans, 10.0, 50.0);
    assert_eq!(wrapped.len(), 2, "10 CJK chars at 10pt in 50pt box must wrap to 2 lines: {wrapped:?}");

    // Embedded TTF with wide 900-unit glyphs (0.9em at 10pt = 9pt each) wraps 10 chars in 50pt -> 2 lines.
    let wide_ttf = build_edge_ttf(1, false, 10);
    let ten_chars: String = (0..10u32).filter_map(|i| char::from_u32(0x0100 + i)).collect();
    let ttf_wrapped = wrap_text_lines_with_ttf(&ten_chars, PdfFont::Sans, 10.0, 50.0, Some(&wide_ttf));
    assert_eq!(ttf_wrapped.len(), 2);

    let spec = DocumentSpec::new("TTF Paginate", PageSpec::custom(150.0, 200.0))
        .push(DocumentBlock::paragraph(ten_chars));
    let doc_ttf = paginate_document_with_fonts(&spec, &PdfFontSet::new().with_sans(wide_ttf));
    let text_lines = doc_ttf.pages[0]
        .primitives
        .iter()
        .filter(|p| matches!(p, nativeview_ui::PagePrimitive::Text { .. }))
        .count();
    assert!(text_lines >= 2, "paginate_document_with_fonts must wrap using embedded TTF glyph widths");
}
