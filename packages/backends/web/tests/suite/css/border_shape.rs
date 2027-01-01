use nativeview_backend_web::css::box_shape::{
    BoxShapeWebTier, classify_box_shape_web, native_border_supports_condition,
    needs_wasm_box_shape_overlay,
};
use nativeview_backend_web::WebCap;
use nativeview_backend_web::css::patch::write_row_patch_view_decls;
use nativeview_backend_web::{
    SHAPE_CHROME_ATTR, WebBackend, write_css_border_shape, write_css_clip_shape, write_path_data,
    write_path_data_view,
};
use nativeview_engine::shape::{BoxShapeExt, Cutout};
use nativeview_engine::StoreBackend;
use nativeview_store::{
    ChangeSet, FlatResource, Length, NodeId, NodeStore, ResourceId, Rgba, RowPatch, RowPatchView,
    ValidatedWords,
};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Layout, Responsive, TextContent, Visual, register_core_tables,
};
use nativeview_tables::{
    BoxShape, BoxShapeRes, Corner, CornerSpec, DimCoord,
    InteractionState, PolyVertex, ShapeCmd, pct, px,
};

fn as_view_words(shape: BoxShape) -> Vec<u32> {
    let mut words = Vec::new();
    assert!(BoxShapeRes(shape).write_words(&mut words));
    words
}

