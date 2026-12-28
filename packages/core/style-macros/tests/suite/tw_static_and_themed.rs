//! Tests for `tw!`: static fast path, themed/env resolution, colors, layout, grid, typography,
//! spacing/safe-area/hairline/rem, transforms, `cn` merging, and NodeStore apply roundtrip.

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexDirection, FlexJustify};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{
    cn, create_theme, tw, LengthExpr, PlatformKind, SemanticColor, SemanticRadius, SemanticShadow,
    SemanticTextSize, StyleEnv, StyleSpec, ThemeStyleCache, ThemeValues,
};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::layout_ext::{GridLine, GridTrack, GridTrackPlacement, PositionMode};
use nativeview_tables::tables::{
    register_core_tables, AlignSelf, ContainerType, CornerCurve, Display, FlexWrap, FontStyle,
    Isolation, Layout, Overflow, OverflowWrap, OverscrollBehavior, PointerEvents, TextAlign,
    TextDecoration, TouchAction, Typography, UserSelect, Visibility, Visual, WhiteSpace,
};

#[test]
fn static_fast_path_emits_non_themed_style_spec() {
    let empty = tw!("");
    assert!(empty.is_empty());
    assert!(!empty.is_theme_dependent());

    let spec = tw!(
        "group @container/card flex-row flex-wrap items-center justify-between self-end \
         relative top-[12px] z-20 w-full h-[48px] max-w-md aspect-video \
         p-0 px-[12px] py-[8px] -m-px \
         bg-slate-900 text-white border-2 border-blue-500/50 rounded-full corner-squircle \
         outline-2 outline-offset-2 ring-2 ring-red-500 ring-offset-2 \
         text-[15px] font-bold italic leading-tight tracking-normal text-center underline \
         whitespace-nowrap break-words select-none opacity-75 shadow-none \
         overflow-hidden overscroll-contain cursor-pointer pointer-events-none touch-pan-y \
         scale-x-50 scale-y-150 rotate-45 translate-x-[10px] translate-y-[20px] origin-top-left \
         isolate invisible"
    );
    assert!(
        !spec.is_theme_dependent(),
        "pure static utility string must take static fast path"
    );

    let s = spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    assert_eq!(s.is_group_value(), Some(true));
    assert_eq!(s.container_name_value(), Some("card"));
    assert_eq!(s.layout_ext().map(|e| e.container_type), Some(ContainerType::InlineSize));
    assert_eq!(s.layout().flex_direction, FlexDirection::Row);
    assert_eq!(s.flex_wrap, Some(FlexWrap::Wrap));
    assert_eq!(s.layout().align_items, FlexAlign::Center);
    assert_eq!(s.layout().justify_content, FlexJustify::SpaceBetween);
    assert_eq!(s.layout().align_self, AlignSelf::FlexEnd);
    assert_eq!(s.layout_ext().map(|e| e.position), Some(PositionMode::Relative));
    assert_eq!(s.layout_ext().map(|e| e.insets.top), Some(Dimension::Points(12.0)));
    assert_eq!(s.style().z_index.map(|z| z.0), Some(20));
    assert_eq!(s.layout().width, Dimension::Percent(100.0));
    assert_eq!(s.layout().height, Dimension::Points(48.0));
    assert_eq!(s.layout().max_width, Dimension::Points(448.0));
    assert!((s.layout_ext().and_then(|e| e.aspect_ratio).unwrap_or(0.0) - 16.0 / 9.0).abs() < 1e-4);
    assert_eq!(s.layout().padding.left, 12.0);
    assert_eq!(s.layout().padding.top, 8.0);
    assert_eq!(s.layout().margin.top, -1.0);
    assert_eq!(s.style().background, ColorRgba::rgb(0x0f, 0x17, 0x2a));
    assert_eq!(s.style().text_color, ColorRgba::WHITE);
    assert_eq!(s.style().border_width, 2.0);
    assert_eq!(s.style().border_color, ColorRgba::rgba(0x3b, 0x82, 0xf6, 128));
    assert_eq!(s.style().border_radius, 9999.0);
    assert_eq!(s.style().corner_curve, CornerCurve::Continuous);
    assert_eq!(s.style().outline_width, 2.0);
    assert_eq!(s.style().outline_offset, 2.0);
    let bb = s.box_borders_value().expect("ring populates BoxBorders");
    assert_eq!(bb.ring_width, 2.0);
    assert_eq!(bb.ring_color, nativeview_store::Rgba::from(ColorRgba::rgb(0xef, 0x44, 0x44)));
    assert_eq!(bb.ring_offset_width, 2.0);
    assert_eq!(s.style().font_size, 15.0);
    assert_eq!(s.font_weight, Some(700));
    assert_eq!(s.font_style, Some(FontStyle::Italic));
    assert_eq!(s.text_align, Some(TextAlign::Center));
    assert_eq!(s.text_decoration, Some(TextDecoration::UNDERLINE));
    assert_eq!(s.white_space, Some(WhiteSpace::NoWrap));
    assert_eq!(s.overflow_wrap, Some(OverflowWrap::BreakWord));
    assert_eq!(s.user_select, Some(UserSelect::None));
    assert!((s.style().opacity - 0.75).abs() < 1e-5);
    assert_eq!(s.box_shadows_value().map(<[_]>::len), Some(0));
    assert_eq!(s.overflow_value(), Some((Overflow::Hidden, Overflow::Hidden)));
    assert_eq!(
        s.extra().and_then(|e| e.overscroll_behavior_x),
        Some(OverscrollBehavior::Contain)
    );
    assert_eq!(s.cursor, Some(CursorKind::Pointer));
    assert_eq!(s.pointer_events, Some(PointerEvents::None));
    assert_eq!(s.touch_action_value(), Some(TouchAction::PAN_Y));
    let tf = s.transform_value().expect("transform set");
    assert!((tf.scale_x - 0.5).abs() < 1e-5);
    assert!((tf.scale_y - 1.5).abs() < 1e-5);
    assert!((tf.rotate_deg - 45.0).abs() < 1e-5);
    assert!((tf.translate_x - 10.0).abs() < 1e-5);
    assert!((tf.translate_y - 20.0).abs() < 1e-5);
    assert_eq!((tf.origin_x, tf.origin_y), (0.0, 0.0));
    assert_eq!(s.isolation_value(), Some(Isolation::Isolate));
    assert_eq!(s.visibility, Some(Visibility::Hidden));
}

