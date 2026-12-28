//! Integration tests for pure-Rust document pagination, widow/orphan line counts, chained
//! `keep_with_next` headings, repeating multi-page table headers, oversized row/callout splitting,
//! ISO 32000 / PDF 1.4 vector export (xref offsets, UTF-16BE `/Info`, `/ExtGState` alpha, empty
//! pages fallback), and interactive `PrintPreview` + Web SSR.

mod advanced;

use std::io::Read as _;

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    export_document_pdf, export_document_pdf_with_options, export_pdf, measure_ttf_text_width,
    paginate_document, wrap_text_lines, DocumentBlock, DocumentSpec,
    PageMargins, PagePrimitive, PageSpec, PageTextAlign, PaginatedDocument, PaginatedPage,
    PdfExportOptions, PdfFont, PdfFontSet, PdfImage, PrintPreview, ThemeProvider,
};
use nativeview_view::ReactiveSurface;

#[test]
fn pagination_enforces_widows_orphans_keep_with_next_splitting_and_code_indentation() {
    // Compact page height so pagination splits deterministically across multiple pages.
    let page = PageSpec::custom(400.0, 260.0)
        .with_margins(PageMargins::uniform(28.0))
        .with_widows_orphans(2, 2);

    let mut rows = Vec::new();
    for i in 1..=14 {
        rows.push(vec![format!("Item {i:02}"), format!("$ {:.2}", i as f32 * 12.5)]);
    }

    let spec = DocumentSpec::new("Quarterly Report (Q4)", page)
        .with_author("Native View")
        .with_header("Quarterly Report — Confidential")
        .with_footer("Page {page} of {total}")
        .push(DocumentBlock::heading(1, "Executive Summary"))
        .push(DocumentBlock::paragraph(
            "This paragraph spans multiple wrapped lines across our compact page so we verify deterministic wrapping, clean widow/orphan splitting, and zero clipping at the margins.",
        ))
        .push(DocumentBlock::heading(2, "Kept Heading"))
        .push(DocumentBlock::paragraph(
            "Kept body line one followed by more text so that the heading stays attached to this paragraph rather than sitting orphaned at the bottom of page 1.",
        ))
        .push(DocumentBlock::rule())
        .push(DocumentBlock::Table {
            headers: vec!["Line Item".to_owned(), "Amount".to_owned()],
            rows,
            col_weights: vec![3.0, 1.0],
            repeat_header: true,
        })
        .push(DocumentBlock::Callout {
            title: "Audit Note".to_owned(),
            body: "All vector primitives export directly to PDF 1.4 with zero native dependencies.".to_owned(),
            accent: ColorRgba::rgb(37, 99, 235),
            background: ColorRgba::rgb(239, 246, 255),
        });

    let doc = paginate_document(&spec);
    assert!(doc.pages.len() >= 3, "expected >= 3 pages, got {}", doc.pages.len());

    // Verify 2-pass running footer `{page}` and `{total}` on every single page.
    let total = doc.pages.len();
    for (idx, p) in doc.pages.iter().enumerate() {
        let expected_footer = format!("Page {} of {total}", idx + 1);
        let has_footer = p.primitives.iter().any(|prim| {
            matches!(prim, PagePrimitive::Text { text, .. } if text == &expected_footer)
        });
        assert!(has_footer, "page {} missing footer '{expected_footer}'", idx + 1);
    }

    // Verify `keep_with_next`: "Kept Heading" must share its page with its body paragraph!
    let heading_page = doc
        .pages
        .iter()
        .position(|p| {
            p.primitives.iter().any(|pr| {
                matches!(pr, PagePrimitive::Text { text, .. } if text.contains("Kept Heading"))
            })
        })
        .expect("Kept Heading page");
    let body_on_same_page = doc.pages[heading_page].primitives.iter().any(|pr| {
        matches!(pr, PagePrimitive::Text { text, .. } if text.contains("Kept body"))
    });
    assert!(body_on_same_page, "keep_with_next heading was orphaned from its following paragraph");

    // Verify repeating multi-page table header: "Line Item" appears on >= 2 pages!
    let header_pages = doc
        .pages
        .iter()
        .filter(|p| {
            p.primitives.iter().any(|pr| {
                matches!(pr, PagePrimitive::Text { text, .. } if text == "Line Item")
            })
        })
        .count();
    assert!(header_pages >= 2, "expected repeated table header on >= 2 pages, got {header_pages}");

    // Actual widow/orphan line count verification: construct a 5-line paragraph on a page that
    // fits 4 lines -> with widows=2, orphans=2 it must split 3+2 (NOT 4+1!).
    let wo_page = PageSpec {
        width_pt: 300.0,
        height_pt: 120.0,
        margins: PageMargins::uniform(20.0),
        header_height_pt: 0.0,
        footer_height_pt: 0.0,
        widows: 2,
        orphans: 2,
    };
    let wo_spec = DocumentSpec::new("WO", wo_page).push(DocumentBlock::Paragraph {
        text: "L1\nL2\nL3\nL4\nL5".to_owned(),
        font: PdfFont::Sans,
        font_size: 12.0,
        line_height: 1.5, // 18 pt/line -> content_h = 80 pt -> 4 lines fit; 5 lines split 3 + 2!
        color: ColorRgba::BLACK,
        space_after: 0.0,
    });
    let wo_doc = paginate_document(&wo_spec);
    assert_eq!(wo_doc.pages.len(), 2);
    let p0_lines = wo_doc.pages[0].primitives.len();
    let p1_lines = wo_doc.pages[1].primitives.len();
    assert_eq!((p0_lines, p1_lines), (3, 2), "widows=2 must pull 1 line from page 1 so page 2 has >= 2 lines");

    // Chained keep_with_next headings (H1 -> H2 -> P) must move together without orphaning H1!
    let chain_spec = DocumentSpec::new("Chain", page)
        .push(DocumentBlock::paragraph("Fill\nFill\nFill\nFill\nFill\nFill\nFill"))
        .push(DocumentBlock::heading(2, "Outer Section"))
        .push(DocumentBlock::heading(3, "Inner Section"))
        .push(DocumentBlock::paragraph("Attached body text."));
    let chain_doc = paginate_document(&chain_spec);
    let h1_pg = chain_doc
        .pages
        .iter()
        .position(|p| p.primitives.iter().any(|pr| matches!(pr, PagePrimitive::Text { text, .. } if text == "Outer Section")))
        .expect("Outer Section");
    assert!(
        chain_doc.pages[h1_pg].primitives.iter().any(|pr| matches!(pr, PagePrimitive::Text { text, .. } if text == "Inner Section")),
        "H1 -> H2 chain was broken across pages"
    );

    // Tall table row and tall callout split across pages cleanly without overflowing content bottom.
    let tall_text = (0..25).map(|i| format!("Tall line {i:02}")).collect::<Vec<_>>().join("\n");
    let (_, cy, _, ch) = page.content_rect();
    let max_bottom = cy + ch + 1.0;
    let tall_spec = DocumentSpec::new("Tall", page)
        .push(DocumentBlock::Table {
            headers: vec!["Col".to_owned()],
            rows: vec![vec![tall_text.clone()]],
            col_weights: vec![1.0],
            repeat_header: true,
        })
        .push(DocumentBlock::Callout {
            title: "Long Callout".to_owned(),
            body: tall_text,
            accent: ColorRgba::rgb(37, 99, 235),
            background: ColorRgba::rgb(239, 246, 255),
        });
    let tall_doc = paginate_document(&tall_spec);
    assert!(tall_doc.pages.len() >= 3, "tall row + tall callout must split across >= 3 pages");
    for pg in &tall_doc.pages {
        for pr in &pg.primitives {
            if let PagePrimitive::Rect { y, height, .. } = pr {
                assert!(y + height <= max_bottom, "rect overflowed page content box: {} > {}", y + height, max_bottom);
            }
        }
    }

    // Extreme 72x72 PageSpec keeps running footer strictly inside [0, 72 - 10] and empty doc yields 1 page.
    let tiny_page = PageSpec::custom(72.0, 72.0).with_margins(PageMargins::uniform(0.0));
    let tiny_doc = paginate_document(
        &DocumentSpec::new("Tiny", tiny_page)
            .with_header("H")
            .with_footer("F"),
    );
    assert_eq!(tiny_doc.pages.len(), 1);
    for pr in &tiny_doc.pages[0].primitives {
        if let PagePrimitive::Text { y, .. } = pr {
            assert!(*y >= 0.0 && *y <= 62.5, "running chrome went off 72x72 page: y={y}");
        }
    }

    // Mono code blocks preserve leading/internal indentation and whitespace-only lines.
    let code_lines = wrap_text_lines("fn f() {\n    let  x = 1;\n   \n}", PdfFont::Mono, 9.0, 300.0);
    assert_eq!(code_lines, vec!["fn f() {", "    let  x = 1;", "   ", "}"]);
    // Proportional whitespace-only line preserved as blank line instead of dropped.
    let prop_lines = wrap_text_lines("Hello\n   \nWorld", PdfFont::Sans, 10.0, 200.0);
    assert_eq!(prop_lines, vec!["Hello", "", "World"]);

    // Verify long unspaced multi-byte UTF-8 word splits safely without panic or infinite loop.
    let long_utf8 = "🚀".repeat(80);
    let wrapped = wrap_text_lines(&long_utf8, PdfFont::Sans, 12.0, 90.0);
    assert!(wrapped.len() > 2);
    assert_eq!(wrapped.concat(), long_utf8);
}