#[test]
fn css_and_svg_emitters_cover_all_box_shapes_and_tiers() {
    let check_card = BoxShape::rect(16.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    let check_words = as_view_words(check_card.clone());
    let check_view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&check_words).unwrap());

    let mut svg_owned = String::new();
    let mut svg_view = String::new();
    write_path_data(&check_card, 0.0, 0.0, 240.0, 120.0, 0.0, &mut svg_owned);
    write_path_data_view(check_view, 0.0, 0.0, 240.0, 120.0, 0.0, &mut svg_view);
    assert_eq!(svg_owned, svg_view);
    assert!(svg_owned.starts_with('M') && svg_owned.contains('C') && svg_owned.ends_with('Z'));

    assert_eq!(classify_box_shape_web(check_view), BoxShapeWebTier::CustomHybrid);
    assert!(needs_wasm_box_shape_overlay(check_view, |_| false));
    assert!(needs_wasm_box_shape_overlay(check_view, |c| c != WebCap::BorderShapeRound));
    assert!(!needs_wasm_box_shape_overlay(check_view, |_| true));

    // Heterogeneous vertex radii always need the WASM overlay even when `border-shape` is supported.
    let hetero = BoxShape::rect(8.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    let hetero_words = as_view_words(hetero);
    let hetero_view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&hetero_words).unwrap());
    assert_eq!(native_border_supports_condition(hetero_view), None);
    assert!(needs_wasm_box_shape_overlay(hetero_view, |_| true));

    let mut css_clip = String::new();
    assert!(write_css_clip_shape(check_view, &mut css_clip));
    assert!(css_clip.starts_with("polygon(evenodd, 0px 22.627px, "));

    let mut css_border = String::new();
    write_css_border_shape(check_view, &mut css_border);
    assert!(css_border.starts_with("border-shape:polygon(round 16px, "));

    // Mixed per-corner Rect (`Scoop`, `Bevel`, `Notch`, `Superellipse(2.0)`).
    let mixed = BoxShape::corners(
        CornerSpec::scoop(20.0),
        CornerSpec::bevel(16.0),
        CornerSpec::notch(12.0),
        CornerSpec::superellipse(18.0, 2.0),
    );
    let mixed_words = as_view_words(mixed);
    let mixed_view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&mixed_words).unwrap());
    assert_eq!(classify_box_shape_web(mixed_view), BoxShapeWebTier::CustomHybrid);
    assert_eq!(native_border_supports_condition(mixed_view), Some(WebCap::CornerShape));
    assert!(needs_wasm_box_shape_overlay(mixed_view, |_| false));
    assert!(!needs_wasm_box_shape_overlay(mixed_view, |c| c == WebCap::CornerShape));

    let mut mixed_clip = String::new();
    assert!(write_css_clip_shape(mixed_view, &mut mixed_clip));
    assert!(mixed_clip.starts_with("shape(from "));
    assert!(mixed_clip.ends_with(", close)"));

    let mut mixed_border = String::new();
    write_css_border_shape(mixed_view, &mut mixed_border);
    assert_eq!(
        mixed_border,
        "border-radius:20px 16px 12px 18px;corner-shape:scoop bevel notch superellipse(2);"
    );

    // Fast-path shapes (`NativeCssOnly` -> zero `<svg>` / zero `ResizeObserver`).
    for (shape, expected_css) in [
        (BoxShape::capsule(), "border-radius:9999px;"),
        (BoxShape::rect(12.0), "border-radius:12px;"),
        (
            BoxShape::corners(
                CornerSpec::round(4.0),
                CornerSpec::round(8.0),
                CornerSpec::round(12.0),
                CornerSpec::round(16.0),
            ),
            "border-radius:4px 8px 12px 16px;",
        ),
    ] {
        let w = as_view_words(shape);
        let v = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&w).unwrap());
        assert_eq!(classify_box_shape_web(v), BoxShapeWebTier::NativeCssOnly);
        assert!(!needs_wasm_box_shape_overlay(v, |_| false));
        assert_eq!(native_border_supports_condition(v), None);
        let mut out = String::new();
        write_css_border_shape(v, &mut out);
        assert_eq!(out, expected_css);
    }

    // Circle, Ellipse, Inset, and Path.
    let circle_w = as_view_words(BoxShape::circle(pct(50.0), pct(50.0), px(40.0)));
    let circle_v = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&circle_w).unwrap());
    let mut c_out = String::new();
    assert!(write_css_clip_shape(circle_v, &mut c_out));
    assert_eq!(c_out, "circle(40px at 50% 50%)");

    let ellipse_w = as_view_words(BoxShape::ellipse(pct(50.0), pct(50.0), pct(40.0), px(30.0)));
    let ellipse_v = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&ellipse_w).unwrap());
    let mut e_out = String::new();
    assert!(write_css_clip_shape(ellipse_v, &mut e_out));
    assert_eq!(e_out, "ellipse(40% 30px at 50% 50%)");

    let inset_w = as_view_words(BoxShape::inset(px(4.0), px(8.0), px(4.0), px(8.0), px(10.0)));
    let inset_v = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&inset_w).unwrap());
    let mut i_out = String::new();
    assert!(write_css_clip_shape(inset_v, &mut i_out));
    assert_eq!(i_out, "inset(4px 8px 4px 8px round 10px)");

    let path_w = as_view_words(BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), px(10.0)),
        ShapeCmd::LineTo(pct(100.0) - px(10.0), px(0.0)),
        ShapeCmd::QuadTo { cx: pct(100.0), cy: pct(100.0), x: px(0.0), y: pct(100.0) },
        ShapeCmd::Close,
    ]));
    let path_v = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&path_w).unwrap());
    let mut p_out = String::new();
    assert!(write_css_clip_shape(path_v, &mut p_out));
    assert_eq!(
        p_out,
        "shape(evenodd from 0px 10px, line to calc(100% - 10px) 0px, curve to 0px 100% with 100% 100%, close)"
    );
}

