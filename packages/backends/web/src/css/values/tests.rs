//! Canonical CSS formatting of core value types (moved out of `nativeview-tables`).

use nativeview_abi::ColorRgba;
use nativeview_tables::interaction::CursorKind;
use nativeview_store::{FlatResource, Length, ValidatedWords};
use nativeview_tables::layout_ext::{
    GridLine, GridSingleTrack, GridTrack, GridTrackPlacement, GridTrackUnit,
};
use nativeview_tables::tables::{GridAutoFlow, GridTracks};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{BackgroundFillView, BoxShadow};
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

    // Stage perspective wrapper (no transform ops) emits CSS `perspective:` + `perspective-origin:`.
    let mut stage = String::new();
    let stage_tf = Transform2D::perspective(1000.0).with_perspective_origin(0.25, 0.75);
    write_transform_decls(&stage_tf, false, &mut stage);
    assert_eq!(stage, "perspective:1000px;perspective-origin:25% 75%;");

    // Self 3D transform with perspective emits `transform:perspective(...) translate3d(...) rotateX(...) rotateY(...)`
    // and never duplicates the `perspective:` property.
    let mut card = String::new();
    let card_tf = Transform2D::perspective(800.0)
        .with_translate_z(20.0)
        .with_rotate_x(12.0)
        .with_rotate_y(180.0)
        .preserve_3d()
        .backface_hidden();
    write_transform_decls(&card_tf, false, &mut card);
    assert_eq!(
        card,
        "transform:perspective(800px) translate3d(0,0,20px) rotateX(12deg) rotateY(180deg);transform-style:preserve-3d;backface-visibility:hidden;"
    );

    // Sparse hover patch touching only `rotate_y` does not clobber `transform-style:preserve-3d`.
    use nativeview_store::{FlatResource, RowPatch, RowPatchView};
    use nativeview_tables::StylePatchExt as _;
    let patch_buf = RowPatch::new().rotate_y(180.0);
    let mut words = Vec::new();
    assert!(patch_buf.write_words(&mut words));
    let view = RowPatchView::from_words(&words).expect("valid patch");
    let mut patch_css = String::new();
    crate::css::patch::write_row_patch_view_decls(view, None, &mut patch_css);
    assert_eq!(patch_css, "transform:rotateY(180deg);");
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
    let dynamic = [
        GridTrack::repeat_auto_fill([GridSingleTrack::MinMax(
            GridTrackUnit::Min(Length::points(240.0), Length::percent(100.0)),
            GridTrackUnit::Fr(1.0),
        )]),
        GridTrack::repeat_auto_fit([
            GridSingleTrack::px(100.0),
            GridSingleTrack::fit_content_px(200.0),
        ]),
        GridTrack::min_content(),
        GridTrack::max_content(),
    ];
    let mut dyn_css = String::new();
    write_grid_tracks(dynamic, &mut dyn_css);
    assert_eq!(
        dyn_css,
        "repeat(auto-fill,minmax(min(240px,100%),1fr)) repeat(auto-fit,100px fit-content(200px)) min-content max-content"
    );
    let mut subgrid_words = Vec::new();
    assert!(GridTracks::subgrid().write_words(&mut subgrid_words));
    let subgrid_view = GridTracks::view(ValidatedWords::try_new(&subgrid_words).unwrap());
    assert_eq!(css(&subgrid_view), "subgrid");
    assert_eq!(GridAutoFlow::RowDense.keyword(), "row dense");
    assert_eq!(GridAutoFlow::ColumnDense.keyword(), "column dense");
    assert_eq!(css(&GridTrackPlacement::span(2)), "span 2");
    assert_eq!(css(&GridTrackPlacement::range(1, 3)), "1/3");
    assert_eq!(css(&GridTrackPlacement { start: GridLine::Line(2), end: GridLine::Span(3) }), "2/span 3");
    assert_eq!(css(&GridTrackPlacement::AUTO), "auto");
}