#[test]
fn corner_shapes_and_per_corner_radii_compose_order_independently() {
    use nativeview_style::{BoxShape, CornerKind, CornerShapeKind, CornerSpec, DimCoord};

    let a = tw!("rounded-xl corner-scoop").resolve(&ThemeValues::light(), &StyleEnv::default());
    let b = tw!("corner-scoop rounded-xl").resolve(&ThemeValues::light(), &StyleEnv::default());
    assert_eq!(a, b);
    assert_eq!(a.style().corner_shape, CornerShapeKind::Scoop);
    assert_eq!(a.style().border_radius, 12.0);
    assert!(a.border_shape_value().is_none(), "uniform keyword corner-shape stays scalar");

    let c = tw!("rounded-[20px] corner-bevel").resolve(&ThemeValues::light(), &StyleEnv::default());
    assert_eq!(c.style().corner_shape, CornerShapeKind::Bevel);
    assert_eq!(c.style().border_radius, 20.0);

    let d = tw!("corner-notch rounded-[16px]").resolve(&ThemeValues::light(), &StyleEnv::default());
    assert_eq!(d.style().corner_shape, CornerShapeKind::Notch);
    assert_eq!(d.style().border_radius, 16.0);

    let per = tw!(
        "rounded-tl-[18px] rounded-tr-[8px] rounded-br-none rounded-bl-[24px] \
         corner-tl-scoop corner-tr-bevel corner-br-notch corner-bl-squircle"
    )
    .resolve(&ThemeValues::light(), &StyleEnv::default());
    assert_eq!(
        per.border_shape_value(),
        Some(&BoxShape::Rect {
            corners: [
                CornerSpec { radius: DimCoord::px(18.0), kind: CornerKind::Scoop },
                CornerSpec { radius: DimCoord::px(8.0), kind: CornerKind::Bevel },
                CornerSpec { radius: DimCoord::px(0.0), kind: CornerKind::Notch },
                CornerSpec { radius: DimCoord::px(24.0), kind: CornerKind::Squircle },
            ],
        })
    );
}

#[test]
fn grid_and_arbitrary_tracks_lower_cleanly() {
    let spec = tw!("grid grid-cols-[200px_1fr_auto] col-start-2 col-end-5 row-span-2");
    assert!(!spec.is_theme_dependent());
    let s = spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    let ext = s.layout_ext().expect("layout_ext");
    assert_eq!(ext.display, Display::Grid);
    assert_eq!(
        ext.grid.as_ref().expect("grid").template_columns,
        vec![GridTrack::px(200.0), GridTrack::fr(1.0), GridTrack::auto()]
    );
    assert_eq!(
        ext.grid_item.column,
        GridTrackPlacement::range(2, 5)
    );
    assert_eq!(ext.grid_item.row.start, GridLine::Span(2));
}