#[test]
fn ssr_emits_progressive_hybrid_border_shape_and_fast_paths() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    // 1. 180° check-badge cutout card with visible border -> transparent base border + `@supports`.
    let cutout_card = tx.create();
    tx.edit::<Layout>(cutout_card)
        .width(Length::points(240.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(cutout_card)
        .background(Rgba::rgb(248, 250, 252))
        .border_width(2.0)
        .border_color(Rgba::rgb(15, 23, 42))
        .border_shape(Some(&BoxShapeRes(
            BoxShape::rect(16.0)
                .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0)),
        )));

    // 2. Fast-path Capsule pill with border -> standard solid border, zero clip-path.
    let pill = tx.create();
    tx.edit::<Layout>(pill)
        .width(Length::points(120.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(pill)
        .background(Rgba::rgb(37, 99, 235))
        .border_width(1.0)
        .border_color(Rgba::rgb(30, 64, 175))
        .border_shape(Some(&BoxShapeRes(BoxShape::capsule())));

    // 3. Uniform Squircle with border -> hybrid: corner-shape:squircle upgrade over a clip fallback.
    let squircle = tx.create();
    tx.edit::<Layout>(squircle)
        .width(Length::points(80.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(squircle)
        .border_width(2.0)
        .border_color(Rgba::rgb(16, 185, 129))
        .border_shape(Some(&BoxShapeRes(BoxShape::squircle(18.0))));

    // 4. Custom scoop/bevel card with explicit clip_path -> does not emit duplicate clip-path.
    let scoop_with_clip = tx.create();
    tx.edit::<Visual>(scoop_with_clip)
        .border_width(2.0)
        .border_color(Rgba::rgb(220, 38, 38))
        .border_shape(Some(&BoxShapeRes(BoxShape::scoop(20.0))))
        .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));

    tx.set_children(NodeId::ROOT, &[cutout_card, pill, squircle, scoop_with_clip]);
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    // Cutout card uses transparent border in base structural rule, Baseline polygon clip-path,
    // progressive `border-shape`, and `@supports` native border re-enablement.
    assert!(
        ssr.style_css.contains("border:2px solid var(--nv-bs-eff-bc,transparent);"),
        "custom border_shape with native @supports must route base border color through --nv-bs-eff-bc:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("clip-path:var(--nv-bs-eff-clip,polygon(evenodd, 0px 22.627px,"),
        "expected Baseline polygon clip-path wrapped in --nv-bs-eff-clip for cutout card:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("border-shape:polygon(round 16px, 0px 22.627px,"),
        "expected progressive border-shape for cutout card:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(
            "@supports (border-shape:polygon(round 1px, 0 0, 100% 0, 0 100%))"
        ) && ssr.style_css.contains("--nv-bs-bc:#0f172a;")
            && ssr.style_css.contains("{--nv-bs-eff-bc:var(--nv-bs-bc);--nv-bs-eff-clip:none;}"),
        "expected @supports native border-shape upgrade rule:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("@supports (corner-shape:scoop)")
            && ssr.style_css.contains("--nv-bs-bc:#dc2626;")
            && ssr.style_css.contains("{--nv-bs-eff-bc:var(--nv-bs-bc);}"),
        "expected @supports corner-shape upgrade rule for scoop:\n{}",
        ssr.style_css
    );

    // Fast-path Capsule keeps a direct native CSS border.
    assert!(
        ssr.style_css.contains("border:1px solid #1e40af;border-radius:9999px;"),
        "expected fast-path capsule CSS:\n{}",
        ssr.style_css
    );
    // A uniform squircle paints natively under `@supports (corner-shape:squircle)` and falls back
    // to the `superellipse(2)` `shape()` clip (two cubics per corner) everywhere else.
    assert!(
        ssr.style_css.contains("border:2px solid var(--nv-bs-eff-bc,transparent);--nv-bs-bc:#10b981;position:relative;clip-path:var(--nv-bs-eff-clip,shape(from 18px 0px, line to calc(100% - 18px) 0px, curve to calc(100% - 2.864px) 2.864px with")
            && ssr.style_css.contains("border-radius:18px;corner-shape:squircle;}@supports (corner-shape:squircle){")
            && ssr.style_css.contains("{--nv-bs-eff-bc:var(--nv-bs-bc);--nv-bs-eff-clip:none;}"),
        "expected uniform squircle hybrid CSS with clip-path fallback:\n{}",
        ssr.style_css
    );

    // Explicit clip_path + scoop border_shape emits only one `clip-path:` on that rule.
    assert!(
        ssr.style_css.contains("corner-shape:scoop;clip-path:circle(50% at 50% 50%);"),
        "expected explicit clip_path without duplicate border_shape clip-path:\n{}",
        ssr.style_css
    );
}

#[test]
fn state_and_responsive_patches_emit_and_reset_border_shape() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let capsule_holder = {
        let mut tx = store.tx();
        let host = tx.create();
        let capsule_holder = tx.create();
        tx.edit::<Visual>(capsule_holder)
            .border_shape(Some(&BoxShapeRes(BoxShape::capsule())));
        tx.edit::<Visual>(host)
            .border_shape(Some(&BoxShapeRes(BoxShape::rect(12.0))));
        tx.with_temp_resources(|scope| {
            let scoop_id = scope.intern(&BoxShapeRes(BoxShape::scoop(16.0)));
            let mut hover_patch = RowPatch::new();
            hover_patch.set_res_id(Visual::BORDER_SHAPE, scoop_id);
            hover_patch.set(Visual::BORDER_WIDTH, 2.0);
            hover_patch.set(Visual::BORDER_COLOR, Rgba::rgb(59, 130, 246));
            scope.tx().edit::<Responsive>(host).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::HOVER, hover_patch),
            ])));
        });
        tx.set_children(NodeId::ROOT, &[host, capsule_holder]);
        tx.commit_into(&mut changes);
        capsule_holder
    };
    let capsule_id = store.row::<Visual>(capsule_holder).border_shape();

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains(":where(:hover){")
            && ssr.style_css.contains("border-width:2px;border-color:#3b82f6;")
            && ssr.style_css.contains("clip-path:shape(from 16px 0px")
            && ssr.style_css.contains("corner-shape:scoop;"),
        "expected :hover state rule with custom border_shape:\n{}",
        ssr.style_css
    );

    // Switching back to Capsule resets `border-shape`, `corner-shape`, and `clip-path`.
    let mut to_capsule = RowPatch::new();
    to_capsule.set_res_id(Visual::BORDER_SHAPE, capsule_id);
    let mut words = Vec::new();
    assert!(to_capsule.write_words(&mut words));
    let mut css = String::new();
    write_row_patch_view_decls(RowPatchView::from_words(&words).unwrap(), Some(&store), &mut css);
    assert_eq!(
        css,
        "border-radius:9999px;border-shape:none;corner-shape:round;clip-path:none;"
    );

    // Clearing border_shape (`ResourceId::NONE`) resets shape properties cleanly.
    let mut clear_patch = RowPatch::new();
    clear_patch.set_res_id(Visual::BORDER_SHAPE, ResourceId::NONE);
    words.clear();
    assert!(clear_patch.write_words(&mut words));
    css.clear();
    write_row_patch_view_decls(RowPatchView::from_words(&words).unwrap(), Some(&store), &mut css);
    assert_eq!(css, "border-shape:none;corner-shape:round;border-radius:0px;clip-path:none;");
}