#[test]
fn pdf_export_emits_spec_compliant_pdf_1_4_with_exact_xref_utf16_info_alpha_and_safety() {
    let spec = DocumentSpec::new("Invoice (2026) \\ Draft — #1", PageSpec::A4)
        .with_author("Ada Lovelace")
        .with_footer("Page {page} of {total}")
        .push(DocumentBlock::heading(1, "Invoice (2026) — Final"))
        .push(DocumentBlock::paragraph("Total: €1,250.00™ (net) \\ paid."))
        .push(DocumentBlock::PageBreak)
        .push(DocumentBlock::code_block("    let status = \"ok\";"));

    let doc = paginate_document(&spec);
    assert_eq!(doc.pages.len(), 2);
    let bytes = export_pdf(&doc);
    assert_eq!(bytes, export_document_pdf(&spec));

    // Verify PDF 1.4 header, binary marker, and EOF trailer.
    assert!(bytes.starts_with(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n"));
    assert!(bytes.ends_with(b"%%EOF\n"));

    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Type /Catalog"));
    assert!(text.contains("/Type /Pages"));
    assert!(text.contains("/Count 2"));
    assert!(text.contains("/MediaBox [0 0 595.28 841.89]"));
    assert!(text.contains("/BaseFont /Helvetica-Bold"));
    assert!(text.contains("/BaseFont /Courier"));
    // Non-ASCII /Info /Title encodes as UTF-16BE hex `<FEFF...>` containing em-dash U+2014!
    assert!(text.contains("/Title <FEFF"), "non-ASCII /Title must use UTF-16BE hex: {text}");
    assert!(text.contains("2014"), "UTF-16BE /Title missing em-dash U+2014");
    // Pure ASCII /Author encodes as literal string.
    assert!(text.contains("/Author (Ada Lovelace)"));
    // Escaped content stream string + `\nendstream` EOL separation.
    assert!(text.contains("Invoice \\(2026\\) \\227 Final"));
    assert!(text.contains("\\nendstream") || text.contains("\nendstream"));
    assert!(text.contains("Page 1 of 2"));
    assert!(text.contains("Page 2 of 2"));
    assert!(!text.contains("NaN") && !text.contains("inf"));

    // Parse `startxref` from exact raw bytes and verify EVERY `xref` entry points to `<id> 0 obj\n`!
    assert_eq!(assert_valid_pdf_xref(&bytes), 11);

    // Empty PaginatedDocument (`pages: vec![]`) MUST emit valid `/Count 1`, never `/Count 0`!
    let empty_pdf = export_pdf(&PaginatedDocument {
        title: String::new(),
        author: String::new(),
        pages: Vec::new(),
    });
    let empty_text = String::from_utf8_lossy(&empty_pdf);
    assert!(empty_text.contains("/Count 1"), "empty pages must synthesize 1 blank page");

    // Extreme finite/NaN coordinates never emit `inf`/`NaN`, transparent is skipped (not black),
    // and translucent primitives emit PDF 1.4 `/ExtGState`.
    let hazard_doc = PaginatedDocument {
        title: "Hazard".to_owned(),
        author: String::new(),
        pages: vec![PaginatedPage {
            index: 0,
            width_pt: f32::MAX,
            height_pt: f32::NAN,
            primitives: vec![
                PagePrimitive::Rect {
                    x: f32::NAN,
                    y: -f32::MAX,
                    width: f32::MAX,
                    height: 10.0,
                    fill: Some(ColorRgba::TRANSPARENT),
                    stroke: Some((ColorRgba::TRANSPARENT, 1.0)),
                },
                PagePrimitive::Rect {
                    x: 10.0,
                    y: 20.0,
                    width: 40.0,
                    height: 20.0,
                    fill: Some(ColorRgba::rgba(0, 128, 255, 128)),
                    stroke: None,
                },
                PagePrimitive::Text {
                    x: 10.0,
                    y: -f32::MAX,
                    width: 100.0,
                    font: PdfFont::Sans,
                    font_size: f32::MAX,
                    color: ColorRgba::TRANSPARENT,
                    align: PageTextAlign::Right,
                    text: "Invisible".to_owned(),
                },
            ],
        }],
    };
    let hazard_pdf = String::from_utf8_lossy(&export_pdf(&hazard_doc)).into_owned();
    assert!(!hazard_pdf.contains("NaN") && !hazard_pdf.contains("inf"), "PDF leaked NaN/inf: {hazard_pdf}");
    assert!(!hazard_pdf.contains("Invisible"), "transparent text must be skipped");
    assert!(!hazard_pdf.contains("0.0000 0.0000 0.0000 rg"), "transparent fill must not draw solid black");
    assert!(hazard_pdf.contains("/ExtGState") && hazard_pdf.contains("/GS128 gs"), "translucent fill must emit ExtGState");
}

#[test]
fn print_preview_navigates_pages_keyboard_zoom_alignment_and_empty_doc_ssr() {
    let spec = DocumentSpec::new("Spec Sheet", PageSpec::LETTER)
        .with_header("Top Right Header")
        .with_footer("Page {page} of {total}")
        .push(DocumentBlock::heading(1, "Cover Page"))
        .push(DocumentBlock::code_block("let mono = 1;"))
        .push(DocumentBlock::PageBreak)
        .push(DocumentBlock::heading(1, "Appendix Page"));
    let doc = paginate_document(&spec);
    assert_eq!(doc.pages.len(), 2);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        ThemeProvider::builder()
            .children(
                PrintPreview::builder()
                    .document(doc.clone())
                    .test_id("pv")
                    .build(),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let ssr1 = WebBackend::new().render_ssr(surface.store());
    assert!(ssr1.html.contains("Spec Sheet — Page 1 of 2 (100%)"));
    assert!(ssr1.html.contains("Cover Page"));
    assert!(!ssr1.html.contains("Appendix Page"));
    assert!(ssr1.html.contains("role=\"region\""));
    assert!(ssr1.html.contains("role=\"status\""));
    assert!(ssr1.html.contains("aria-live=\"polite\""));
    assert!(ssr1.style_css.contains("monospace"), "PdfFont::Mono must emit monospace font family in CSS: {}", ssr1.style_css);
    assert!(
        ssr1.style_css.contains("text-align:right") || ssr1.style_css.contains("text-align: right"),
        "PageTextAlign::Right missing in SSR CSS: {}",
        ssr1.style_css
    );
    assert!(
        ssr1.style_css.contains("overflow:clip") || ssr1.style_css.contains("overflow: clip"),
        "sheet missing overflow:clip in SSR CSS: {}",
        ssr1.style_css
    );

    // Keyboard PageDown switches to Page 2 and `+` zooms to 125%!
    let pv_root = surface.store().find_by_test_id("pv").expect("pv root");
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: pv_root, timestamp: TimestampUs(20), key: "PageDown", code: "PageDown", flags: EventFlags::EMPTY, key_code: 0 });
    key_ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: pv_root, timestamp: TimestampUs(25), key: "+", code: "Equal", flags: EventFlags::EMPTY, key_code: 0 });
    surface.dispatch_events(key_ev.as_validated());
    let _ = surface.reconcile(FrameId(2));

    let html2 = WebBackend::new().render_html(surface.store());
    assert!(html2.contains("Spec Sheet — Page 2 of 2 (125%)"));
    assert!(html2.contains("Appendix Page"));
    assert!(!html2.contains("Cover Page"));

    // Empty title & empty pages render cleanly without leading em-dash or "Page 1 of 1".
    let empty_doc = PaginatedDocument {
        title: String::new(),
        author: String::new(),
        pages: Vec::new(),
    };
    let mut empty_surface = ReactiveSurface::new(SurfaceId::new(2, 0), move || {
        ThemeProvider::builder()
            .children(PrintPreview::builder().document(empty_doc.clone()).build())
            .build()
    });
    let _ = empty_surface.reconcile(FrameId(1));
    let empty_html = WebBackend::new().render_html(empty_surface.store());
    assert!(empty_html.contains("No pages (100%)"));
    assert!(!empty_html.contains(" — No pages"));
}

