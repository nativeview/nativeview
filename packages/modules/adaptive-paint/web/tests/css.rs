//! CSS of adaptive colors, rendered on the server.

use nativeview_abi::ColorRgba;
use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptivePaint, SemanticTone, SystemColor, TypedStyleAdaptiveExt,
};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Visual;

const WHITE: ColorRgba = ColorRgba::rgb(255, 255, 255);
const INK: ColorRgba = ColorRgba::rgb(24, 24, 27);

fn css_of(build: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> String {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    build(&mut tx, node);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    nativeview_adaptive_paint_web::register(web.table_registry_mut());
    web.commit(&store, &changes).expect("commit");
    web.render_ssr(&store).style_css.clone()
}

fn css_of_style(style: TypedStyle) -> String {
    css_of(|tx, node| style.apply_to_tx(tx, node))
}

fn pair(light: ColorRgba, dark: ColorRgba) -> AdaptiveColor {
    AdaptiveColor::pair(light, dark)
}

#[test]
fn every_channel_names_both_colors_after_the_light_one() {
    let css = css_of_style(
        TypedStyle::new()
            .bg_adaptive(pair(WHITE, INK))
            .color_adaptive(pair(INK, WHITE))
            .border_adaptive(1.0, pair(INK, WHITE)),
    );
    // The later declaration wins; the light one stays for browsers without `light-dark()`.
    for (fixed, both) in [
        (";background:", ";background-color:light-dark("),
        (";color:#", ";color:light-dark("),
        (";border:", ";border-color:light-dark("),
    ] {
        let css = css.replace('{', ";");
        let first = css.find(fixed).unwrap_or_else(|| panic!("{fixed} {css}"));
        let second = css.find(both).unwrap_or_else(|| panic!("{both} {css}"));
        assert!(first < second && css[second + 1..].find(fixed).is_none(), "{both} wins: {css}");
    }
}

#[test]
fn a_role_uses_its_light_and_dark_fallback() {
    let role = css_of_style(TypedStyle::new().bg_adaptive(SystemColor::SurfaceElevated));
    let (light, dark) = nativeview_adaptive_paint::default_system_fallbacks(SystemColor::SurfaceElevated);
    let same = css_of_style(TypedStyle::new().bg_adaptive(pair(light, dark)));
    let declaration = |css: &str| {
        let start = css.find("background-color:light-dark(").expect("both colors");
        css[start..].split(';').next().map(str::to_owned)
    };
    assert_eq!(declaration(&role), declaration(&same));
}

#[test]
fn a_role_set_on_the_row_alone_needs_no_light_color() {
    let css = css_of(|tx, node| {
        tx.edit::<AdaptivePaint>(node).bg_system(SystemColor::Accent);
    });
    assert!(css.contains("background-color:light-dark("), "{css}");
}

#[test]
fn a_clear_dark_color_is_a_color() {
    let css = css_of(|tx, node| {
        tx.edit::<Visual>(node).background(Rgba::rgb(255, 255, 255));
        tx.edit::<AdaptivePaint>(node).dark_bg(Some(Rgba::TRANSPARENT));
    });
    assert!(css.contains("background-color:light-dark("), "{css}");
}

#[test]
fn fixed_colors_and_tones_add_nothing() {
    let fixed = css_of_style(TypedStyle::new().bg_adaptive(WHITE));
    assert!(!fixed.contains("light-dark("), "{fixed}");
    let tone = css_of(|tx, node| {
        tx.edit::<Visual>(node).background(Rgba::rgb(255, 255, 255));
        tx.edit::<AdaptivePaint>(node).bg_tone(SemanticTone::Good);
    });
    assert!(!tone.contains("light-dark("), "{tone}");
}

#[test]
fn a_restyle_to_a_fixed_color_drops_the_pair() {
    let before = TypedStyle::new().bg_adaptive(pair(WHITE, INK));
    let after = TypedStyle::new().bg(WHITE);
    let css = css_of(|tx, node| {
        before.apply_to_tx(tx, node);
        before.clear_diff_from(Some(&after), tx, node, None);
        after.apply_to_tx_with_prev(Some(&before), tx, node, None);
    });
    assert!(!css.contains("light-dark("), "{css}");
}