#[test]
fn compact_length_viewport_intrinsic_and_calc_table_emit_canonical_css() {
    use nativeview_tables::tables::{calc_field, CalcExpr, CalcOp, CalcTable};
    let mut ct = CalcTable::new();
    ct.set(
        calc_field::WIDTH,
        CalcExpr::new([CalcOp::Pct(100.0), CalcOp::Px(24.0), CalcOp::Sub]),
    );
    ct.set(
        calc_field::HEIGHT,
        CalcExpr::new([
            CalcOp::Px(12.0),
            CalcOp::Vw(4.0),
            CalcOp::Px(32.0),
            CalcOp::Clamp,
        ]),
    );
    ct.set(
        calc_field::PADDING_TOP,
        CalcExpr::new([CalcOp::SafeTop, CalcOp::Px(8.0), CalcOp::Add]),
    );
    let mut words = Vec::new();
    assert!(ct.write_words(&mut words));
    let view = CalcTable::view(ValidatedWords::try_new(&words).unwrap());

    let fmt = |l: Length| {
        let mut s = String::new();
        crate::css::write_compact_length_with_calc(l, crate::css::CalcTables::single(Some(view)), &mut s);
        s
    };
    assert_eq!(fmt(Length::vw(100.0)), "100vw");
    assert_eq!(fmt(Length::vh(100.0)), "100vh");
    assert_eq!(fmt(Length::dvh(50.0)), "50dvh");
    assert_eq!(fmt(Length::svh(100.0)), "100svh");
    assert_eq!(fmt(Length::lvh(100.0)), "100lvh");
    assert_eq!(fmt(Length::vmin(25.0)), "25vmin");
    assert_eq!(fmt(Length::vmax(75.0)), "75vmax");
    assert_eq!(fmt(Length::MIN_CONTENT), "min-content");
    assert_eq!(fmt(Length::MAX_CONTENT), "max-content");
    assert_eq!(fmt(Length::FIT_CONTENT), "fit-content");
    assert_eq!(fmt(Length::fit_content(240.0)), "fit-content(240px)");
    assert_eq!(fmt(Length::calc(calc_field::WIDTH)), "calc(100% - 24px)");
    assert_eq!(fmt(Length::calc(calc_field::HEIGHT)), "clamp(12px,4vw,32px)");
    assert_eq!(
        fmt(Length::calc(calc_field::PADDING_TOP)),
        "calc(env(safe-area-inset-top,0px) + 8px)"
    );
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
    let p3 = BackgroundFillView::WideSolid(WideColor::display_p3(1.0, 0.25, 0.0).sanitized());
    let mut decl = String::new();
    super::write_background_decl(&p3, &mut decl);
    assert_eq!(decl, "background-image:none;background-color:color(display-p3 1.00000 0.25000 0.00000);");
    decl.clear();
    let hdr_alpha = BackgroundFillView::WideSolid(WideColor::hdr_linear_srgb(2.0, 1.0, 0.5, 0.5).sanitized());
    super::write_background_decl(&hdr_alpha, &mut decl);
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
    use nativeview_tables::font_settings::{FontTag, FontVariationAxis, FontVariations};
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Responsive, Typography};
    use nativeview_tables::StylePatchExt;

    let base_vars = FontVariations::new([
        FontVariationAxis::new(FontTag::OPSZ, 24.0).unwrap(),
        FontVariationAxis::new(FontTag::WGHT, 650.0).unwrap(),
    ]);
    let hover_vars = FontVariations::new([
        FontVariationAxis::new(FontTag::WGHT, 800.0).unwrap(),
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
        let hover_rule = StyleRule::new(
            RulePredicate::state(InteractionState::HOVER),
            RowPatch::new().font_variations_id(hover_id),
        );
        scope
            .tx()
            .edit::<Responsive>(n)
            .style_rules(Some(&StyleRules::new(vec![hover_rule])));
    });
    tx.commit_into(&mut changes);

    // Inherited typography resolves ancestor `font_variations` on `child` with zero manual walk.
    let root_row = ResolvedRow::<Typography>::root(&store);
    let n_row = ResolvedRow::<Typography>::resolve(&store, n, &root_row);
    let child_row = ResolvedRow::<Typography>::resolve(&store, child, &n_row);
    let child_fv = child_row.get().font_variations();
    assert_eq!(
        css(&store.resource::<FontVariations>(child_fv).unwrap()),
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

#[cfg(feature = "ssr")]
#[test]
fn ssr_emits_font_feature_settings_and_script_vertical_align_matching_core() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatch};
    use nativeview_tables::font_settings::{FontFeature, FontFeatures, FontTag};
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Responsive, TextContent, Typography, VerticalAlign};
    use nativeview_tables::StylePatchExt;

    let tabular = FontFeatures::new([FontFeature::on(FontTag::TNUM), FontFeature::on(FontTag::ZERO)]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let [amount, cents, sized, sub, reset] = [(); 5].map(|_| tx.create());
    tx.set_children(NodeId::ROOT, &[amount]);
    tx.set_children(amount, &[cents, sized, sub, reset]);
    tx.edit::<TextContent>(amount).text("£32");
    tx.edit::<Typography>(amount).font_size(40.0).font_features(Some(&tabular));
    tx.edit::<TextContent>(cents).text(".50");
    tx.edit::<Typography>(cents).vertical_align(VerticalAlign::Super);
    tx.edit::<TextContent>(sized).text("x");
    tx.edit::<Typography>(sized).vertical_align(VerticalAlign::Super).font_size(10.0);
    tx.edit::<TextContent>(sub).text("2");
    tx.edit::<Typography>(sub).vertical_align(VerticalAlign::Sub);
    tx.edit::<TextContent>(reset).text("0");
    tx.edit::<Typography>(reset).font_features(None);
    tx.edit::<Responsive>(reset).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
        RulePredicate::state(InteractionState::HOVER),
        RowPatch::new().vertical_align(VerticalAlign::Super),
    )])));
    tx.commit_into(&mut changes);

    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let css = web.render_ssr(&store).style_css;
    for expected in [
        "font-feature-settings:\"tnum\" 1, \"zero\" 1;",
        // Inherited size: shrink by the core scale, shift in the node's own (scaled) em.
        "vertical-align:0.5em;font-size:0.6em;",
        // Explicit size: the shift is a fraction of the parent's 40px.
        "vertical-align:12px;",
        "vertical-align:-0.25em;font-size:0.6em;",
        "font-feature-settings:normal;",
    ] {
        assert!(css.contains(expected), "missing `{expected}` in {css}");
    }
    assert_eq!(VerticalAlign::SUPER_SHIFT_EM / VerticalAlign::SCRIPT_FONT_SCALE, 0.5);
}