fn assert_valid_pdf_xref(bytes: &[u8]) -> usize {
    assert!(bytes.starts_with(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n") && bytes.ends_with(b"%%EOF\n"));
    let marker = b"startxref\n";
    let startxref_pos = bytes.windows(marker.len()).rposition(|w| w == marker).expect("startxref");
    let after = std::str::from_utf8(&bytes[startxref_pos + marker.len()..]).expect("ascii trailer");
    let xref_off: usize = after.lines().next().unwrap().trim().parse().expect("xref offset");
    assert_eq!(&bytes[xref_off..xref_off + 5], b"xref\n");
    let mut lines = std::str::from_utf8(&bytes[xref_off..startxref_pos]).expect("ascii xref").lines();
    assert_eq!(lines.next(), Some("xref"));
    let total_objs: usize = lines.next().expect("hdr").split_whitespace().nth(1).unwrap().parse().unwrap();
    assert_eq!(lines.next(), Some("0000000000 65535 f "));
    for obj_id in 1..total_objs {
        let off: usize = lines.next().expect("entry")[..10].parse().expect("offset");
        let expected = format!("{obj_id} 0 obj\n");
        assert_eq!(&bytes[off..off + expected.len()], expected.as_bytes(), "xref mismatch obj {obj_id}");
    }
    total_objs
}

fn extract_obj_streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let (mut out, mut pos) = (Vec::new(), 0usize);
    while let Some(rel) = bytes[pos..].windows(8).position(|w| w == b"\nstream\n") {
        let dict_start = bytes[..pos + rel].windows(2).rposition(|w| w == b"<<").unwrap_or(pos);
        let dict = String::from_utf8_lossy(&bytes[dict_start..pos + rel]).into_owned();
        let data_start = pos + rel + 8;
        let end_rel = bytes[data_start..].windows(10).position(|w| w == b"\nendstream").expect("endstream");
        let raw = &bytes[data_start..data_start + end_rel];
        let payload = if dict.contains("/FlateDecode") {
            let mut buf = Vec::new();
            ZlibDecoder::new(raw).read_to_end(&mut buf).expect("valid zlib stream");
            buf
        } else {
            raw.to_vec()
        };
        out.push((dict, payload));
        pos = data_start + end_rel + 10;
    }
    out
}

fn build_synthetic_unicode_ttf() -> Vec<u8> {
    use std::collections::BTreeMap;
    // Glyphs: 0=.notdef, 1='A', 2='e', 3=acute, 4='é' (composite 2+3), 5='日', 6='本', 7='🚀', 8=unused
    let num_glyphs: u16 = 9;
    let simple = |x_max: i16| -> Vec<u8> {
        let mut g = Vec::with_capacity(20);
        for v in [1i16, 0, 0, x_max, 700, 0, 0] { g.extend_from_slice(&v.to_be_bytes()); }
        g.extend_from_slice(&[0x01, 0, 0, 0, 0, 0]);
        g
    };
    let mut comp = Vec::with_capacity(28);
    for v in [-1i16, 0, 0, 500, 800] { comp.extend_from_slice(&v.to_be_bytes()); }
    for (fl, gid, dx, dy) in [(0x0022u16, 2u16, 0u8, 0u8), (0x0002u16, 3u16, 10u8, 20u8)] {
        comp.extend_from_slice(&fl.to_be_bytes());
        comp.extend_from_slice(&gid.to_be_bytes());
        comp.extend_from_slice(&[dx, dy]);
    }
    while comp.len() % 4 != 0 { comp.push(0); }

    let (mut glyf, mut loca) = (Vec::new(), Vec::new());
    for gid in 0..num_glyphs {
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        if gid == 4 { glyf.extend_from_slice(&comp); } else { glyf.extend_from_slice(&simple(400 + gid as i16 * 50)); }
    }
    loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[40..42].copy_from_slice(&1000i16.to_be_bytes());
    head[42..44].copy_from_slice(&900i16.to_be_bytes());
    head[50..52].copy_from_slice(&1i16.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    hhea[34..36].copy_from_slice(&num_glyphs.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&num_glyphs.to_be_bytes());

    let mut hmtx = Vec::new();
    for w in [500u16, 650, 520, 300, 520, 1000, 1000, 1100, 999] {
        hmtx.extend_from_slice(&w.to_be_bytes());
        hmtx.extend_from_slice(&0i16.to_be_bytes());
    }
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

    let groups: [(u32, u32); 6] = [(0x41, 1), (0x65, 2), (0xE9, 4), (0x65E5, 5), (0x672C, 6), (0x1F680, 7)];
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 10] { cmap.extend_from_slice(&v.to_be_bytes()); }
    cmap.extend_from_slice(&12u32.to_be_bytes());
    for v in [12u16, 0] { cmap.extend_from_slice(&v.to_be_bytes()); }
    for v in [(16 + groups.len() * 12) as u32, 0, groups.len() as u32] { cmap.extend_from_slice(&v.to_be_bytes()); }
    for (cp, g) in groups { for v in [cp, cp, g] { cmap.extend_from_slice(&v.to_be_bytes()); } }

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

fn make_minimal_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    fn push(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in kind.iter().chain(payload.iter()) {
            crc ^= u32::from(b);
            for _ in 0..8 { crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 }; }
        }
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out.extend_from_slice(&(!crc).to_be_bytes());
    }
    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push(&mut png, b"IHDR", &ihdr);
    let mut raw = Vec::new();
    for row in rgba.chunks_exact((width as usize) * 4) { raw.push(0); raw.extend_from_slice(row); }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    std::io::Write::write_all(&mut enc, &raw).unwrap();
    push(&mut png, b"IDAT", &enc.finish().unwrap());
    push(&mut png, b"IEND", &[]);
    png
}

