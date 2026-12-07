use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    CornerCurve, Layout, Overflow, Scroll, ScrollAxes, Visual, register_core_tables,
};
use nativeview_tables::{ClipShape, ClipShapeRes};

#[test]
fn web_ssr_emits_overflow_clip_squircle_clip_path_and_fading_edge_mask() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    let card = tx.create();
    tx.edit::<Layout>(card)
        .width(Length::points(120.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(card)
        .background(Rgba::rgb(20, 30, 40))
        .border_radius(20.0)
        .corner_curve(CornerCurve::Continuous)
        .overflow_x(Overflow::Clip)
        .overflow_y(Overflow::Clip)
        .clip_path(Some(&ClipShapeRes(ClipShape::circle(0.5, 0.5, 0.5))));

    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(120.0))
        .height(Length::points(200.0));
    tx.edit::<Scroll>(scroller)
        .axes(ScrollAxes::Vertical)
        .fading_edge_length(24.0);

    tx.set_children(NodeId::ROOT, &[card, scroller]);
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    assert!(ssr.style_css.contains("overflow:clip;"), "expected overflow:clip in CSS:\n{}", ssr.style_css);
    assert!(ssr.style_css.contains("corner-shape:squircle;"), "expected corner-shape:squircle in CSS:\n{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("clip-path:circle(50% at 50% 50%);"),
        "expected clip-path:circle(...) in CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("mask-image:linear-gradient(to bottom,transparent 0,#000 24px,#000 calc(100% - 24px),transparent 100%);"),
        "expected vertical fading edge mask-image in CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("-webkit-mask-image:linear-gradient(to bottom,"),
        "expected -webkit-mask-image in CSS:\n{}",
        ssr.style_css
    );
}