#[test]
fn font_settings_format_canonical_escaped_and_normal() {
    use nativeview_tables::font_settings::{
        FontFeature, FontFeatures, FontTag, FontVariationAxis, FontVariations, FontVariationsView,
    };
    let vars = FontVariations::new([
        FontVariationAxis::new(FontTag::OPSZ, 24.0).unwrap(),
        FontVariationAxis::new(FontTag::WGHT, 400.0).unwrap(),
        FontVariationAxis::new(FontTag::WGHT, 650.0).unwrap(),
    ]);
    assert_eq!(css(&vars), "\"opsz\" 24, \"wght\" 650");
    let mut words = Vec::new();
    assert!(nativeview_store::FlatResource::write_words(&vars, &mut words));
    assert_eq!(css(&FontVariationsView::from_words(&words)), "\"opsz\" 24, \"wght\" 650");

    // `"` and `\` inside a tag are escaped, so a tag cannot break out of the CSS string.
    let tricky = FontTag::new(*b"a\"\\z").unwrap();
    let tricky_vars = FontVariations::new([FontVariationAxis::new(tricky, 1.0).unwrap()]);
    assert_eq!(css(&tricky_vars), "\"a\\\"\\\\z\" 1");

    let feats = FontFeatures::new([
        FontFeature::on(FontTag::TNUM),
        FontFeature::new(FontTag::stylistic_set(1).unwrap(), 1).unwrap(),
        FontFeature::off(FontTag::LIGA),
        FontFeature::new(FontTag::character_variant(11).unwrap(), 3).unwrap(),
    ]);
    assert_eq!(css(&feats), "\"cv11\" 3, \"liga\" 0, \"ss01\" 1, \"tnum\" 1");
    assert_eq!(css(&FontFeatures::default()), "normal");
}