#[test]
fn pdf_unicode_truetype_subsetting_emits_type0_cidfonttype2_tounicode_widths_and_cjk_roundtrip() {
    // 1. Synthetic multi-script TTF (ASCII + composite 'é' + CJK '日本' + emoji '🚀')
    let synth_ttf = build_synthetic_unicode_ttf();
    assert!((measure_ttf_text_width(&synth_ttf, "A日本", 10.0).unwrap() - 26.5).abs() < 0.01);

    let spec = DocumentSpec::new("日本語レポート — Édition", PageSpec::A4)
        .push(DocumentBlock::paragraph("Aé日本🚀"));
    let opts = PdfExportOptions::new().with_fonts(PdfFontSet::new().with_sans(synth_ttf.clone()));
    let pdf = export_document_pdf_with_options(&spec, &opts);
    assert_valid_pdf_xref(&pdf);

    let pdf_str = String::from_utf8_lossy(&pdf);
    assert!(pdf_str.contains("/Subtype /Type0"));
    assert!(pdf_str.contains("/Encoding /Identity-H"));
    assert!(pdf_str.contains("/Subtype /CIDFontType2"));
    assert!(pdf_str.contains("/CIDToGIDMap /Identity"));
    assert!(pdf_str.contains("/ToUnicode "));
    assert!(pdf_str.contains("/FontFile2 "));
    assert!(pdf_str.contains("/W [ 0 ["));

    // Inspect decoded streams: verify /ToUnicode maps CJK + diacritic + emoji surrogate pair
    // and /FontFile2 parses as a valid subsetted TrueType font with composite components intact!
    let streams = extract_obj_streams(&pdf);
    let tounicode = streams
        .iter()
        .find_map(|(_, data)| {
            let s = String::from_utf8_lossy(data);
            s.contains("beginbfchar").then(|| s.into_owned())
        })
        .expect("ToUnicode CMap stream");
    assert!(tounicode.contains("<0041>"), "missing 'A' in ToUnicode: {tounicode}");
    assert!(tounicode.contains("<00E9>"), "missing 'é' in ToUnicode: {tounicode}");
    assert!(tounicode.contains("<65E5>"), "missing CJK '日' in ToUnicode: {tounicode}");
    assert!(tounicode.contains("<672C>"), "missing CJK '本' in ToUnicode: {tounicode}");
    assert!(tounicode.contains("<D83DDE80>"), "missing surrogate pair '🚀' in ToUnicode: {tounicode}");

    let fontfile = streams
        .iter()
        .find_map(|(dict, data)| dict.contains("/Length1").then_some(data.as_slice()))
        .expect("FontFile2 stream");
    let parsed_sub = ttf_parser::Face::parse(fontfile, 0).expect("valid subsetted TTF");
    // Original had 9 glyphs (including unused GID 8); subset has 8 (0 + A + e + acute + é + 日 + 本 + 🚀).
    assert_eq!(parsed_sub.number_of_glyphs(), 8);
    assert!(parsed_sub.glyph_index('日').is_some());
    assert!(parsed_sub.glyph_index('é').is_some());

    // 2. Real workspace TrueType font (InterVariable.ttf) shrinks dramatically when subsetted.
    let inter_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/export-fonts/assets/InterVariable.ttf");
    if let Ok(inter_bytes) = std::fs::read(&inter_path) {
        let real_spec = DocumentSpec::new("Unicode Café", PageSpec::A4)
            .push(DocumentBlock::heading(1, "Café Crème — naïve résumé €100"))
            .push(DocumentBlock::paragraph("Ωmega • Łódź • Москва"));
        let real_opts = PdfExportOptions::new()
            .with_fonts(PdfFontSet::with_all(&inter_bytes))
            .with_compress_streams(true);
        let real_pdf = export_document_pdf_with_options(&real_spec, &real_opts);
        assert_valid_pdf_xref(&real_pdf);
        assert!(
            real_pdf.len() < inter_bytes.len() / 2,
            "subsetted PDF ({} B) should be much smaller than raw font ({} B)",
            real_pdf.len(),
            inter_bytes.len()
        );
    }
}

