//! `<Cards cols>` / `:::cards{cols}` CSS Grid layout, crate-tag chips, and interaction states.

use nativeview_markdown::MarkdownView;
use nativeview_tables::TestIdExt;

use crate::rich_text_support::{mount, text_node, web_ssr};

const TWO: &str = "<Cards cols={2}>\n  <Card title=\"Button (nativeview-button)\" href=\"/b\" description=\"Press.\" />\n  <Card title=\"Toggle\" href=\"/t\" />\n  <Card title=\"Slider\" />\n</Cards>\n";

fn card_rects(width: f32, src: &'static str) -> Vec<(f32, f32, f32)> {
    let (surface, backend) = mount(width, move || MarkdownView::new(src.to_owned()));
    let store = surface.store();
    (0..3)
        .filter_map(|i| store.find_by_test_id(&format!("md-card-md-0-{i}")))
        .map(|id| {
            let r = backend.layout_of(id).expect("card layout");
            (r.x, r.y, r.width)
        })
        .collect()
}

#[test]
fn cards_fill_requested_columns_and_collapse_below_768() {
    let wide = card_rects(1000.0, TWO);
    assert_eq!(wide.len(), 3);
    let [(x0, y0, w0), (x1, y1, w1), (x2, y2, _)] = [wide[0], wide[1], wide[2]];
    assert_eq!(y0, y1, "first two cards share a row: {wide:?}");
    assert!(x1 > x0 + w0, "second card sits right of the first: {wide:?}");
    assert!((w0 - w1).abs() < 0.5, "equal tracks: {wide:?}");
    assert!(y2 > y0 && (x2 - x0).abs() < 0.5, "third card wraps to row two: {wide:?}");
    assert!(w0 < 520.0, "two columns, not full width: {wide:?}");

    let narrow = card_rects(600.0, TWO);
    assert!(narrow.windows(2).all(|p| p[1].1 > p[0].1 && (p[1].0 - p[0].0).abs() < 0.5));

    let three: &'static str = "<Cards cols={3}>\n  <Card title=\"A\" />\n  <Card title=\"B\" />\n  <Card title=\"C\" />\n</Cards>\n";
    let row = card_rects(1000.0, three);
    assert!(row.iter().all(|r| r.1 == row[0].1), "three columns share one row: {row:?}");
}

#[test]
fn crate_tag_renders_as_separate_chip() {
    let (surface, _backend) = mount(1000.0, || MarkdownView::new(TWO.to_owned()));
    let store = surface.store();
    let title = text_node(store, "Button");
    let chip = text_node(store, "nativeview-button");
    assert_ne!(title, chip);
}

#[test]
fn web_ssr_emits_grid_tracks_and_press_scale() {
    let (html, css) = web_ssr(|| MarkdownView::new(TWO.to_owned()));
    assert!(html.contains("data-testid=\"md-cards-md-0\""), "{html}");
    assert!(css.contains("display:grid"), "{css}");
    assert!(css.contains("grid-template-columns:repeat(2,minmax(0,1fr))"), "{css}");
    let mobile = css.find("@media (width < 768px)").expect("mobile media rule");
    assert!(
        css[mobile..].contains("grid-template-columns:repeat(1,minmax(0,1fr))"),
        "{css}"
    );
    assert!(css.contains(":active{transform:scale(0.98);}"), "{css}");
}