#[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
#[test]
fn hydration_adopts_shaped_nodes_and_ignores_shape_chrome_svg() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let card = tx.create();
        let label = tx.create();
        tx.edit::<Visual>(card)
            .border_width(2.0)
            .border_color(Rgba::rgb(15, 23, 42))
            .border_shape(Some(&BoxShapeRes(
                BoxShape::rect(16.0)
                    .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0)),
            )));
        tx.edit::<TextContent>(label).text("Verified Card");
        tx.set_children(card, &[label]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }

    let mut ssr_backend = WebBackend::new();
    ssr_backend.commit(&store, &changes).unwrap();
    let mut ssr = ssr_backend.render_ssr(&store);

    // Inject an internal `<svg data-nv-shape-chrome="1">` inside the shaped card (simulating
    // pre-existing or persisted DOM chrome) and verify positional hydration ignores it cleanly.
    let chrome = format!(
        "<svg {SHAPE_CHROME_ATTR}=\"1\" aria-hidden=\"true\"><path d=\"M0 0 L10 10 Z\"/></svg>"
    );
    let insert_at = ssr.html.rfind("</div></div>").expect("nested card closing tags");
    ssr.html.insert_str(insert_at, &chrome);

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    client.commit(&store, &changes).unwrap();
    let report = client.hydration_report();
    assert!(
        report.is_clean(),
        "hydration must ignore {SHAPE_CHROME_ATTR} SVG chrome with zero mismatches: {report:?}"
    );
    assert_eq!(report.adopted_nodes, 3);
}

