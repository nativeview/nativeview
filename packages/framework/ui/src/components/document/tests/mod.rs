use super::*;
use nativeview_abi::ColorRgba;

mod flow;
mod text;

fn single(width: f32, height: f32, primitives: Vec<PagePrimitive>) -> PaginatedDocument {
    PaginatedDocument {
        title: "🚀\n".into(),
        author: r"Author (1) \".into(),
        pages: vec![PaginatedPage {
            index: 0,
            width_pt: width,
            height_pt: height,
            primitives,
        }],
    }
}

fn image(width: f32, height: f32) -> PagePrimitive {
    PagePrimitive::Image {
        x: -10.0,
        y: 15.0,
        width,
        height,
        image: PdfImage::rgba(1, 1, [128, 72, 23, 42]),
    }
}

fn line(alpha: u8, thickness: f32) -> PagePrimitive {
    PagePrimitive::Line {
        x1: f32::NEG_INFINITY,
        y1: -7.0,
        x2: 30.0,
        y2: f32::NAN,
        color: ColorRgba::rgba(10, 20, 30, alpha),
        thickness,
    }
}

#[test]
fn positive_pdf_operands_survive_serialization_and_share_page_bounds() {
    for tiny in [0.001, f32::MIN_POSITIVE] {
        let doc = single(tiny, tiny, vec![image(tiny, 5.0), line(255, tiny)]);
        let pdf = export_pdf(&doc);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/MediaBox [0 0 72.00 72.00]"));
        assert!(!text.contains("q 0.00 ") && !text.contains("\n0.00 w "));
        assert!(!text.contains("NaN") && !text.contains("inf"));
    }
    let spec = DocumentSpec::new("", PageSpec::custom(f32::MAX, f32::MAX))
        .push(DocumentBlock::paragraph("Hi"));
    let doc = paginate_document(&spec);
    assert_eq!(
        (doc.pages[0].width_pt, doc.pages[0].height_pt),
        (14_400.0, 14_400.0)
    );
}

#[test]
fn empty_rectangles_and_disabled_borders_do_not_paint() {
    let rect = |w, sw| PagePrimitive::Rect {
        x: 0.,
        y: 0.,
        width: w,
        height: 10.,
        fill: None,
        stroke: Some((ColorRgba::BLACK, sw)),
    };
    for v in [-1., 0., f32::NAN, f32::INFINITY] {
        let bytes = export_pdf(&single(
            200.,
            120.,
            vec![rect(v, 1.), rect(5., v), image(v, 20.)],
        ));
        let s = String::from_utf8_lossy(&bytes);
        assert!(!s.contains(" re S") && !s.contains(" Do "));
    }
}

