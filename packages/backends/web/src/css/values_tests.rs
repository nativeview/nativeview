//! Canonical CSS formatting of core value types (moved out of `nativeview-tables`).

use nativeview_abi::ColorRgba;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::layout_ext::{GridLine, GridSingleTrack, GridTrack, GridTrackPlacement, GridTrackUnit};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::BoxShadow;
use nativeview_tables::transform::Transform2D;
use nativeview_store::Rgba;

use super::{write_box_shadows, write_grid_tracks, write_transform_decls, Keyword, WriteCss};

fn css(v: &impl WriteCss) -> String {
    let mut s = String::new();
    v.write_css(&mut s);
    s
}

#[test]
fn cursor_keywords_roundtrip_through_core_parser() {
    for raw in 0..=12u32 {
        let kind = CursorKind::try_from_word(raw).expect("variant");
        assert_eq!(CursorKind::parse_css(kind.keyword()), Some(kind), "{kind:?}");
    }
}

#[test]
fn transform_decls_handle_identity_and_custom_origin() {
    let mut base = String::new();
    write_transform_decls(&Transform2D::IDENTITY, false, &mut base);
    assert!(base.is_empty());

    let mut patch = String::new();
    write_transform_decls(&Transform2D::IDENTITY, true, &mut patch);
    assert_eq!(patch, "transform:none;");

    let mut full = String::new();
    let tf = Transform2D::translate(12.0, -4.0).with_scale(1.05).with_rotate(15.0).with_origin(0.0, 1.0);
    write_transform_decls(&tf, false, &mut full);
    assert_eq!(full, "transform:translate(12px,-4px) scale(1.05) rotate(15deg);transform-origin:0% 100%;");
}

#[test]
fn grid_tracks_and_placements_format_canonical_css() {
    let tracks = [
        GridTrack::px(240.0),
        GridTrack::percent(25.0),
        GridTrack::minmax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(1.0)),
        GridTrack::repeat(3, GridSingleTrack::minmax_zero_fr(1.0)),
        GridTrack::auto(),
    ];
    let mut list = String::new();
    write_grid_tracks(tracks, &mut list);
    assert_eq!(list, "240px 25% minmax(0,1fr) repeat(3,minmax(0,1fr)) auto");
    assert_eq!(css(&GridTrackPlacement::span(2)), "span 2");
    assert_eq!(css(&GridTrackPlacement::range(1, 3)), "1/3");
    assert_eq!(css(&GridTrackPlacement { start: GridLine::Line(2), end: GridLine::Span(3) }), "2/span 3");
    assert_eq!(css(&GridTrackPlacement::AUTO), "auto");
}

#[test]
fn gradients_and_colors_are_canonical_and_injection_free() {
    let lin = BackgroundFill::linear(
        90.0,
        [GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)), GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255))],
    );
    assert_eq!(css(&lin), "linear-gradient(90deg,#ff0000 0%,#0000ff 100%)");
    let rad = BackgroundFill::radial(
        0.5,
        0.25,
        1.0,
        [GradientStop::new(0.0, ColorRgba::WHITE), GradientStop::new(1.0, ColorRgba::TRANSPARENT)],
    );
    assert_eq!(css(&rad), "radial-gradient(50% 50% at 50% 25%,#ffffff 0%,transparent 100%)");
    // Unsorted stops are normalized; a single stop spans the whole gradient.
    let unsorted = BackgroundFill::linear(
        f32::NAN,
        [GradientStop::new(1.0, ColorRgba::WHITE), GradientStop::new(0.0, ColorRgba::BLACK)],
    );
    assert_eq!(css(&unsorted), "linear-gradient(180deg,#000000 0%,#ffffff 100%)");
    let single = BackgroundFill::linear(0.0, [GradientStop::new(0.3, ColorRgba::rgba(1, 2, 3, 128))]);
    assert!(css(&single).ends_with(",rgba(1,2,3,0.502) 0%,rgba(1,2,3,0.502) 100%)"), "{}", css(&single));

    // Wide-gamut Display P3 and Linear sRGB HDR emit CSS Color 4 `background-color:color(...)`.
    use nativeview_tables::wide_color::WideColor;
    let p3 = BackgroundFill::wide_solid(WideColor::display_p3(1.0, 0.25, 0.0));
    let mut decl = String::new();
    super::write_background_decl(&p3, false, &mut decl);
    assert_eq!(decl, "background-color:color(display-p3 1.00000 0.25000 0.00000);");
    decl.clear();
    let hdr_alpha = BackgroundFill::wide_solid(WideColor::hdr_linear_srgb(2.0, 1.0, 0.5, 0.5));
    super::write_background_decl(&hdr_alpha, true, &mut decl);
    assert_eq!(
        decl,
        "background-image:none;background-color:color(srgb-linear 2.00000 1.00000 0.50000 / 0.5000);"
    );
}

