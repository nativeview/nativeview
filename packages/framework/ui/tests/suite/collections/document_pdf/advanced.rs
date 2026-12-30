//! Advanced PDF & pagination regression tests: short `loca` (`indexToLocFormat = 0`), invalid
//! `indexToLocFormat`, cyclic composite glyphs, multi-chunk `/ToUnicode` CMap (`> 100` entries),
//! 1-bit / 4-bit indexed PNG, Gray/RGB `tRNS`, Adam7 interlaced PNG, 12-bit JPEG rejection parity,
//! PNG decompression bomb rejection, CJK/fullwidth/emoji wrapping, and TTF-aware pagination.

use std::collections::BTreeMap;

use nativeview_ui::{
    estimate_text_width, export_document_pdf, export_document_pdf_with_options,
    export_pdf_with_options, paginate_document, paginate_document_with_fonts, wrap_text_lines,
    wrap_text_lines_with_ttf, DocumentBlock, DocumentSpec, PageSpec, PdfExportOptions, PdfFont,
    PdfFontSet, PdfImage,
};

use super::support::{assemble_sfnt, extract_streams, push_png_chunk, Png};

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
    assemble_sfnt(&tables)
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
    let png_1bit = Png { size: (2, 1), depth: 1, transparency: Some(&[0, 0]), scanlines: &[0, 0b0100_0000], ..Png::default() };
    let img_1bit = PdfImage::png(png_1bit.build());
    assert_eq!(img_1bit.dimensions(), Some((2, 1)));

    // 4-bit Indexed 2x1 with 2-entry PLTE + tRNS alpha
    let plte = [255, 0, 0, 0, 0, 255];
    let png_4bit = Png {
        size: (2, 1),
        depth: 4,
        color_type: 3,
        palette: Some(&plte),
        transparency: Some(&[255, 64]),
        scanlines: &[0, 0x01],
        ..Png::default()
    };
    let img_4bit = PdfImage::png(png_4bit.build());
    assert_eq!(img_4bit.dimensions(), Some((2, 1)));

    // 8-bit RGB 2x1 with 6-byte RGB tRNS color-key (first pixel 10,20,30 -> alpha 0)
    let png_rgb_trns = Png {
        size: (2, 1),
        depth: 8,
        color_type: 2,
        transparency: Some(&[0, 10, 0, 20, 0, 30]),
        scanlines: &[0, 10, 20, 30, 1, 2, 3],
        ..Png::default()
    };
    let img_rgb_trns = PdfImage::png(png_rgb_trns.build());
    assert_eq!(img_rgb_trns.dimensions(), Some((2, 1)));

    // Adam7 interlaced 2x2 RGB PNG:
    // Pass 1 (x0=0,y0=0,sx=8,sy=8 -> 1x1), Pass 6 (x0=1,y0=0,sx=2,sy=2 -> 1x1), Pass 7 (x0=0,y0=1,sx=1,sy=2 -> 2x1)
    let adam7_raw = [
        0, 255, 0, 0, // pass 1: (0,0) red
        0, 0, 255, 0, // pass 6: (1,0) green
        0, 0, 0, 255, 255, 255, 0, // pass 7: (0,1) blue, (1,1) yellow
    ];
    let img_adam7 = PdfImage::png(
        Png { size: (2, 2), depth: 8, color_type: 2, interlaced: true, scanlines: &adam7_raw, ..Png::default() }.build(),
    );
    assert_eq!(img_adam7.dimensions(), Some((2, 2)));

    // Non-8-bit (12-bit) JPEG rejected identically by dimensions() and export_pdf()!
    let jpeg_12bit = PdfImage::jpeg(vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 12, 0, 2, 0, 4, 3,
        1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9,
    ]);
    assert_eq!(jpeg_12bit.dimensions(), None);

    // Zlib decompression bomb (claims 1x1 RGB = 4 bytes inflated, actually inflates to 4096 bytes)
    let bomb_png = PdfImage::png(
        Png { size: (1, 1), depth: 8, color_type: 2, scanlines: &[0; 4096], ..Png::default() }.build(),
    );
    assert_eq!(bomb_png.dimensions(), None, "zlib bomb PNG must fail dimensions() identically to encode_png");

    // Valid IHDR + corrupt IDAT payload must ALSO return None from dimensions()!
    let mut corrupt_idat = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_png_chunk(&mut corrupt_idat, b"IHDR", &ihdr);
    push_png_chunk(&mut corrupt_idat, b"IDAT", b"not-valid-zlib");
    push_png_chunk(&mut corrupt_idat, b"IEND", &[]);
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

#[test]
fn opentype_cff_and_collections_wrap_and_print_in_the_same_font() {
    let ttf = build_edge_ttf(1, false, 10);
    let mut cff = ttf.clone();
    cff[..4].copy_from_slice(b"OTTO");
    let collection = [b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10", ttf.as_slice()].concat();
    let spec = DocumentSpec::new("Fallback", PageSpec::A4)
        .push(DocumentBlock::heading(1, "THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG AND RUNS AWAY"))
        .push(DocumentBlock::paragraph("THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG. ".repeat(12)))
        .push(DocumentBlock::code_block("let answer = 42; ".repeat(12)));
    let built_in = export_document_pdf(&spec);
    for (kind, font) in [("OpenType/CFF", cff), ("collection", collection)] {
        let options = PdfExportOptions::new().with_fonts(PdfFontSet::with_all(&font));
        assert_eq!(export_document_pdf_with_options(&spec, &options), built_in, "{kind}");
    }
}
