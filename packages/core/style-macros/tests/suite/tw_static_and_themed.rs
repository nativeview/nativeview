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
    assert_eq!(s.is_group, Some(true));
    assert_eq!(s.container_name.as_deref(), Some("card"));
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
    assert_eq!(s.style().outline_color, ColorRgba::rgb(0xef, 0x44, 0x44));
    assert_eq!(s.style().outline_offset, 2.0);
    assert_eq!(s.style().font_size, 15.0);
    assert_eq!(s.font_weight, Some(700));
    assert_eq!(s.font_style, Some(FontStyle::Italic));
    assert_eq!(s.text_align, Some(TextAlign::Center));
    assert_eq!(s.text_decoration, Some(TextDecoration::UNDERLINE));
    assert_eq!(s.white_space, Some(WhiteSpace::NoWrap));
    assert_eq!(s.overflow_wrap, Some(OverflowWrap::BreakWord));
    assert_eq!(s.user_select, Some(UserSelect::None));
    assert!((s.style().opacity - 0.75).abs() < 1e-5);
    assert_eq!(s.box_shadows.as_deref().map(<[_]>::len), Some(0));
    assert_eq!(s.overflow_value(), Some((Overflow::Hidden, Overflow::Hidden)));
    assert_eq!(s.overscroll_behavior_x, Some(OverscrollBehavior::Contain));
    assert_eq!(s.cursor, Some(CursorKind::Pointer));
    assert_eq!(s.pointer_events, Some(PointerEvents::None));
    assert_eq!(s.touch_action, Some(TouchAction::PAN_Y));
    let tf = s.transform.expect("transform set");
    assert!((tf.scale_x - 0.5).abs() < 1e-5);
    assert!((tf.scale_y - 1.5).abs() < 1e-5);
    assert!((tf.rotate_deg - 45.0).abs() < 1e-5);
    assert!((tf.translate_x - 10.0).abs() < 1e-5);
    assert!((tf.translate_y - 20.0).abs() < 1e-5);
    assert_eq!((tf.origin_x, tf.origin_y), (0.0, 0.0));
    assert_eq!(s.isolation, Some(Isolation::Isolate));
    assert_eq!(s.visibility, Some(Visibility::Hidden));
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
    assert_eq!(s.font_family.as_deref(), Some(theme.font_mono.as_ref()));
    assert_eq!(s.box_shadows.as_deref().map(<[_]>::len), Some(theme.shadow(SemanticShadow::Md).len()));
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