#[test]
fn box_shadows_format_lists_and_none() {
    let mut out = String::new();
    write_box_shadows([], &mut out);
    assert_eq!(out, "none");
    out.clear();
    let drop = BoxShadow::new(0.0, 4.0, 12.0, Rgba::new(0, 0, 0, 64));
    let inner = BoxShadow::new(1.0, 0.0, 0.0, Rgba::new(255, 255, 255, 255)).spread(-2.0).inset();
    write_box_shadows([drop, inner], &mut out);
    assert_eq!(out, "0 4px 12px rgba(0,0,0,0.251), inset 1px 0 0 -2px #ffffff");
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_emits_inset_and_multiple_shadows_and_rejects_non_finite_geometry() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
    use nativeview_tables::tables::{BoxShadows, Visual};

    let drop = BoxShadow::new(0.0, 4.0, 12.0, Rgba::new(0, 0, 0, 64));
    let inner = BoxShadow::new(0.0, 1.0, 2.0, Rgba::new(255, 255, 255, 255)).inset();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Visual>(n).box_shadows(Some(&BoxShadows::new(vec![drop, inner])));
    tx.commit_into(&mut changes);
    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = format!("{}{}", ssr.style_css, ssr.html);
    assert!(
        css.contains("box-shadow:0 4px 12px rgba(0,0,0,0.251), inset 0 1px 2px #ffffff"),
        "{css}"
    );

    // Non-finite / negative-blur shadows can neither be interned nor accepted from the wire.
    let nan = BoxShadow { offset_x: f32::NAN, ..drop };
    assert!(!BoxShadows::new(vec![nan]).write_words(&mut Vec::new()));
    let negative_blur = BoxShadow { blur_radius: -1.0, ..drop };
    assert!(!BoxShadows::new(vec![negative_blur]).write_words(&mut Vec::new()));
    // The constructors sanitize instead.
    let sanitized = BoxShadow::new(f32::INFINITY, 1.0, -5.0, drop.color).spread(f32::NAN);
    assert_eq!((sanitized.offset_x, sanitized.blur_radius, sanitized.spread_radius), (0.0, 0.0, 0.0));
    assert!(BoxShadows::new(vec![sanitized]).write_words(&mut Vec::new()));
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_and_state_rules_emit_font_variation_settings_and_inherit() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, ResolvedRow, RowPatch};
    use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};
    use nativeview_tables::interaction::{InteractionState, StateStyleRule};
    use nativeview_tables::tables::{Interaction, StateRules, Typography};
    use nativeview_tables::StylePatchExt;

    let base_vars = FontVariations::from_axes([
        FontVariationAxis::new(FontAxisTag::OPSZ, 24.0).unwrap(),
        FontVariationAxis::new(FontAxisTag::WGHT, 650.0).unwrap(),
    ]);
    let hover_vars = FontVariations::from_axes([
        FontVariationAxis::new(FontAxisTag::WGHT, 800.0).unwrap(),
    ]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let n = tx.create();
    let child = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.set_children(n, &[child]);
    tx.edit::<Typography>(n).font_variations(Some(&base_vars));
    tx.with_temp_resources(|scope| {
        let hover_id = scope.intern(&hover_vars);
        let hover_rule = StateStyleRule::new(
            InteractionState::HOVER,
            RowPatch::new().font_variations_id(hover_id),
        );
        scope
            .tx()
            .edit::<Interaction>(n)
            .state_rules(Some(&StateRules::new(vec![hover_rule])));
    });
    tx.commit_into(&mut changes);

    // Inherited typography resolves ancestor `font_variations` on `child` with zero manual walk.
    let root_row = ResolvedRow::<Typography>::root(&store);
    let n_row = ResolvedRow::<Typography>::resolve(&store, n, &root_row);
    let child_row = ResolvedRow::<Typography>::resolve(&store, child, &n_row);
    let child_fv = child_row.get().font_variations();
    assert_eq!(
        store.resource::<FontVariations>(child_fv).unwrap().to_css_string(),
        "\"opsz\" 24, \"wght\" 650"
    );

    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("font-variation-settings:\"opsz\" 24, \"wght\" 650;"),
        "base CSS missing font-variation-settings: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("font-variation-settings:\"wght\" 800;"),
        "hover CSS missing font-variation-settings: {}",
        ssr.style_css
    );
}

