//! Web CSS emission tests for Style IR v2 Slice S8 (`skewX`/`skewY`, `conic-gradient(...)`,
//! and `text-decoration-style: solid|double|dotted|dashed|wavy`) across base and sparse patches.

use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::write_store_node_css;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, Responsive, TextDecoration,
    TextDecorationStyle, Transform, Typography, Visual,
};
use nativeview_tables::StylePatchExt;

#[test]
fn base_and_hover_emit_skew_conic_gradient_and_text_decoration_style() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, text) = {
        let mut tx = store.tx();
        let card = tx.create();
        let text = tx.create();
        tx.set_children(NodeId::ROOT, &[card, text]);

        let conic = BackgroundFillRes(BackgroundFill::conic_deg(
            0.25,
            0.75,
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ],
        ));
        tx.edit::<Visual>(card).background_fill(Some(&conic));
        tx.edit::<Transform>(card).skew_x(12.0).skew_y(-6.0);

        let rules = StyleRules::new(vec![StyleRule::state(
            InteractionState::HOVER,
            RowPatch::new()
                .skew(20.0, 0.0)
                .decoration_dotted(),
        )]);
        tx.edit::<Typography>(text)
            .text_decoration(TextDecoration::UNDERLINE)
            .text_decoration_style(TextDecorationStyle::Wavy);
        tx.edit::<Responsive>(text).style_rules(Some(&rules));

        tx.commit_into(&mut changes);
        (card, text)
    };

    let mut css = String::new();
    write_store_node_css(&store, card, true, &mut css);
    assert!(
        css.contains("transform:skewX(12deg) skewY(-6deg);"),
        "expected skewX/skewY CSS, got: {css}"
    );
    assert!(
        css.contains("background:conic-gradient(from 90deg at 25% 75%,#ff0000 0%,#0000ff 100%) border-box;"),
        "expected conic-gradient CSS, got: {css}"
    );

    css.clear();
    write_store_node_css(&store, text, true, &mut css);
    assert!(css.contains("text-decoration-line:underline;"), "got: {css}");
    assert!(css.contains("text-decoration-style:wavy;"), "got: {css}");

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.html.contains("skewX(12deg) skewY(-6deg)") || ssr.style_css.contains("skewX(12deg) skewY(-6deg)"),
        "SSR HTML/CSS must contain base skew: html={} css={}",
        ssr.html,
        ssr.style_css
    );
    assert!(ssr.style_css.contains("conic-gradient(from 90deg at 25% 75%"), "SSR: {}", ssr.style_css);
    assert!(ssr.style_css.contains("text-decoration-style:wavy;"), "SSR: {}", ssr.style_css);
    assert!(ssr.style_css.contains("text-decoration-style:dotted;"), "SSR hover: {}", ssr.style_css);
    assert!(ssr.style_css.contains("skewX(20deg)"), "SSR hover: {}", ssr.style_css);
}

#[test]
fn conic_gradient_preserves_off_box_centers() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let card = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.set_children(NodeId::ROOT, &[card]);
        let conic = BackgroundFillRes(BackgroundFill::conic_deg(
            -0.25,
            1.25,
            30.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ],
        ));
        tx.edit::<Visual>(card).background_fill(Some(&conic));
        tx.commit_into(&mut changes);
        card
    };
    let mut css = String::new();
    write_store_node_css(&store, card, true, &mut css);
    assert!(
        css.contains("background:conic-gradient(from 30deg at -25% 125%,#ff0000 0%,#0000ff 100%) border-box;"),
        "expected unclamped off-box conic center, got: {css}"
    );
}