#[test]
fn compressed_page_offsets_lengths_state_and_resources_are_exact() {
    use std::io::Read as _;
    let mut doc = single(
        300.,
        200.,
        vec![
            line(64, 2.),
            image(10., 11.),
            image(12., 13.),
            line(128, 1.),
        ],
    );
    let second = PaginatedPage {
        index: 1,
        primitives: vec![line(255, 1.), image(20., 20.), line(64, 2.)],
        ..doc.pages[0].clone()
    };
    doc.pages.push(second);
    let options = PdfExportOptions::new().with_compress_streams(true);
    let bytes = export_pdf_with_options(&doc, &options);
    assert_eq!(bytes, export_pdf_with_options(&doc, &options));
    let marker = b"startxref\n";
    let at = bytes
        .windows(marker.len())
        .rposition(|w| w == marker)
        .expect("startxref");
    let offset = std::str::from_utf8(&bytes[at + marker.len()..])
        .expect("ascii")
        .lines()
        .next()
        .expect("offset")
        .parse::<usize>()
        .expect("decimal");
    let mut lines = std::str::from_utf8(&bytes[offset..at])
        .expect("xref ascii")
        .lines();
    assert_eq!(lines.next(), Some("xref"));
    let n = lines
        .next()
        .expect("header")
        .strip_prefix("0 ")
        .expect("first")
        .parse::<usize>()
        .expect("count");
    assert_eq!(lines.next(), Some("0000000000 65535 f "));
    let (mut pages, mut images, mut contents) = (0, 0, Vec::new());
    for id in 1..n {
        let line = lines.next().expect("xref line");
        assert_eq!(line.len(), 19);
        let pos = line[..10].parse::<usize>().expect("byte offset");
        let body = bytes[pos..]
            .strip_prefix(format!("{id} 0 obj\n").as_bytes())
            .expect("object");
        let end = body.iter().position(|b| *b == 10).expect("dictionary");
        let dict = std::str::from_utf8(&body[..end]).expect("ascii dictionary");
        if dict.contains("/Type /Page ") {
            pages += 1;
            assert_eq!(dict.matches("/Im1 ").count(), 1);
            assert!(dict.contains("/GS64 ") && dict.contains("/GS255 "));
            assert_eq!(dict.contains("/GS128 "), pages == 1);
        }
        if dict.contains("/Title ") {
            assert!(dict.contains("/Title <FEFFD83DDE80000A>"));
            assert!(dict.contains(r"/Author (Author \(1\) \\)"));
        }
        if let Some(stream) = body[end + 1..].strip_prefix(b"stream\n") {
            let len = dict
                .split("/Length ")
                .nth(1)
                .expect("length")
                .split_whitespace()
                .next()
                .expect("number")
                .parse::<usize>()
                .expect("length");
            assert!(stream[len..].starts_with(b"\nendstream\nendobj\n"));
            if dict.contains("/Subtype /Image") {
                images += 1;
                continue;
            }
            let mut s = String::new();
            flate2::read::ZlibDecoder::new(&stream[..len])
                .read_to_string(&mut s)
                .expect("zlib");
            for op in s.lines().filter(|l| l.contains(" cm ")) {
                assert!(op.starts_with("q ") && op.ends_with(" /Im1 Do Q"));
            }
            contents.push(s);
        }
    }
    assert_eq!((pages, images, contents.len()), (2, 2, 2));
    assert!(contents[0].contains("/GS255 gs\nq ") && !contents[1].starts_with("/GS"));
    assert_eq!(contents[0].matches(" Do Q").count(), 2);
}

#[test]
fn wide_and_tall_images_preserve_aspect_when_fitted() {
    for (w, h) in [(100, 1), (1, 100)] {
        let image = PdfImage::rgb(w, h, vec![0; 300]);
        for (wp, hp) in [(None, None), (Some(20.), None), (None, Some(f32::MAX))] {
            let doc = paginate_document(
                &DocumentSpec::new("", PageSpec::A4).push(DocumentBlock::image(
                    image.clone(),
                    wp,
                    hp,
                )),
            );
            let PagePrimitive::Image { width, height, .. } = doc.pages[0].primitives[0] else {
                unreachable!()
            };
            assert!(
                (width / height - w as f32 / h as f32).abs() < 0.0001,
                "{width}×{height}"
            );
        }
    }
}

#[test]
fn hard_wrap_keeps_combining_marks_and_joined_emoji_with_base() {
    for font in [PdfFont::Sans, PdfFont::Mono] {
        for cluster in ["a\u{301}", "ש\u{05b8}", "👩‍🚀", "🇨🇦"] {
            assert_eq!(
                wrap_text_lines(&cluster.repeat(2), font, 10., 1.),
                [cluster, cluster]
            );
        }
        assert_eq!(
            estimate_text_width("a\u{301}", font, 10.),
            estimate_text_width("a", font, 10.)
        );
    }
}

#[test]
fn oversized_table_headers_never_force_body_into_footer() {
    for header in ["H", "H\nH\nH\nH\nH"] {
        let page = PageSpec::custom(180., 72.);
        let (_, top, _, height) = page.content_rect();
        let spec = DocumentSpec::new("", page).push(DocumentBlock::Table {
            headers: vec![header.into()],
            rows: vec![vec!["B\nB\nB".into()]],
            col_weights: vec![],
            repeat_header: true,
        });
        let doc = paginate_document(&spec);
        let mut body = 0;
        for page in doc.pages {
            for op in page.primitives {
                match op {
                    PagePrimitive::Rect { y, height: h, .. } => {
                        assert!(y + h <= top + height + 0.001, "{y}+{h} > {}", top + height)
                    }
                    PagePrimitive::Text { text, .. } if text == "B" => body += 1,
                    _ => {}
                }
            }
        }
        assert_eq!(body, 3);
    }
}