#[test]
fn drop_shadow_emits_filter_in_base_and_hover_and_omits_transparent() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch};
    use nativeview_tables::StylePatchExt;
    use nativeview_tables::interaction::{InteractionState, StateStyleRule};
    use nativeview_tables::tables::{DropShadow, Interaction, StateRules};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let visible = tx.create();
    let transparent = tx.create();
    tx.set_children(NodeId::ROOT, &[visible, transparent]);
    tx.edit::<DropShadow>(visible)
        .offset_x(-12.0)
        .offset_y(22.0)
        .blur_radius(18.0)
        .color(Rgba::new(175, 64, 18, 41));
    let hover = StateStyleRule::new(
        InteractionState::HOVER,
        RowPatch::new().drop_shadow(0.0, 28.0, 24.0, Rgba::new(175, 64, 18, 80)),
    );
    tx.edit::<Interaction>(visible)
        .state_rules(Some(&StateRules::new(vec![hover])));
    tx.edit::<DropShadow>(transparent)
        .offset_x(4.0)
        .offset_y(8.0)
        .blur_radius(10.0)
        .color(Rgba::TRANSPARENT);
    tx.commit_into(&mut changes);

    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("filter:drop-shadow(-12px 22px 18px rgba(175,64,18,"),
        "base CSS missing filter:drop-shadow: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("filter:drop-shadow(0 28px 24px rgba(175,64,18,"),
        "hover CSS missing filter:drop-shadow: {}",
        ssr.style_css
    );
    assert_eq!(
        ssr.style_css.matches("filter:drop-shadow(").count(),
        2,
        "transparent drop shadow should not emit filter: {}",
        ssr.style_css
    );
}

