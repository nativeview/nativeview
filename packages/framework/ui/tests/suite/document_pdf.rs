//! Integration tests for pure-Rust document pagination, widow/orphan control, repeating
//! multi-page table headers, ISO 32000 / PDF 1.4 vector export (including exact xref byte-offset
//! verification), and interactive `PrintPreview` + Web SSR.

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    export_document_pdf, export_pdf, paginate_document, wrap_text_lines, DocumentBlock,
    DocumentSpec, PageMargins, PagePrimitive, PageSpec, PdfFont, PrintPreview, ThemeProvider,
};
use nativeview_view::ReactiveSurface;

#[test]
fn pagination_enforces_widows_orphans_keep_with_next_repeating_headers_and_running_chrome() {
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

    // Verify long unspaced multi-byte UTF-8 word splits safely without panic or infinite loop.
    let long_utf8 = "🚀".repeat(80);
    let wrapped = wrap_text_lines(&long_utf8, PdfFont::Sans, 12.0, 90.0);
    assert!(wrapped.len() > 2);
    assert_eq!(wrapped.concat(), long_utf8);
}

#[test]
fn pdf_export_emits_spec_compliant_pdf_1_4_with_exact_xref_offsets_and_escaped_strings() {
    let spec = DocumentSpec::new("Invoice (2026) \\ Draft — #1", PageSpec::A4)
        .with_author("Ada Lovelace")
        .with_footer("Page {page} of {total}")
        .push(DocumentBlock::heading(1, "Invoice (2026) — Final"))
        .push(DocumentBlock::paragraph("Total: €1,250.00 (net) \\ paid."))
        .push(DocumentBlock::PageBreak)
        .push(DocumentBlock::code_block("let status = \"ok\";"));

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
    // Escaped parentheses and backslash in PDF literal strings.
    assert!(text.contains("Invoice \\(2026\\) \\\\ Draft"));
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
    // 6 shared objects + 2 pages * 2 objects + free object 0 = 11 entries.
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
}

#[test]
fn print_preview_navigates_pages_and_renders_web_ssr() {
    let spec = DocumentSpec::new("Spec Sheet", PageSpec::LETTER)
        .with_footer("Page {page} of {total}")
        .push(DocumentBlock::heading(1, "Cover Page"))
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

    let html1 = WebBackend::new().render_html(surface.store());
    assert!(html1.contains("Spec Sheet — Page 1 of 2 (100%)"));
    assert!(html1.contains("Cover Page"));
    assert!(!html1.contains("Appendix Page"));
    assert!(html1.contains("role=\"region\""));

    // Click "Next" button -> switches to Page 2 ("Appendix Page")!
    let next_btn = surface.store().find_by_test_id("pv-next").expect("pv-next button");
    let mut press_ev = EventBatchBuf::new();
    press_ev.push_press(
        SurfaceId::new(1, 0),
        next_btn,
        TimestampUs(20),
        10.0,
        10.0,
    );
    surface.dispatch_events(press_ev.as_validated());
    let _ = surface.reconcile(FrameId(2));

    let html2 = WebBackend::new().render_html(surface.store());
    assert!(html2.contains("Spec Sheet — Page 2 of 2 (100%)"));
    assert!(html2.contains("Appendix Page"));
    assert!(!html2.contains("Cover Page"));
}