#[test]
fn wide_colors_format_css_color_4_and_sanitize_non_finite_channels() {
    use nativeview_tables::wide_color::WideColor;
    assert!(css(&WideColor::display_p3(1.0, 0.0, 0.0)).starts_with("color(display-p3 1.00000"));
    assert_eq!(
        css(&WideColor::hdr_linear_srgb(2.0, 1.0, 0.5, 0.5)),
        "color(srgb-linear 2.00000 1.00000 0.50000 / 0.5000)"
    );
    let mut dirty = WideColor::display_p3(1.0, 0.5, 0.2);
    dirty.r = f32::NAN;
    dirty.a = f32::INFINITY;
    let out = css(&dirty);
    assert!(!out.contains("NaN") && !out.contains("inf"), "{out}");
}

#[test]
fn web_css_calc_cascade_composed_hpad_unitless_zero_and_subgrid_auto_guard() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatch};
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{
        calc_field, CalcExpr, CalcOp, CalcTable, GridLayout, Layout, Responsive,
        register_core_tables,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    // Base sets width=calc(100% * 0) + padding_left=calc(100% - 16px) + subgrid on auto_columns (must be omitted!).
    let mut base_ct = CalcTable::new();
    base_ct.set(
        calc_field::WIDTH,
        CalcExpr::new([CalcOp::Px(100.0), CalcOp::Number(0.0), CalcOp::Mul]),
    );
    base_ct.set(
        calc_field::PADDING_LEFT,
        CalcExpr::new([CalcOp::Pct(100.0), CalcOp::Px(16.0), CalcOp::Sub]),
    );
    tx.edit::<Layout>(node)
        .width(Length::calc(calc_field::WIDTH))
        .padding_left(Length::calc(calc_field::PADDING_LEFT))
        .padding_phys_left(8.0)
        .calc_exprs(Some(&base_ct));
    tx.edit::<GridLayout>(node)
        .template_columns(Some(&GridTracks::subgrid()))
        .auto_columns(Some(&GridTracks::subgrid()))
        .auto_rows(Some(&GridTracks::subgrid()));

    // sm: overrides width=calc(50% - 20px) and patches padding_right=calc(10% + 4px) (triggers composed_hpad!).
    // md: sets ONLY height=calc(100vh - 64px) — must NOT emit base width again!
    let mut sm_ct = CalcTable::new();
    sm_ct.set(
        calc_field::WIDTH,
        CalcExpr::new([CalcOp::Pct(50.0), CalcOp::Px(20.0), CalcOp::Sub]),
    );
    sm_ct.set(
        calc_field::PADDING_RIGHT,
        CalcExpr::new([CalcOp::Pct(10.0), CalcOp::Px(4.0), CalcOp::Add]),
    );
    let mut md_ct = CalcTable::new();
    md_ct.set(
        calc_field::HEIGHT,
        CalcExpr::new([CalcOp::Vh(100.0), CalcOp::Px(64.0), CalcOp::Sub]),
    );
    tx.with_temp_resources(|scope| {
        let sm_id = scope.intern(&sm_ct);
        let md_id = scope.intern(&md_ct);
        let mut sm_patch = RowPatch::new();
        sm_patch.set(Layout::WIDTH, Length::calc(calc_field::WIDTH));
        sm_patch.set(Layout::PADDING_RIGHT, Length::calc(calc_field::PADDING_RIGHT));
        sm_patch.set_res_id(Layout::CALC_EXPRS, sm_id);

        let mut md_patch = RowPatch::new();
        md_patch.set(Layout::HEIGHT, Length::calc(calc_field::HEIGHT));
        md_patch.set_res_id(Layout::CALC_EXPRS, md_id);

        let rules = StyleRules::new(vec![
            StyleRule::media(MediaQuery::min_width(640), sm_patch),
            StyleRule::media(MediaQuery::min_width(768), md_patch),
        ]);
        scope.tx().edit::<Responsive>(node).style_rules(Some(&rules));
    });
    tx.commit_into(&mut changes);

    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let css = web.render_ssr(&store).style_css;

    // #9: Unitless 0 emits `calc(100px * 0)`, NOT invalid `calc(100px * 0px)`.
    assert!(css.contains("width:calc(100px * 0);"), "missing unitless 0 calc in {css}");
    assert!(!css.contains("* 0px") && !css.contains("(0px *"), "unexpected 0px factor in {css}");
    // #8: Composed hpad emits real calc() for `--nv-pl` and `--nv-pr`, NOT `0px`!
    assert!(css.contains("--nv-pl:calc(100% - 16px);"), "missing composed --nv-pl calc in {css}");
    assert!(css.contains("--nv-pr:calc(10% + 4px);"), "missing composed --nv-pr calc in {css}");
    // #1: 3-layer cascade keeps sm: width and md: height cleanly separate.
    assert!(css.contains("width:calc(50% - 20px);"), "missing sm: width calc in {css}");
    assert!(css.contains("height:calc(100vh - 64px);"), "missing md: height calc in {css}");
    // #13: subgrid is emitted on template-columns, NEVER on auto-columns / auto-rows.
    assert!(css.contains("grid-template-columns:subgrid;"), "missing template subgrid in {css}");
    assert!(!css.contains("grid-auto-columns:subgrid"), "invalid grid-auto-columns:subgrid in {css}");
    assert!(!css.contains("grid-auto-rows:subgrid"), "invalid grid-auto-rows:subgrid in {css}");
}