#[test]
fn degenerate_and_non_finite_shapes_emit_xss_safe_css_and_svg() {
    let degenerate_shapes = [
        BoxShape::None,
        BoxShape::polygon([(px(0.0), px(0.0)), (pct(100.0), pct(100.0))]),
        BoxShape::path([]),
        BoxShape::polygon([
            PolyVertex::new(DimCoord::new(f32::NAN, f32::INFINITY), px(0.0))
                .with_radius(f32::NEG_INFINITY),
            PolyVertex::new(pct(100.0), px(0.0)),
            PolyVertex::new(pct(100.0), pct(100.0)),
        ]),
        BoxShape::corners(
            CornerSpec::superellipse(f32::NAN, f32::INFINITY),
            CornerSpec::scoop(f32::NEG_INFINITY),
            CornerSpec::bevel(12.0),
            CornerSpec::notch(8.0),
        ),
    ];

    for shape in degenerate_shapes {
        let w = as_view_words(shape.clone());
        let v = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&w).unwrap());
        let mut clip_css = String::new();
        let _ = write_css_clip_shape(v, &mut clip_css);
        let mut border_css = String::new();
        write_css_border_shape(v, &mut border_css);
        let mut svg_d = String::new();
        write_path_data(&shape, 0.0, 0.0, 200.0, 100.0, 0.0, &mut svg_d);

        for emitted in [&clip_css, &border_css, &svg_d] {
            assert!(!emitted.contains("NaN"), "NaN leaked into output: {emitted}");
            assert!(!emitted.contains("inf"), "inf leaked into output: {emitted}");
            assert!(!emitted.contains('<') && !emitted.contains('>'), "HTML tag char leaked: {emitted}");
            assert!(!emitted.contains('{') && !emitted.contains('}'), "CSS block char leaked: {emitted}");
            assert!(!emitted.contains('"') && !emitted.contains('\''), "quote leaked: {emitted}");
        }
    }
}