#[test]
fn themed_utilities_resolve_tokens_density_text_scale_hairline_and_safe_area() {
    let spec = tw!(
        "p-4 gap-2 rounded-lg bg-primary/80 text-primary-foreground border-hairline \
         text-sm font-mono shadow-md pt-safe pb-kb"
    );
    assert!(spec.is_theme_dependent());

    let theme = ThemeValues::dark().with_override(&create_theme! {
        spacing_unit: 5.0,
        base_radius: 12.0,
    });
    let mut env = StyleEnv::new(PlatformKind::Ios);
    env.density_scale = 1.2;
    env.text_scale = 1.5;
    env.dpr = 2.0;
    env.safe_insets = [47.0, 0.0, 34.0, 0.0];
    env.keyboard_bottom = 300.0;

    let s = spec.resolve(&theme, &env);
    // p-4 => 4 * 5.0 * 1.2 = 24.0; overridden on top by pt-safe (47.0) and bottom by pb-kb (300.0)
    assert!((s.layout().padding.left - 24.0).abs() < 1e-4);
    assert!((s.layout().padding.right - 24.0).abs() < 1e-4);
    assert!((s.layout().padding.top - 47.0).abs() < 1e-4);
    assert!((s.layout().padding.bottom - 300.0).abs() < 1e-4);
    assert!((s.layout().gap - 12.0).abs() < 1e-4);
    assert_eq!(s.style().border_radius, theme.radius(SemanticRadius::Lg));
    assert_eq!(s.style().border_width, 0.5); // hairline @ 2x DPR
    let expected_bg = nativeview_style::color::scale_alpha(theme.color(SemanticColor::Primary), 0.8);
    assert_eq!(s.style().background, expected_bg);
    assert_eq!(s.style().text_color, theme.color(SemanticColor::PrimaryForeground));
    assert!((s.style().font_size - LengthExpr::TextSize(SemanticTextSize::Sm).resolve_px(&theme, &env)).abs() < 1e-4);
    assert_eq!(s.font_family_value(), Some(theme.font_mono.as_ref()));
    assert_eq!(s.box_shadows_value().map(<[_]>::len), Some(theme.shadow(SemanticShadow::Md).len()));
}

#[test]
fn custom_vars_light_dark_arbitrary_and_whitespace_normalized_cache_ids() {
    let custom_ov = create_theme! {
        custom {
            "--sidebar" => #123456,
            "--gutter" => 28.0,
        }
    };
    let light = ThemeValues::light().with_override(&custom_ov);
    let dark = ThemeValues::dark().with_override(&custom_ov);

    let spec = tw!("bg-[--sidebar] p-[--gutter] text-[light-dark(#111111,#eeeeee)]");
    let s_light = spec.resolve(&light, &StyleEnv::default());
    let s_dark = spec.resolve(&dark, &StyleEnv::default());

    assert_eq!(s_light.style().background, ColorRgba::rgb(0x12, 0x34, 0x56));
    assert_eq!(s_light.layout().padding.left, 28.0);
    assert_eq!(s_light.style().text_color, ColorRgba::rgb(0x11, 0x11, 0x11));
    assert_eq!(s_dark.style().text_color, ColorRgba::rgb(0xee, 0xee, 0xee));

    // Whitespace normalization produces identical deterministic xxh64 StyleSpec::Themed IDs.
    let a = tw!("p-4   bg-primary\n\trounded-md");
    let b = tw!("p-4 bg-primary rounded-md");
    let (id_a, id_b) = match (&a, &b) {
        (StyleSpec::Themed { id: ia, .. }, StyleSpec::Themed { id: ib, .. }) => (*ia, *ib),
        _ => panic!("expected StyleSpec::Themed"),
    };
    assert_eq!(id_a, id_b);

    // Cache hit shares the exact same Arc<PackedStyle>.
    let cache = ThemeStyleCache::new();
    let p1 = a.resolve_cached(&cache, &light, &StyleEnv::default());
    let p2 = b.resolve_cached(&cache, &light, &StyleEnv::default());
    assert!(std::sync::Arc::ptr_eq(&p1, &p2));
}