#[test]
fn first_table_header_moves_with_row_that_fits_on_next_page() {
    let page = PageSpec {
        header_height_pt: 0.,
        footer_height_pt: 0.,
        ..PageSpec::custom(300., 80.).with_margins(PageMargins::uniform(0.))
    };
    let spec = DocumentSpec::new("", page)
        .push(DocumentBlock::paragraph("before"))
        .push(DocumentBlock::Table {
            headers: vec!["H".into()],
            rows: vec![vec!["a\nb\nc".into()]],
            col_weights: vec![],
            repeat_header: true,
        });
    let doc = paginate_document(&spec);
    assert_eq!(doc.pages.len(), 2);
    assert!(
        !doc.pages[0]
            .primitives
            .iter()
            .any(|op| matches!(op,PagePrimitive::Text{text,..} if text=="H"))
    );
}

#[test]
fn small_page_reserves_chrome_without_overlapping_content() {
    let page = PageSpec::custom(72., 72.);
    let (_, top, _, height) = page.content_rect();
    let doc = paginate_document(
        &DocumentSpec::new("", page)
            .with_header("head")
            .with_footer("foot")
            .push(DocumentBlock::paragraph("line")),
    );
    for prim in &doc.pages[0].primitives {
        if let PagePrimitive::Text {
            y, font_size, text, ..
        } = prim
        {
            if text == "head" {
                assert!(y + font_size <= top);
            }
            if text == "foot" {
                assert!(*y >= top + height);
            }
        }
    }
}

#[test]
fn literal_line_endings_round_trip_without_changing_text() {
    let doc = single(
        300.,
        200.,
        vec![PagePrimitive::Text {
            x: 0.,
            y: 0.,
            width: 100.,
            font: PdfFont::Sans,
            font_size: 10.,
            color: ColorRgba::BLACK,
            align: PageTextAlign::Left,
            text: "a\\(b)\r\nc\td".into(),
        }],
    );
    let pdf = export_pdf(&doc);
    assert!(String::from_utf8_lossy(&pdf).contains(r"(a\\\(b\)\r\nc\td) Tj"));
}

#[test]
fn extreme_paragraph_metrics_and_rules_fit_a_page() {
    let page = PageSpec::custom(300., 130.);
    let (_, top, _, height) = page.content_rect();
    let doc = paginate_document(
        &DocumentSpec::new("", page)
            .push(DocumentBlock::Paragraph {
                text: "A\nB".into(),
                font: PdfFont::Sans,
                font_size: f32::MAX,
                line_height: f32::MAX,
                color: ColorRgba::BLACK,
                space_after: 0.,
            })
            .push(DocumentBlock::Rule {
                thickness: f32::MAX,
                color: ColorRgba::BLACK,
                space_after: 0.,
            }),
    );
    assert_eq!(doc.pages.len(), 3);
    for page in doc.pages {
        for prim in page.primitives {
            match prim {
                PagePrimitive::Text { y, font_size, .. } => assert!(y + font_size <= top + height),
                PagePrimitive::Line { y1, thickness, .. } => {
                    assert!(y1 + thickness * 0.5 <= top + height)
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn page_text_boxes_never_cross_table_columns_or_callout_edges() {
    let page = PageSpec::custom(100., 180.);
    let (left, _, width, _) = page.content_rect();
    let spec = DocumentSpec::new("", page)
        .push(DocumentBlock::Callout {
            title: "H".into(),
            body: "B".into(),
            accent: ColorRgba::BLACK,
            background: ColorRgba::WHITE,
        })
        .push(DocumentBlock::Table {
            headers: vec![],
            rows: vec![vec!["A".into(), "B".into()]],
            col_weights: vec![1., 1.],
            repeat_header: false,
        });
    for p in paginate_document(&spec).pages {
        for pr in p.primitives {
            if let PagePrimitive::Text { x, width: w, .. } = pr {
                assert!(
                    x + w <= left + width + 0.001,
                    "text exceeds content box: {x}+{w} > {}",
                    left + width
                );
            }
        }
    }
}
