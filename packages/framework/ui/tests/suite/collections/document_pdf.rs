//! Integration tests for pure-Rust document pagination, widow/orphan line counts, chained
//! `keep_with_next` headings, repeating multi-page table headers, oversized row/callout splitting,
//! ISO 32000 / PDF 1.4 vector export (xref offsets, UTF-16BE `/Info`, `/ExtGState` alpha, empty
//! pages fallback), and interactive `PrintPreview` + Web SSR.

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    export_document_pdf, export_pdf, paginate_document, wrap_text_lines, DocumentBlock,
    DocumentSpec, PageMargins, PagePrimitive, PageSpec, PageTextAlign, PaginatedDocument,
    PaginatedPage, PdfFont, PrintPreview, ThemeProvider,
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
    let marker = b"startxref\n";
    let startxref_pos = bytes
        .windows(marker.len())
        .rposition(|w| w == marker)
        .expect("startxref");
    let after = std::str::from_utf8(&bytes[startxref_pos + marker.len()..]).expect("ascii trailer");
    let xref_off: usize = after.lines().next().unwrap().trim().parse().expect("xref offset");
    assert_eq!(&bytes[xref_off..xref_off + 5], b"xref\n");

    let xref_section = std::str::from_utf8(&bytes[xref_off..startxref_pos]).expect("ascii xref");
    let mut lines = xref_section.lines();
    assert_eq!(lines.next(), Some("xref"));
    let count_line = lines.next().expect("xref header");
    let total_objs: usize = count_line.split_whitespace().nth(1).unwrap().parse().unwrap();
    assert_eq!(total_objs, 11);
    assert_eq!(lines.next(), Some("0000000000 65535 f "));
    for obj_id in 1..total_objs {
        let entry = lines.next().expect("xref entry");
        let off: usize = entry[..10].parse().expect("10-digit offset");
        let expected_prefix = format!("{obj_id} 0 obj\n");
        assert_eq!(
            &bytes[off..off + expected_prefix.len()],
            expected_prefix.as_bytes(),
            "xref offset mismatch for object {obj_id}"
        );
    }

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