#[test]
fn cn_merges_tw_specs_and_applies_to_nodestore() {
    register_core_tables();
    let is_active = true;
    let merged = cn((
        tw!("flex-row items-center px-3 py-1.5 rounded-md bg-muted"),
        is_active.then(|| tw!("bg-primary text-primary-foreground")),
        None::<StyleSpec>,
    ));
    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let resolved = merged.resolve(&theme, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let nid = tx.create();
        tx.set_children(NodeId::ROOT, &[nid]);
        resolved.apply_to_tx(&mut tx, nid);
        tx.commit_into(&mut changes);
        nid
    };

    assert_eq!(store.row::<Layout>(node).padding_left().value(), 12.0);
    assert_eq!(store.row::<Layout>(node).padding_top().value(), 6.0);
    assert_eq!(
        store.row::<Visual>(node).background(),
        nativeview_store::Rgba::from(theme.color(SemanticColor::Primary))
    );
    assert_eq!(
        store.row::<Typography>(node).color(),
        nativeview_store::Rgba::from(theme.color(SemanticColor::PrimaryForeground))
    );
}

#[test]
fn static_vs_themed_classification_and_edge_utilities_are_sound() {
    // Every utility that reads ThemeValues or StyleEnv MUST be classified as themed.
    assert!(tw!("p-4").is_theme_dependent());
    assert!(tw!("size-8").is_theme_dependent());
    assert!(tw!("inset-x-4").is_theme_dependent());
    assert!(tw!("-mt-2").is_theme_dependent());
    assert!(tw!("bg-primary").is_theme_dependent());
    assert!(tw!("bg-primary/0").is_theme_dependent());
    assert!(tw!("bg-primary/100").is_theme_dependent());
    assert!(tw!("rounded-lg").is_theme_dependent());
    assert!(tw!("text-sm").is_theme_dependent());
    assert!(tw!("shadow-md").is_theme_dependent());
    assert!(tw!("p-[1rem]").is_theme_dependent());
    assert!(tw!("border-hairline").is_theme_dependent());
    assert!(tw!("pt-safe").is_theme_dependent());
    assert!(tw!("pb-kb").is_theme_dependent());
    assert!(tw!("dark:bg-black").is_theme_dependent());
    assert!(tw!("light:bg-white").is_theme_dependent());
    assert!(tw!("hc:border-2").is_theme_dependent());
    assert!(tw!("rtl:pl-[8px]").is_theme_dependent());
    assert!(tw!("ltr:pr-[8px]").is_theme_dependent());
    assert!(tw!("ios:p-[8px]").is_theme_dependent());
    assert!(tw!("start-0").is_theme_dependent());
    assert!(tw!("ring-ring").is_theme_dependent());

    // Pure static utilities MUST stay on the static fast path.
    assert!(!tw!("p-0 inset-0 ring-2 ring-offset-2 outline-none -z-10 -rotate-45 truncate bg-red-500/0 text-blue-500/100").is_theme_dependent());

    let env = StyleEnv {
        dpr: 3.0,
        density_scale: 1.5,
        ..StyleEnv::default()
    };
    let theme = ThemeValues::light().with_override(&create_theme! {
        custom {
            "--primary" => "#2563eb",
            "--card-bg" => #f1f5f9,
        }
    });

    // Edge utilities: hairline, ring-2, ring-offset-2, ring-ring, outline-none, -mt-2, -z-10,
    // -rotate-45, bg-primary/0, bg-primary/100, truncate, size-8, inset-0, inset-x-4.
    let s_ring = tw!("border-hairline ring-2 ring-offset-2 ring-ring").resolve(&theme, &env);
    assert!((s_ring.style().border_width - (1.0 / 3.0)).abs() < 1e-4);
    let bb = s_ring.box_borders_value().expect("ring populates BoxBorders");
    assert_eq!(bb.ring_width, 2.0);
    assert_eq!(bb.ring_offset_width, 2.0);
    assert_eq!(bb.ring_color, nativeview_store::Rgba::from(theme.color(SemanticColor::Ring)));

    let s_no_outline = tw!("ring-2 outline-none").resolve(&theme, &env);
    assert_eq!(s_no_outline.style().outline_width, 0.0);
    assert_eq!(s_no_outline.style().outline_style, nativeview_style::BorderStyle::None);
    assert_eq!(s_no_outline.box_borders_value().expect("ring survives outline-none").ring_width, 2.0);

    let s_neg = tw!("-mt-2 -z-10 -rotate-45 truncate size-8 inset-0 inset-x-4").resolve(&theme, &env);
    // -mt-2 with spacing_unit=4 * density_scale=1.5 => -12.0
    assert!((s_neg.layout().margin.top - (-12.0)).abs() < 1e-4);
    assert_eq!(s_neg.style().z_index.map(|z| z.0), Some(-10));
    assert!((s_neg.transform_value().expect("transform").rotate_deg - (-45.0)).abs() < 1e-4);
    assert_eq!(s_neg.white_space, Some(WhiteSpace::NoWrap));
    assert_eq!(s_neg.overflow_value(), Some((Overflow::Hidden, Overflow::Hidden)));
    // size-8 with spacing_unit=4 * density_scale=1.5 => 48.0 x 48.0
    assert_eq!(s_neg.layout().width, Dimension::Points(48.0));
    assert_eq!(s_neg.layout().height, Dimension::Points(48.0));
    // inset-0 sets all 4 to 0, then inset-x-4 overrides left/right to 4 * 4 * 1.5 = 24.0.
    let ext = s_neg.layout_ext().expect("layout_ext");
    assert_eq!(ext.insets.top, Dimension::Points(0.0));
    assert_eq!(ext.insets.bottom, Dimension::Points(0.0));
    assert_eq!(ext.insets.left, Dimension::Points(24.0));
    assert_eq!(ext.insets.right, Dimension::Points(24.0));

    // Alpha boundary modifiers `/0` and `/100`
    let s_a0 = tw!("bg-primary/0").resolve(&theme, &env);
    assert_eq!(s_a0.style().background.a, 0);
    let s_a100 = tw!("bg-primary/100").resolve(&theme, &env);
    assert_eq!(s_a100.style().background, theme.color(SemanticColor::Primary));

    // Runtime `var()` inside `color-mix()` and `light-dark()` in `tw!`
    let dyn_mix = tw!(
        "bg-[color-mix(in_oklab,var(--primary)_80%,transparent)] \
         text-[light-dark(var(--card-bg),#111111)]"
    );
    let s_dyn_light = dyn_mix.resolve(&theme, &env);
    assert_eq!(
        s_dyn_light.style().background,
        ColorRgba::rgba(0x25, 0x63, 0xeb, 204)
    );
    assert_eq!(
        s_dyn_light.style().text_color,
        ColorRgba::rgb(0xf1, 0xf5, 0xf9)
    );
    let dark = ThemeValues::dark().with_override(&create_theme! {
        custom { "--primary" => #60a5fa, "--card-bg" => #f1f5f9 }
    });
    let s_dyn_dark = dyn_mix.resolve(&dark, &env);
    assert_eq!(
        s_dyn_dark.style().background,
        ColorRgba::rgba(0x60, 0xa5, 0xfa, 204)
    );
    assert_eq!(
        s_dyn_dark.style().text_color,
        ColorRgba::rgb(0x11, 0x11, 0x11)
    );
}

#[test]
fn text_transform_lowers_base_state_cn_and_nodestore() {
    use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
    use nativeview_tables::tables::{register_core_tables, TextTransform, Typography};

    register_core_tables();
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let up = tw!("uppercase").resolve(&theme, &env);
    assert_eq!(up.text_transform, Some(TextTransform::Uppercase));
    let low = tw!("lowercase").resolve(&theme, &env);
    assert_eq!(low.text_transform, Some(TextTransform::Lowercase));
    let cap = tw!("capitalize").resolve(&theme, &env);
    assert_eq!(cap.text_transform, Some(TextTransform::Capitalize));
    let norm = tw!("uppercase normal-case").resolve(&theme, &env);
    assert_eq!(norm.text_transform, Some(TextTransform::None));

    // `cn(...)` last-writer-wins composition + `PackedStyle` `RowPatch` write to `NodeStore`.
    let merged = nativeview_style::PackedStyle::from_style(
        cn((tw!("uppercase"), tw!("capitalize"))).resolve(&theme, &env),
    );
    assert!(merged.is_pure_patch());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        merged.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(store.row::<Typography>(node).text_transform(), TextTransform::Capitalize);

    // State variant patch (`hover:uppercase`).
    let hover = tw!("hover:uppercase").resolve(&theme, &env);
    let rules = hover.style_rules_arc().expect("hover rule");
    assert_eq!(rules.len(), 1);
    let mut words = Vec::new();
    assert!(rules[0].patch.patch.write_words(&mut words));
    assert_eq!(
        nativeview_store::RowPatchView::from_validated_words(&words)
            .get_prop(Typography::TEXT_TRANSFORM),
        Some(TextTransform::Uppercase)
    );
}

#[test]
fn transition_and_starting_utilities_lower_and_compose_via_cn() {
    use nativeview_style::TransitionTarget;

    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let s = tw!(
        "transition-colors duration-200 delay-50 ease-out \
         starting:opacity-0 starting:scale-95 starting:translate-x-2 starting:-translate-y-4"
    )
    .resolve(&theme, &env);
    let m = s.motion_style().expect("motion spec attached");
    assert_eq!(m.target, Some(TransitionTarget::Colors));
    assert_eq!(m.duration_ms, Some(nativeview_abi::DurationMs(200)));
    assert_eq!(m.delay_ms, Some(nativeview_abi::DurationMs(50)));
    assert_eq!(m.starting_opacity, Some(0.0));
    assert_eq!(m.starting_scale, Some(0.95));
    assert_eq!(m.starting_translate_x, Some(8.0));
    assert_eq!(m.starting_translate_y, Some(-16.0));

    // Cubic bezier arbitrary easing + `transition-none` override through `cn(...)`.
    let bez = tw!("transition-opacity duration-[0.25s] delay-[100ms] ease-[cubic-bezier(0.2,0.8,0.2,1)]")
        .resolve(&theme, &env);
    let bm = bez.motion_style().expect("bezier motion spec");
    assert_eq!(bm.target, Some(TransitionTarget::Opacity));
    assert_eq!(bm.duration_ms, Some(nativeview_abi::DurationMs(250)));
    assert_eq!(bm.delay_ms, Some(nativeview_abi::DurationMs(100)));

    let overridden = cn((
        tw!("transition-all duration-300 ease-in-out"),
        tw!("transition-none"),
    ))
    .resolve(&theme, &env);
    let om = overridden.motion_style().expect("overridden motion spec");
    assert_eq!(om.target, Some(TransitionTarget::None));
    assert_eq!(om.duration_ms, Some(nativeview_abi::DurationMs(300)));

    // `transition-shape` animates corner radii, corner shapes, and the corner curve.
    let shape = tw!("rounded-xl corner-bevel transition-shape duration-500").resolve(&theme, &env);
    let sm = shape.motion_style().expect("shape motion spec");
    assert_eq!(sm.target, Some(TransitionTarget::Shape));
    assert_eq!(sm.duration_ms, Some(nativeview_abi::DurationMs(500)));
}

#[test]
fn animate_presets_lower_compose_via_cn_and_respect_guards() {
    use nativeview_style::{AnimationPreset, TransitionTarget, TypedStyle};

    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let anim = |spec: StyleSpec, env: &StyleEnv| {
        spec.resolve(&theme, env).motion_style().and_then(|m| m.animation)
    };

    let spec = tw!("animate-spin");
    assert!(!spec.is_theme_dependent(), "`animate-*` takes the static fast path");
    assert_eq!(spec.resolve(&theme, &env), TypedStyle::new().animate_spin());
    assert_eq!(anim(tw!("animate-none"), &env), Some(AnimationPreset::None));
    assert_eq!(anim(tw!("animate-spin"), &env), Some(AnimationPreset::Spin));
    assert_eq!(anim(tw!("animate-pulse"), &env), Some(AnimationPreset::Pulse));
    assert_eq!(anim(tw!("animate-bounce"), &env), Some(AnimationPreset::Bounce));
    assert_eq!(anim(tw!("animate-ping"), &env), Some(AnimationPreset::Ping));

    // Last class in one `tw!` wins; transition fields compose on the same spec.
    let s = tw!("animate-spin transition-opacity duration-200 animate-ping").resolve(&theme, &env);
    let m = s.motion_style().expect("motion spec");
    assert_eq!(m.animation, Some(AnimationPreset::Ping));
    assert_eq!(m.target, Some(TransitionTarget::Opacity));
    assert_eq!(m.duration_ms, Some(nativeview_abi::DurationMs(200)));

    // `animate-none` in a later `cn(...)` layer overrides the merged preset.
    let overridden = cn((tw!("animate-spin duration-700"), tw!("animate-none"))).resolve(&theme, &env);
    let om = overridden.motion_style().expect("overridden motion spec");
    assert_eq!(om.animation, Some(AnimationPreset::None));
    assert_eq!(om.duration_ms, Some(nativeview_abi::DurationMs(700)));
    // A later layer without `animate-*` keeps the earlier preset.
    let kept = cn((tw!("animate-bounce"), tw!("bg-red-500 duration-100"))).resolve(&theme, &env);
    assert_eq!(kept.motion_style().and_then(|m| m.animation), Some(AnimationPreset::Bounce));

    // Platform guards emit base-style builders behind the runtime `if`.
    let guarded = tw!("animate-pulse ios:animate-spin");
    assert_eq!(anim(guarded.clone(), &StyleEnv::new(PlatformKind::Ios)), Some(AnimationPreset::Spin));
    assert_eq!(anim(guarded, &StyleEnv::new(PlatformKind::Macos)), Some(AnimationPreset::Pulse));
    // Color-scheme guards likewise.
    let scheme = tw!("animate-spin dark:animate-none");
    assert_eq!(anim(scheme.clone(), &env), Some(AnimationPreset::Spin));
    let dark = scheme.resolve(&ThemeValues::dark(), &env);
    assert_eq!(dark.motion_style().and_then(|m| m.animation), Some(AnimationPreset::None));
}

#[test]
fn motion_preference_and_direction_guards_lower_cleanly() {
    use nativeview_style::{AnimationPreset, MotionStyleSpec, TransitionTarget};
    use nativeview_tables::media::MediaQuery;

    let theme = ThemeValues::light();
    let env = |is_rtl: bool| StyleEnv { is_rtl, ..StyleEnv::new(PlatformKind::Ios) };
    let safe_q = MediaQuery::EMPTY.and_reduced_motion(false);
    let red_q = MediaQuery::reduced_motion();
    let rule_motion = |spec: &StyleSpec, q: MediaQuery| -> Option<MotionStyleSpec> {
        spec.resolve(&theme, &env(false))
            .style_rules()
            .iter()
            .find(|r| r.predicate.media == Some(q))
            .and_then(|r| r.patch.extension::<MotionStyleSpec>().copied())
    };

    let spin = tw!("animate-spin motion-reduce:animate-none");
    assert!(!spin.is_theme_dependent());
    assert_eq!(spin.resolve(&theme, &env(false)).motion_style().and_then(|m| m.animation), Some(AnimationPreset::Spin));
    assert_eq!(rule_motion(&spin, red_q).and_then(|m| m.animation), Some(AnimationPreset::None));

    let safe = tw!("motion-safe:animate-bounce");
    assert!(!safe.is_theme_dependent());
    assert_eq!(rule_motion(&safe, safe_q).and_then(|m| m.animation), Some(AnimationPreset::Bounce));

    let transition = tw!("transition-colors duration-200 motion-reduce:transition-none");
    assert!(!transition.is_theme_dependent());
    let base = transition.resolve(&theme, &env(false)).motion_style().copied().expect("base");
    assert_eq!((base.target, base.duration_ms), (Some(TransitionTarget::Colors), Some(nativeview_abi::DurationMs(200))));
    assert_eq!(rule_motion(&transition, red_q).and_then(|m| m.target), Some(TransitionTarget::None));

    let timing = tw!("transition-opacity motion-safe:duration-500 motion-reduce:duration-0");
    assert_eq!(rule_motion(&timing, safe_q).and_then(|m| m.duration_ms), Some(nativeview_abi::DurationMs(500)));
    assert_eq!(rule_motion(&timing, red_q).and_then(|m| m.duration_ms), Some(nativeview_abi::DurationMs(0)));

    let rtl = tw!("rtl:animate-spin");
    assert_eq!(rtl.resolve(&theme, &env(true)).motion_style().and_then(|m| m.animation), Some(AnimationPreset::Spin));
    assert_eq!(rtl.resolve(&theme, &env(false)).motion_style().and_then(|m| m.animation), None);

    let layered = cn((tw!("animate-ping"), tw!("motion-reduce:animate-none")));
    assert_eq!(layered.resolve(&theme, &env(false)).motion_style().and_then(|m| m.animation), Some(AnimationPreset::Ping));
    assert_eq!(rule_motion(&layered, red_q).and_then(|m| m.animation), Some(AnimationPreset::None));

    let mixed = tw!("animate-pulse motion-reduce:animate-none motion-reduce:opacity-50");
    let s = mixed.resolve(&theme, &env(false));
    let r = s.style_rules().iter().find(|r| r.predicate.media == Some(red_q)).expect("rule");
    assert_eq!(r.patch.extension::<MotionStyleSpec>().and_then(|m| m.animation), Some(AnimationPreset::None));
    assert_eq!(r.patch.patch.get_prop(nativeview_tables::tables::Visual::OPACITY), Some(0.5));
}

#[test]
fn semantic_color_with_animate_preset_stays_store_semantic() {
    use nativeview_style::{AnimationPreset, TypedStyle};

    let spec = tw!("bg-surface animate-spin");
    assert!(spec.is_pure_semantic(), "{spec:?}");
    let env = StyleEnv::default();
    let light = spec.resolve(&ThemeValues::light(), &env);
    assert_eq!(light.motion_style().and_then(|m| m.animation), Some(AnimationPreset::Spin));
    assert_eq!(light, tw!("bg-surface").resolve(&ThemeValues::light(), &env).animate_spin());
    assert_ne!(light, TypedStyle::new().animate_spin(), "semantic background must resolve");
    let dark = spec.resolve(&ThemeValues::dark(), &env);
    assert_eq!(dark.motion_style().and_then(|m| m.animation), Some(AnimationPreset::Spin));
}

#[test]
fn tw_3d_transform_utilities_lower_to_typed_style_and_state_rules() {
    use nativeview_tables::tables::{BackfaceVisibility, Transform, TransformStyle};

    let spec = tw!(
        "perspective-midrange perspective-origin-top-left transform-3d rotate-x-15 -rotate-y-180 translate-z-4 backface-hidden hover:rotate-y-0"
    );
    let resolved = spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    let tf = resolved.transform_value().expect("3D transform must be set");
    assert_eq!(tf.perspective, 800.0);
    assert_eq!(tf.perspective_origin_x, 0.0);
    assert_eq!(tf.perspective_origin_y, 0.0);
    assert_eq!(tf.transform_style, TransformStyle::Preserve3d);
    assert_eq!(tf.rotate_x, 15.0);
    assert_eq!(tf.rotate_y, -180.0);
    assert_eq!(tf.translate_z, 16.0);
    assert_eq!(tf.backface_visibility, BackfaceVisibility::Hidden);

    let rules = resolved.style_rules_arc().expect("hover state rule");
    assert_eq!(rules.len(), 1);
    let mut words = Vec::new();
    assert!(nativeview_store::FlatResource::write_words(&rules[0].patch.patch, &mut words));
    let pv = nativeview_store::RowPatchView::from_words(&words).unwrap();
    assert_eq!(pv.get_prop(Transform::ROTATE_Y), Some(0.0));
}

#[test]
fn tw_scroll_snap_utilities_lower_and_apply_to_scroll_and_layout() {
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::tables::{
        Layout, Scroll, ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness,
    };

    let container = tw!("overflow-x-auto snap-x snap-mandatory scroll-px-4 scroll-pt-2")
        .resolve(&ThemeValues::light(), &StyleEnv::default());
    let item = tw!("snap-center snap-always")
        .resolve(&ThemeValues::light(), &StyleEnv::default());
    let prox = tw!("overflow-y-auto snap-y snap-proximity scroll-p-3")
        .resolve(&ThemeValues::light(), &StyleEnv::default());
    let none_item = tw!("snap-align-none snap-normal")
        .resolve(&ThemeValues::light(), &StyleEnv::default());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (c_id, i_id, p_id) = {
        let mut tx = store.tx();
        let c = tx.create();
        let i = tx.create();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[c, p]);
        tx.set_children(c, &[i]);
        container.apply_to_tx(&mut tx, c);
        item.apply_to_tx(&mut tx, i);
        prox.apply_to_tx(&mut tx, p);
        tx.commit_into(&mut changes);
        (c, i, p)
    };

    let sc = store.row::<Scroll>(c_id);
    assert_eq!((sc.scroll_snap_axis(), sc.scroll_snap_strictness()), (ScrollSnapAxis::X, ScrollSnapStrictness::Mandatory));
    assert_eq!((sc.scroll_padding_left(), sc.scroll_padding_right(), sc.scroll_padding_top(), sc.scroll_padding_bottom()), (16, 16, 8, 0));
    let lay = store.row::<Layout>(i_id);
    assert_eq!((lay.scroll_snap_align(), lay.scroll_snap_stop()), (ScrollSnapAlign::Center, ScrollSnapStop::Always));
    let sp = store.row::<Scroll>(p_id);
    assert_eq!((sp.scroll_snap_axis(), sp.scroll_snap_strictness()), (ScrollSnapAxis::Y, ScrollSnapStrictness::Proximity));
    assert_eq!((sp.scroll_padding_top(), sp.scroll_padding_bottom()), (12, 12));
    {
        let mut tx = store.tx();
        none_item.apply_to_tx(&mut tx, i_id);
        tx.commit_into(&mut changes);
    }
    let lay2 = store.row::<Layout>(i_id);
    assert_eq!((lay2.scroll_snap_align(), lay2.scroll_snap_stop()), (ScrollSnapAlign::None, ScrollSnapStop::Normal));
}