#[test]
fn background_patterns_and_mask_fade_emit_expected_css() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{BackgroundPattern, PatternKind};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let dots = tx.create();
    let grid = tx.create();
    let stripes = tx.create();
    let rings = tx.create();
    let mask_only = tx.create();
    let noop = tx.create();
    tx.set_children(NodeId::ROOT, &[dots, grid, stripes, rings, mask_only, noop]);

    tx.edit::<BackgroundPattern>(dots)
        .kind(PatternKind::Dots)
        .color(Rgba::new(255, 255, 255, 51))
        .spacing(20.0)
        .stroke(1.5)
        .mask_angle_deg(180.0)
        .mask_start(0.0)
        .mask_end(0.75);

    tx.edit::<BackgroundPattern>(grid)
        .kind(PatternKind::Grid)
        .color(Rgba::new(15, 23, 42, 26))
        .spacing(24.0)
        .stroke(1.0);

    tx.edit::<BackgroundPattern>(stripes)
        .kind(PatternKind::Stripes)
        .color(Rgba::new(255, 255, 255, 38))
        .angle_deg(45.0)
        .spacing(16.0)
        .stroke(2.0);

    tx.edit::<BackgroundPattern>(rings)
        .kind(PatternKind::Rings)
        .color(Rgba::new(56, 189, 248, 51))
        .center_x(0.8)
        .center_y(0.2)
        .spacing(24.0)
        .stroke(1.0);

    tx.edit::<BackgroundPattern>(mask_only)
        .kind(PatternKind::None)
        .mask_angle_deg(90.0)
        .mask_start(0.1)
        .mask_end(0.9);

    tx.edit::<BackgroundPattern>(noop)
        .kind(PatternKind::Dots)
        .color(Rgba::TRANSPARENT)
        .spacing(20.0)
        .stroke(1.5);

    tx.commit_into(&mut changes);

    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    assert!(
        css.contains("background-image:radial-gradient(rgba(255,255,255,0.2) 1.5px,transparent 1.5px);background-size:20px 20px;"),
        "missing dots pattern: {css}"
    );
    assert!(
        css.contains("mask-image:linear-gradient(180deg,transparent 0%,#000 75%);-webkit-mask-image:linear-gradient(180deg,transparent 0%,#000 75%);"),
        "missing dots mask-image: {css}"
    );
    assert!(
        css.contains("background-image:linear-gradient(to right,rgba(15,23,42,0.102) 1px,transparent 1px),linear-gradient(to bottom,rgba(15,23,42,0.102) 1px,transparent 1px);background-size:24px 24px;"),
        "missing grid pattern: {css}"
    );
    assert!(
        css.contains("background-image:repeating-linear-gradient(45deg,rgba(255,255,255,0.149) 0,rgba(255,255,255,0.149) 2px,transparent 2px,transparent 16px);"),
        "missing stripes pattern: {css}"
    );
    assert!(
        css.contains("background-image:repeating-radial-gradient(circle at 80% 20%,transparent 0,transparent 23px,rgba(56,189,248,0.2) 23px,rgba(56,189,248,0.2) 24px);"),
        "missing rings pattern: {css}"
    );
    assert!(
        css.contains("mask-image:linear-gradient(90deg,transparent 10%,#000 90%);-webkit-mask-image:linear-gradient(90deg,transparent 10%,#000 90%);"),
        "missing mask-only linear-gradient: {css}"
    );
    assert_eq!(
        css.matches("background-image:").count(),
        4,
        "transparent/none patterns must not emit background-image: {css}"
    );
}

#[test]
fn backdrop_filter_hover_box_shadow_and_responsive_grid_span_emit_css() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch};
    use nativeview_tables::interaction::{InteractionState, StateStyleRule};
    use nativeview_tables::media::{MediaQuery, ResponsiveRule};
    use nativeview_tables::tables::{
        BackdropFilter, BoxShadow, BoxShadows, Interaction, Responsive, ResponsiveRules,
        StateRules, Visual,
    };
    use nativeview_tables::StylePatchExt;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let card = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);

    tx.edit::<BackdropFilter>(card).blur_radius(14.0).saturate(1.8);
    tx.with_temp_resources(|scope| {
        let shadow_id = scope.intern(&BoxShadows::new(vec![BoxShadow {
            offset_x: 0.0,
            offset_y: 12.0,
            blur_radius: 28.0,
            spread_radius: 0.0,
            color: Rgba::new(15, 23, 42, 32),
            inset: false,
        }]));
        let mut hover_patch = RowPatch::new().backdrop_blur(0.0);
        hover_patch.set_res_id(Visual::BOX_SHADOWS, shadow_id);
        let hover_rule = StateStyleRule::new(InteractionState::HOVER, hover_patch);
        scope
            .tx()
            .edit::<Interaction>(card)
            .state_rules(Some(&StateRules::new(vec![hover_rule])));
    });
    let media_rule = ResponsiveRule::new(
        MediaQuery::max_width(720),
        RowPatch::new().grid_column_span(12),
    );
    tx.edit::<Responsive>(card)
        .rules(Some(&ResponsiveRules::new(vec![media_rule])));
    tx.commit_into(&mut changes);

    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    assert!(
        css.contains("backdrop-filter:blur(14px) saturate(180%);-webkit-backdrop-filter:blur(14px) saturate(180%);"),
        "missing base backdrop-filter: {css}"
    );
    assert!(
        css.contains("box-shadow:0 12px 28px rgba(15,23,42,"),
        "missing hover box-shadow: {css}"
    );
    assert!(
        css.contains("backdrop-filter:none;-webkit-backdrop-filter:none;"),
        "missing hover backdrop-filter clear: {css}"
    );
    assert!(
        css.contains("grid-column:span 12;"),
        "missing responsive grid-column span 12: {css}"
    );
}