#[test]
fn render_180_deg_check_badge_card_ssr_and_wasm_fallback_html() {
    register_core_tables();
    let check_card = BoxShape::rect(16.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    let hetero_card = BoxShape::rect(8.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    let mixed_card = BoxShape::corners(
        CornerSpec::scoop(20.0),
        CornerSpec::bevel(16.0),
        CornerSpec::notch(12.0),
        CornerSpec::superellipse(18.0, 2.0),
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(240.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(16.0))
            .padding_right(Length::points(16.0))
            .padding_bottom(Length::points(16.0))
            .padding_left(Length::points(56.0));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(255, 255, 255))
            .border_width(2.0)
            .border_color(Rgba::rgb(15, 23, 42))
            .border_shape(Some(&BoxShapeRes(check_card.clone())));
        tx.edit::<TextContent>(card).text("SSR Native border-shape (180° cutout)");

        let mixed = tx.create();
        tx.edit::<Layout>(mixed)
            .width(Length::points(220.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(22.0))
            .padding_right(Length::points(22.0))
            .padding_bottom(Length::points(22.0))
            .padding_left(Length::points(22.0));
        tx.edit::<Visual>(mixed)
            .background(Rgba::rgb(255, 255, 255))
            .border_width(2.0)
            .border_color(Rgba::rgb(37, 99, 235))
            .border_shape(Some(&BoxShapeRes(mixed_card)));
        tx.edit::<TextContent>(mixed).text("Mixed scoop / bevel / notch / squircle");

        tx.set_children(NodeId::ROOT, &[card, mixed]);
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    let mut check_d = String::new();
    write_path_data(&check_card, 0.0, 0.0, 240.0, 120.0, 0.0, &mut check_d);
    let mut hetero_d = String::new();
    write_path_data(&hetero_card, 0.0, 0.0, 240.0, 120.0, 0.0, &mut hetero_d);
    assert!(check_d.starts_with('M') && check_d.contains('C') && check_d.ends_with('Z'));
    assert!(hetero_d.starts_with('M') && hetero_d.contains('C') && hetero_d.ends_with('Z'));
    assert!(ssr.style_css.contains("border-shape:polygon(round 16px,"));
    assert!(ssr.style_css.contains("corner-shape:scoop bevel notch superellipse(2);"));
}

#[test]
fn interned_none_clip_path_is_inactive_and_overlay_clip_is_evenodd() {
    use nativeview_backend_web::css::box_shape::{active_box_shape, write_clip_path_path};
    register_core_tables();
    let mut store = NodeStore::new();
    let (none_clip, star_clip, unset) = {
        let mut tx = store.tx();
        let (a, b, c) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Visual>(a).clip_path(Some(&BoxShapeRes(BoxShape::None)));
        tx.edit::<Visual>(b).clip_path(Some(&BoxShapeRes(BoxShape::path([
            ShapeCmd::MoveTo(pct(50.0), pct(0.0)),
            ShapeCmd::LineTo(pct(80.0), pct(100.0)),
            ShapeCmd::LineTo(pct(0.0), pct(35.0)),
            ShapeCmd::LineTo(pct(100.0), pct(35.0)),
            ShapeCmd::LineTo(pct(20.0), pct(100.0)),
            ShapeCmd::Close,
        ]))));
        tx.edit::<Visual>(c).border_width(1.0);
        tx.commit_into(&mut ChangeSet::default());
        (a, b, c)
    };
    let clip = |id| active_box_shape(&store, store.try_row::<Visual>(id).unwrap().clip_path());
    assert!(!store.try_row::<Visual>(none_clip).unwrap().clip_path().is_none(), "BoxShape::None is interned");
    assert!(clip(none_clip).is_none(), "an interned BoxShape::None is not an active clip_path");
    assert!(clip(unset).is_none());
    let star = clip(star_clip).expect("self-intersecting path is an active clip_path");

    let mut d = String::new();
    write_path_data_view(star, 0.0, 0.0, 100.0, 100.0, 0.0, &mut d);
    let mut css = String::new();
    write_clip_path_path(&d, &mut css);
    assert_eq!(css, format!("path(evenodd, '{d}')"));
    assert!(css.starts_with("path(evenodd, 'M"), "{css}");
}

#[test]
fn pure_px_svg_clip_path_emits_universal_css_path_without_wasm_overlay() {
    use nativeview_backend_web::css::box_shape::needs_wasm_clip_path_overlay;
    let svg_shape = BoxShape::from_svg_path("M 0 0 L 80 0 L 40 60 Z");
    let words = as_view_words(svg_shape);
    let view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&words).unwrap());

    assert!(
        !needs_wasm_clip_path_overlay(view, |_| false),
        "pure-px SVG clip-path: path(...) is universally supported in CSS without a WASM overlay"
    );
    let mut css = String::new();
    assert!(write_css_clip_shape(view, &mut css));
    assert_eq!(css, "path(nonzero, 'M0 0 L80 0 L40 60 Z')");

    let eo_shape = BoxShape::from_svg_path("evenodd, M 0 0 L 80 0 L 40 60 Z");
    let eo_words = as_view_words(eo_shape);
    let eo_view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&eo_words).unwrap());
    css.clear();
    assert!(write_css_clip_shape(eo_view, &mut css));
    assert_eq!(css, "path(evenodd, 'M0 0 L80 0 L40 60 Z')");

    // All SVG path commands (M/L/H/V/C/S/Q/T/A/Z) lower cleanly into a valid CSS `path(...)`
    // without requiring a WASM ResizeObserver overlay.
    let all_cmds = BoxShape::from_svg_path(
        "M 0 0 H 60 v 20 l 20 10 Q 90 50 70 70 T 40 90 C 20 90 10 70 10 50 S 0 30 5 20 A 10 10 0 0 1 0 0 Z",
    );
    let all_words = as_view_words(all_cmds);
    let all_view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&all_words).unwrap());
    assert!(!needs_wasm_clip_path_overlay(all_view, |_| false));
    css.clear();
    assert!(write_css_clip_shape(all_view, &mut css));
    assert!(css.starts_with("path(nonzero, 'M0 0 L60 0 L60 20 L80 30 Q"), "{css}");
    assert!(css.contains(" C") && css.ends_with(" Z')"), "{css}");
}