#[test]
fn mix_blend_mode_and_mask_image_emit_base_and_hover_css() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceId, RowPatch};
    use nativeview_tables::tables::{
        register_core_tables, BlendMode, MaskImage, MaskImageRes, MaskMode, Responsive, StyleRule,
        StyleRules, Visual,
    };
    use nativeview_tables::InteractionState;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    let base_mask = MaskImageRes(
        MaskImage::linear(
            180.0,
            vec![
                GradientStop::new(0.5, ColorRgba::BLACK),
                GradientStop::new(1.0, ColorRgba::TRANSPARENT),
            ],
        )
        .with_mode(MaskMode::Luminance),
    );
    tx.edit::<Visual>(node)
        .mix_blend_mode(BlendMode::Multiply)
        .mask_image(Some(&base_mask));

    let hover_mask = MaskImageRes(MaskImage::radial(
        0.25,
        0.75,
        1.0,
        0.5,
        vec![
            GradientStop::new(0.0, ColorRgba::BLACK),
            GradientStop::new(1.0, ColorRgba::TRANSPARENT),
        ],
    ));
    let active_mask = MaskImageRes(MaskImage::image("/img/mask.svg"));
    tx.with_temp_resources(|scope| {
        let hover_id = scope.intern(&hover_mask);
        let active_id = scope.intern(&active_mask);
        let mut hover_patch = RowPatch::new();
        hover_patch.set(Visual::MIX_BLEND_MODE, BlendMode::Screen);
        hover_patch.set_res_id(Visual::MASK_IMAGE, hover_id);

        let mut active_patch = RowPatch::new();
        active_patch.set_res_id(Visual::MASK_IMAGE, active_id);

        let mut focus_patch = RowPatch::new();
        focus_patch.set_res_id(Visual::MASK_IMAGE, ResourceId::NONE);

        let rules = StyleRules::new(vec![
            StyleRule::state(InteractionState::HOVER, hover_patch),
            StyleRule::state(InteractionState::ACTIVE, active_patch),
            StyleRule::state(InteractionState::FOCUS, focus_patch),
        ]);
        scope.tx().edit::<Responsive>(node).style_rules(Some(&rules));
    });
    tx.commit_into(&mut changes);

    let mut web = crate::WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let css = web.render_ssr(&store).style_css;

    assert!(css.contains("mix-blend-mode:multiply;"), "missing base mix-blend-mode in {css}");
    assert!(css.contains("mix-blend-mode:screen;"), "missing hover mix-blend-mode in {css}");
    assert!(
        css.contains("mask-image:linear-gradient(180deg,#000000 50%,transparent 100%);-webkit-mask-image:linear-gradient(180deg,#000000 50%,transparent 100%);mask-mode:luminance;"),
        "missing base linear luminance mask in {css}"
    );
    assert!(
        css.contains("mask-image:radial-gradient(50% 25% at 25% 75%,#000000 0%,transparent 100%);"),
        "missing hover radial mask in {css}"
    );
    assert!(css.contains("mask-mode:alpha;"), "hover alpha mask must override base luminance mode in {css}");
    assert!(
        css.contains("mask-image:url(\"/img/mask.svg\");-webkit-mask-image:url(\"/img/mask.svg\");mask-size:100% 100%;"),
        "missing active image mask in {css}"
    );
    assert!(css.contains("mask-image:none;-webkit-mask-image:none;"), "missing focus mask-none in {css}");
}
