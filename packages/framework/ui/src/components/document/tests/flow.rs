//! A heading that is kept with the next block never ends up alone on a page.
use super::*;

fn page() -> PageSpec {
    PageSpec::custom(300., 400.)
}

fn callout(title: &str, lines: usize) -> DocumentBlock {
    DocumentBlock::Callout {
        title: title.into(),
        body: vec!["Line"; lines].join("\n"),
        accent: ColorRgba::BLACK,
        background: ColorRgba::WHITE,
    }
}

fn paginate(blocks: Vec<DocumentBlock>) -> Vec<PaginatedPage> {
    let mut spec = DocumentSpec::new("", page());
    spec.blocks = blocks;
    paginate_document(&spec).pages
}

fn texts(page: &PaginatedPage) -> Vec<&str> {
    page.primitives
        .iter()
        .filter_map(|primitive| match primitive {
            PagePrimitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Everything stays inside the content box, and nothing overlaps the heading.
fn assert_inside(pages: &[PaginatedPage]) {
    let (_, top, _, height) = page().content_rect();
    for primitive in pages.iter().flat_map(|page| &page.primitives) {
        let end = match primitive {
            PagePrimitive::Text { y, font_size, .. } => y + font_size,
            PagePrimitive::Rect { y, height, .. } | PagePrimitive::Image { y, height, .. } => {
                y + height
            }
            PagePrimitive::Line { y1, y2, .. } => y1.max(*y2),
        };
        assert!(end <= top + height + 0.01, "{end} > {}", top + height);
    }
}

fn image(width: f32, height: f32) -> DocumentBlock {
    DocumentBlock::image(PdfImage::rgb(1, 1, [0; 3]), Some(width), Some(height))
}

fn picture(page: &PaginatedPage) -> (f32, f32, f32) {
    page.primitives
        .iter()
        .find_map(|primitive| match primitive {
            PagePrimitive::Image {
                y, width, height, ..
            } => Some((*y, *width, *height)),
            _ => None,
        })
        .expect("image")
}

#[test]
fn an_image_that_fills_the_page_shrinks_to_stay_with_its_heading() {
    let (_, top, width, height) = page().content_rect();
    for before in [vec![], vec![DocumentBlock::paragraph("Before")]] {
        let first = before.len();
        for fill in [1., 0.97, 0.9] {
            let mut blocks = before.clone();
            blocks.push(DocumentBlock::heading(1, "Figure"));
            blocks.push(image(width, height * fill));
            let pages = paginate(blocks);
            assert_eq!(pages.len(), first + 1);
            assert_eq!(texts(&pages[first]), ["Figure"]);
            let (y, w, h) = picture(&pages[first]);
            assert_eq!(y, top + 36.);
            assert!(
                (y + h - (top + height)).abs() < 0.01,
                "it uses the room that is left"
            );
            assert!(
                (w / h - width / (height * fill)).abs() < 1e-3,
                "in its own shape"
            );
            assert_inside(&pages);
        }
    }
}

#[test]
fn an_image_keeps_its_size_where_a_page_can_hold_it() {
    let (_, _, width, height) = page().content_rect();
    // Below its heading.
    let pages = paginate(vec![
        DocumentBlock::heading(1, "Figure"),
        image(width, height - 36.),
    ]);
    assert_eq!(pages.len(), 1);
    assert_eq!(picture(&pages[0]).2, height - 36.);
    // On the next page, when a heading is not what it would leave behind.
    for first in [
        DocumentBlock::paragraph("Before"),
        DocumentBlock::Heading {
            level: 1,
            text: "Not kept".into(),
            keep_with_next: false,
        },
    ] {
        let pages = paginate(vec![first, image(width, height)]);
        assert_eq!(pages.len(), 2);
        assert_eq!(picture(&pages[1]).2, height);
    }
}

#[test]
fn a_chain_of_headings_stays_with_a_block_that_fills_the_page() {
    let (_, _, width, height) = page().content_rect();
    let headings = || {
        vec![
            DocumentBlock::heading(1, "Part"),
            DocumentBlock::heading(2, "Chapter"),
        ]
    };
    let table = |rows: usize| DocumentBlock::Table {
        headers: vec![],
        rows: vec![vec![vec!["Cell"; rows].join("\n")]],
        col_weights: vec![],
        repeat_header: false,
    };
    for (name, block) in [
        ("image", image(width, height)),
        ("callout", callout("Note", 14)),
        ("table", table(18)),
        (
            "paragraph",
            DocumentBlock::paragraph(["Word"; 200].join(" ")),
        ),
    ] {
        for before in [vec![], vec![DocumentBlock::paragraph("Before")]] {
            let mut blocks = before;
            blocks.extend(headings());
            blocks.push(block.clone());
            let pages = paginate(blocks);
            let page = pages
                .iter()
                .find(|page| texts(page).contains(&"Part"))
                .expect("headings");
            assert!(texts(page).contains(&"Chapter"), "{name}");
            assert!(page.primitives.len() > 2, "{name} left its headings alone");
            assert_inside(&pages);
        }
    }
}

#[test]
fn a_callout_that_fills_the_page_splits_below_its_heading() {
    let (_, _, _, height) = page().content_rect();
    // 14 lines make a card as high as the page, but for a few points.
    let card = 20. + 14.5 + 3. + 14. * 13.5;
    assert!(card < height && card + 36. > height);
    let pages = paginate(vec![DocumentBlock::heading(1, "Head"), callout("Note", 14)]);
    assert_eq!(pages.len(), 2);
    assert_eq!(texts(&pages[0])[..3], ["Head", "Note", "Line"]);
    assert!(texts(&pages[1]).len() >= 2, "no line is left alone");
    let lines: usize = pages.iter().map(|page| texts(page).len()).sum();
    assert_eq!(lines, 16);
    assert_inside(&pages);

    // Without a heading above it, the card moves as a whole.
    let pages = paginate(vec![
        DocumentBlock::paragraph("Before"),
        DocumentBlock::paragraph("Before"),
        callout("Note", 14),
    ]);
    assert_eq!(texts(&pages[0]), ["Before"; 2]);
    assert_eq!(texts(&pages[1]).len(), 15);
}

#[test]
fn a_callout_longer_than_a_page_keeps_its_title_with_its_body() {
    let (_, _, _, height) = page().content_rect();
    // Leave room for the title, but not for a line below it.
    let used = height - 20. - 14.5 - 3. - 6.;
    let filler = image(10., used - 10.);
    let pages = paginate(vec![filler, callout("Note", 60)]);
    assert!(texts(&pages[0]).is_empty());
    assert_eq!(texts(&pages[1])[..2], ["Note", "Line"]);
    let lines: usize = pages.iter().map(|page| texts(page).len()).sum();
    assert_eq!(lines, 61);
    assert_inside(&pages);
}

#[test]
fn a_heading_is_kept_with_what_follows_a_broken_image() {
    let (_, _, _, height) = page().content_rect();
    let broken = DocumentBlock::image(PdfImage::jpeg(b"broken".to_vec()), None, None);
    let pages = paginate(vec![
        image(10., height - 60.),
        DocumentBlock::heading(3, "Head"),
        broken,
        DocumentBlock::paragraph("One\nTwo\nThree"),
    ]);
    assert_eq!(pages.len(), 2);
    assert_eq!(texts(&pages[1]), ["Head", "One", "Two", "Three"]);
}

#[test]
fn a_page_too_small_for_a_heading_and_its_image_shows_both() {
    let mut spec = DocumentSpec::new("", PageSpec::custom(72., 72.));
    spec.blocks = vec![DocumentBlock::heading(1, "H"), image(30., 30.)];
    let pages = paginate_document(&spec).pages;
    assert_eq!(pages.len(), 2);
    assert_eq!(picture(&pages[1]).2, 30.);
}