#[test]
fn pdf_embedded_image_xobjects_jpeg_png_rgba_smask_dedup_and_corrupt_resilience() {
    // Minimal valid JPEG SOI + SOF0 (4x2, 8-bit, 3 components RGB) + EOI
    let fake_jpeg = vec![
        0xFF, 0xD8, // SOI
        0xFF, 0xC0, 0x00, 0x11, 8, 0, 2, 0, 4, 3, // SOF0: 8-bit, h=2, w=4, 3 comps
        1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1,
        0xFF, 0xD9, // EOI
    ];
    let jpeg_img = PdfImage::jpeg(fake_jpeg.clone());
    assert_eq!(jpeg_img.dimensions(), Some((4, 2)));

    // 2x1 RGBA PNG with 50% translucent pixel -> emits /FlateDecode + /SMask
    let png_rgba = vec![255, 0, 0, 255, 0, 128, 255, 128];
    let png_img = PdfImage::png(make_minimal_png_rgba(2, 1, &png_rgba));
    assert_eq!(png_img.dimensions(), Some((2, 1)));

    // Opaque raw RGBA -> should NOT emit an extra /SMask!
    let opaque_rgba = PdfImage::rgba(1, 1, vec![10, 20, 30, 255]);

    let spec = DocumentSpec::new("Visual Report", PageSpec::A4)
        .push(DocumentBlock::image(jpeg_img.clone(), Some(120.0), None))
        .push(DocumentBlock::image(png_img, Some(80.0), Some(40.0)))
        .push(DocumentBlock::image(opaque_rgba, Some(20.0), Some(20.0)))
        .push(DocumentBlock::PageBreak)
        // Re-use identical JPEG on page 2 -> deduplicated to /Im1!
        .push(DocumentBlock::image(jpeg_img, Some(60.0), None));

    let doc = paginate_document(&spec);
    assert_eq!(doc.pages.len(), 2);
    let pdf = export_pdf(&doc);
    assert_valid_pdf_xref(&pdf);

    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/XObject <<"));
    assert!(text.contains("/Filter /DCTDecode"));
    assert!(text.contains("/Filter /FlateDecode"));
    assert!(text.contains("/SMask "));
    // JPEG deduplicated: only ONE /Filter /DCTDecode object across both pages!
    assert_eq!(text.matches("/Filter /DCTDecode").count(), 1);
    // Only ONE /SMask (for translucent PNG; opaque RGBA skipped SMask)!
    assert_eq!(text.matches("/SMask ").count(), 1);
    // Page 2 draws /Im1 Do
    assert_eq!(text.matches("/Im1 Do").count(), 2);

    // Corrupt/empty font bytes & corrupt/empty images never panic and still produce valid PDF!
    let corrupt_spec = DocumentSpec::new("Resilience", PageSpec::A4)
        .push(DocumentBlock::paragraph("Safe fallback"))
        .push(DocumentBlock::image(PdfImage::jpeg(b"not-a-jpeg".to_vec()), Some(50.0), None))
        .push(DocumentBlock::image(PdfImage::png(b"\x89PNG\r\n\x1a\ncorrupt".to_vec()), None, None))
        .push(DocumentBlock::image(PdfImage::rgba(10, 10, vec![0; 5]), None, None))
        .push(DocumentBlock::image(PdfImage::rgb(0, 0, vec![]), None, None));
    let corrupt_opts = PdfExportOptions::new().with_fonts(
        PdfFontSet::new()
            .with_sans(b"not-a-ttf".to_vec())
            .with_sans_bold(b"OTTO\x00\x01".to_vec())
            .with_mono(vec![]),
    );
    let safe_pdf = export_document_pdf_with_options(&corrupt_spec, &corrupt_opts);
    assert_valid_pdf_xref(&safe_pdf);
    let safe_text = String::from_utf8_lossy(&safe_pdf);
    assert!(safe_text.contains("/BaseFont /Helvetica"));
    assert!(!safe_text.contains("/XObject"));
}
