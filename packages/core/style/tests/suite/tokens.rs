//! Comprehensive tests for Slice S1: OKLab/sRGB color mixing, open semantic token contract,
//! WCAG contrast verification on `ThemeValues` presets, `ThemeOverride`, `ColorExpr`/`LengthExpr`,
//! `PackedStyle`, `StyleSpec`/`StyleList`/`cn`, `SlotRecipe`, `ThemeStyleCache`, and `CountingAlloc`
//! zero-allocation proofs.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexDirection, FlexJustify};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_style::color::{mix_oklab, mix_srgb, scale_alpha, wcag_contrast, Oklch};
use nativeview_style::tokens::{
    ColorExpr, ColorRef, LengthExpr, PlatformKind, SafeAreaEdge, SemanticColor, SemanticRadius,
    SemanticShadow, SemanticTextSize, StyleEnv, ThemeOverride, ThemeValues, TokenId, TokenValue,
};
use nativeview_style::{
    cn, IntoStyleSpec, PackedStyle, SlotRecipe, StyleList, StyleSpec, ThemeStyleCache, TypedStyle,
};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    register_core_tables, BoxShadow, Direction, Display, GridItem, Interaction, Layout, Overflow,
    PointerEvents, Responsive, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::measure_allocs;

#[test]
fn color_mix_oklab_srgb_and_scale_alpha_edge_cases() {
    let red = ColorRgba::rgb(255, 0, 0);
    let blue = ColorRgba::rgb(0, 0, 255);
    let white = ColorRgba::WHITE;
    let black = ColorRgba::BLACK;

    // Boundary weights return exact endpoints.
    assert_eq!(mix_oklab(red, blue, 1.0), red);
    assert_eq!(mix_oklab(red, blue, 0.0), blue);
    assert_eq!(mix_srgb(red, blue, 1.0), red);
    assert_eq!(mix_srgb(red, blue, 0.0), blue);

    // Out-of-range ratios clamp cleanly; NaN falls back to 0.5.
    assert_eq!(mix_oklab(red, blue, 5.0), red);
    assert_eq!(mix_oklab(red, blue, -2.0), blue);
    assert_eq!(mix_oklab(white, black, f32::NAN), mix_oklab(white, black, 0.5));
    assert_eq!(mix_srgb(white, black, f32::NAN), ColorRgba::rgba(128, 128, 128, 255));

    // OKLab midpoint between white and black is perceptually brighter than 0x80 (~#636363 -> sRGB ~0x63..0x65 in linear? No: L=0.5 in OKLab is ~#636363, linear ~0.125 -> sRGB ~99).
    let oklab_mid = mix_oklab(white, black, 0.5);
    assert_eq!(oklab_mid.a, 255);
    assert_eq!(oklab_mid.r, oklab_mid.g);
    assert_eq!(oklab_mid.g, oklab_mid.b);
    assert!((96..=103).contains(&oklab_mid.r), "expected OKLab L=0.5 gray ~99, got {}", oklab_mid.r);

    // Premultiplied alpha: mixing opaque color with TRANSPARENT preserves exact RGB and scales alpha.
    let mix_trans_oklab = mix_oklab(red, ColorRgba::TRANSPARENT, 0.8);
    assert_eq!((mix_trans_oklab.r, mix_trans_oklab.g, mix_trans_oklab.b), (255, 0, 0));
    assert_eq!(mix_trans_oklab.a, 204);

    let mix_trans_srgb = mix_srgb(red, ColorRgba::TRANSPARENT, 0.25);
    assert_eq!((mix_trans_srgb.r, mix_trans_srgb.g, mix_trans_srgb.b), (255, 0, 0));
    assert_eq!(mix_trans_srgb.a, 64);

    // Mixing two transparent colors yields TRANSPARENT.
    assert_eq!(mix_oklab(ColorRgba::TRANSPARENT, ColorRgba::TRANSPARENT, 0.5), ColorRgba::TRANSPARENT);
    assert_eq!(mix_srgb(ColorRgba::TRANSPARENT, ColorRgba::TRANSPARENT, 0.5), ColorRgba::TRANSPARENT);

    // Premultiplied weighting when both operands have different alphas.
    let semi_red = ColorRgba::rgba(255, 0, 0, 200);
    let faint_blue = ColorRgba::rgba(0, 0, 255, 50);
    let weighted = mix_srgb(semi_red, faint_blue, 0.5);
    // alpha_out = 0.5*(200+50)/255 = 125/255; r = 200/250 * 255 = 204, b = 50/250 * 255 = 51.
    assert_eq!(weighted, ColorRgba::rgba(204, 0, 51, 125));

    // scale_alpha handles normal, chained, clamped, and non-finite inputs.
    assert_eq!(scale_alpha(red, 0.5), ColorRgba::rgba(255, 0, 0, 128));
    assert_eq!(scale_alpha(ColorRgba::rgba(10, 20, 30, 200), 0.5), ColorRgba::rgba(10, 20, 30, 100));
    assert_eq!(scale_alpha(red, 0.0), ColorRgba::rgba(255, 0, 0, 0));
    assert_eq!(scale_alpha(red, -1.0), ColorRgba::rgba(255, 0, 0, 0));
    assert_eq!(scale_alpha(red, f32::NAN), ColorRgba::rgba(255, 0, 0, 0));
    assert_eq!(scale_alpha(red, f32::INFINITY), ColorRgba::rgba(255, 0, 0, 0));
    assert_eq!(scale_alpha(ColorRgba::rgba(10, 20, 30, 200), 2.0), ColorRgba::rgba(10, 20, 30, 200));
}

#[test]
fn semantic_enums_roundtrip_and_token_ids_are_unique() {
    let mut ids = std::collections::BTreeSet::new();
    for (idx, role) in SemanticColor::ALL.iter().enumerate() {
        assert_eq!(role.index(), idx);
        let name = role.as_str();
        assert_eq!(SemanticColor::from_name(name), Some(*role), "kebab roundtrip for {name}");
        let snake = name.replace('-', "_");
        assert_eq!(SemanticColor::from_name(&snake), Some(*role), "snake roundtrip for {snake}");
        assert!(ids.insert(role.token_id()), "duplicate TokenId for {name}");
    }
    assert_eq!(SemanticColor::from_name("does-not-exist"), None);

    for (idx, r) in SemanticRadius::ALL.iter().enumerate() {
        assert_eq!(r.index(), idx);
        assert_eq!(SemanticRadius::from_name(r.as_str()), Some(*r));
    }
    for (idx, s) in SemanticTextSize::ALL.iter().enumerate() {
        assert_eq!(s.index(), idx);
        assert_eq!(SemanticTextSize::from_name(s.as_str()), Some(*s));
    }
    for (idx, sh) in SemanticShadow::ALL.iter().enumerate() {
        assert_eq!(sh.index(), idx);
        assert_eq!(SemanticShadow::from_name(sh.as_str()), Some(*sh));
    }
    let clockwise = [SafeAreaEdge::Top, SafeAreaEdge::Right, SafeAreaEdge::Bottom, SafeAreaEdge::Left];
    for (idx, edge) in clockwise.iter().enumerate() {
        assert_eq!(edge.index(), idx);
        assert_eq!(SafeAreaEdge::from_name(edge.as_str()), Some(*edge));
    }
    for p in PlatformKind::ALL {
        assert_eq!(PlatformKind::from_name(p.as_str()), Some(p));
    }
    assert!(PlatformKind::Ios.is_mobile() && PlatformKind::Ios.is_apple() && !PlatformKind::Ios.is_desktop());
    assert!(PlatformKind::Android.is_mobile() && !PlatformKind::Android.is_apple());
    assert!(PlatformKind::Macos.is_desktop() && PlatformKind::Macos.is_apple());
    assert!(PlatformKind::Windows.is_desktop() && !PlatformKind::Windows.is_apple());
    assert!(PlatformKind::Linux.is_desktop());
    assert!(!PlatformKind::Web.is_desktop() && !PlatformKind::Web.is_mobile());
    assert!(PlatformKind::Tv.is_apple() && !PlatformKind::Tv.is_mobile());
}

#[test]
fn theme_presets_meet_wcag_contrast_invariants() {
    let presets = [
        ("light", ThemeValues::light(), 4.5, 3.0),
        ("dark", ThemeValues::dark(), 4.5, 3.0),
        ("hc_light", ThemeValues::high_contrast_light(), 7.0, 4.5),
        ("hc_dark", ThemeValues::high_contrast_dark(), 7.0, 4.5),
    ];

    let text_pairs = [
        (SemanticColor::Background, SemanticColor::Foreground),
        (SemanticColor::Surface, SemanticColor::SurfaceForeground),
        (SemanticColor::Card, SemanticColor::CardForeground),
        (SemanticColor::Popover, SemanticColor::PopoverForeground),
        (SemanticColor::Muted, SemanticColor::MutedForeground),
        (SemanticColor::Subtle, SemanticColor::SubtleForeground),
        (SemanticColor::Primary, SemanticColor::PrimaryForeground),
        (SemanticColor::Secondary, SemanticColor::SecondaryForeground),
        (SemanticColor::Accent, SemanticColor::AccentForeground),
        (SemanticColor::Destructive, SemanticColor::DestructiveForeground),
        (SemanticColor::Success, SemanticColor::SuccessForeground),
        (SemanticColor::SuccessSubtle, SemanticColor::SuccessText),
        (SemanticColor::Warning, SemanticColor::WarningForeground),
        (SemanticColor::WarningSubtle, SemanticColor::WarningText),
        (SemanticColor::Info, SemanticColor::InfoForeground),
        (SemanticColor::InfoSubtle, SemanticColor::InfoText),
    ];

    for (name, theme, min_text, min_ui) in &presets {
        for (bg_role, fg_role) in text_pairs {
            let ratio = wcag_contrast(theme.color(fg_role), theme.color(bg_role));
            assert!(
                ratio >= *min_text,
                "{name}: contrast({:?} on {:?}) = {ratio:.2} < {min_text:.1}",
                fg_role,
                bg_role
            );
        }
        let border_ratio = wcag_contrast(
            theme.color(SemanticColor::BorderStrong),
            theme.color(SemanticColor::Background),
        );
        assert!(
            border_ratio >= *min_ui,
            "{name}: BorderStrong contrast on Background = {border_ratio:.2} < {min_ui:.1}"
        );
        let ring_ratio = wcag_contrast(
            theme.color(SemanticColor::Ring),
            theme.color(SemanticColor::Background),
        );
        assert!(
            ring_ratio >= *min_ui,
            "{name}: Ring contrast on Background = {ring_ratio:.2} < {min_ui:.1}"
        );
    }
}

#[test]
fn theme_override_inherits_unset_tokens_and_allocates_unique_epochs() {
    const SIDEBAR: TokenId = TokenId::of("studio.sidebar");
    const RAIL_W: TokenId = TokenId::of("studio.rail_width");
    const ACCENT_CUSTOM: TokenId = TokenId::of("studio.xray");

    let base = ThemeValues::light();
    let custom_bg = Oklch::new(0.12, 0.015, 260.0).to_srgb();
    let sidebar_c = Oklch::new(0.18, 0.015, 260.0).to_srgb();

    let ov1 = ThemeOverride::new()
        .dark(true)
        .base_radius(10.0)
        .radius(SemanticRadius::Sm, 5.0)
        .color(SemanticColor::Background, custom_bg)
        .custom_color(SIDEBAR, sidebar_c)
        .custom_length(RAIL_W, 240.0);

    let derived1 = base.with_override(&ov1);
    assert!(derived1.is_dark);
    assert_eq!(derived1.color(SemanticColor::Background), custom_bg);
    // Unset color inherits from parent.
    assert_eq!(derived1.color(SemanticColor::Primary), base.color(SemanticColor::Primary));
    // base_radius recomputed Lg/Xl while explicit Sm override wins.
    assert_eq!(derived1.radius(SemanticRadius::Lg), 10.0);
    assert_eq!(derived1.radius(SemanticRadius::Xl), 14.0);
    assert_eq!(derived1.radius(SemanticRadius::Sm), 5.0);
    assert_eq!(derived1.custom_color(SIDEBAR), Some(sidebar_c));
    assert_eq!(derived1.custom_length(RAIL_W), Some(240.0));
    assert_eq!(derived1.custom_color(RAIL_W), None);

    // Chained override preserves earlier custom tokens while adding new ones.
    let ov2 = ThemeOverride::new()
        .custom_color(ACCENT_CUSTOM, ColorRgba::rgb(10, 20, 30))
        .custom(TokenId::of("studio.font"), TokenValue::FontFamily("Inter".into()));
    let derived2 = derived1.with_override(&ov2);
    assert_eq!(derived2.custom_color(SIDEBAR), Some(sidebar_c));
    assert_eq!(derived2.custom_color(ACCENT_CUSTOM), Some(ColorRgba::rgb(10, 20, 30)));
    assert_eq!(
        derived2.custom_token(TokenId::of("studio.font")),
        Some(&TokenValue::FontFamily("Inter".into()))
    );
    assert_ne!(derived1.epoch, base.epoch);
    assert_ne!(derived2.epoch, derived1.epoch);

    // Two distinct overrides from the same base get distinct epochs (no cache collision).
    let sibling = base.with_override(&ThemeOverride::new().color(SemanticColor::Primary, ColorRgba::rgb(1, 2, 3)));
    assert_ne!(sibling.epoch, derived1.epoch);
    assert_ne!(sibling.epoch, ThemeValues::dark().epoch);
}

#[test]
fn color_and_length_expressions_resolve_all_variants() {
    const CUSTOM_C: TokenId = TokenId::of("app.brand");
    const CUSTOM_LEN: TokenId = TokenId::of("app.rail");
    const MISSING: TokenId = TokenId::of("app.missing");

    let light = ThemeValues::light().with_override(
        &ThemeOverride::new()
            .custom_color(CUSTOM_C, ColorRgba::rgb(12, 34, 56))
            .custom_length(CUSTOM_LEN, 280.0),
    );
    let dark = ThemeValues::dark();

    assert!(!ColorRef::Fixed(ColorRgba::WHITE).is_theme_dependent());
    assert!(ColorRef::Semantic(SemanticColor::Primary).is_theme_dependent());

    let ld = ColorRef::light_dark(ColorRgba::rgb(10, 10, 10), ColorRgba::rgb(240, 240, 240));
    assert_eq!(ld.resolve(&light), ColorRgba::rgb(10, 10, 10));
    assert_eq!(ld.resolve(&dark), ColorRgba::rgb(240, 240, 240));

    let custom_hit = ColorRef::custom(CUSTOM_C, ColorRgba::BLACK);
    let custom_miss = ColorRef::custom(MISSING, ColorRgba::rgb(99, 88, 77));
    assert_eq!(custom_hit.resolve(&light), ColorRgba::rgb(12, 34, 56));
    assert_eq!(custom_miss.resolve(&light), ColorRgba::rgb(99, 88, 77));

    let alpha_expr = ColorRef::Semantic(SemanticColor::Primary).alpha(0.5);
    assert_eq!(alpha_expr.resolve(&light).a, 128);
    assert_eq!(alpha_expr.alpha(0.5).resolve(&light).a, 64);

    let mixed = ColorRef::Semantic(SemanticColor::Primary).mix(ColorRef::Fixed(ColorRgba::WHITE), 0.75);
    assert_eq!(
        mixed.resolve(&light),
        mix_oklab(light.color(SemanticColor::Primary), ColorRgba::WHITE, 0.75)
    );
    let mixed_srgb = ColorRef::Fixed(ColorRgba::BLACK).mix_srgb(ColorRef::Fixed(ColorRgba::WHITE), 0.5);
    assert_eq!(mixed_srgb.resolve(&light), ColorRgba::rgba(128, 128, 128, 255));
    assert_eq!(mixed_srgb.alpha(0.5).resolve(&light), ColorRgba::rgba(128, 128, 128, 128));
    assert_eq!(
        mixed.alpha(0.5).resolve(&light),
        scale_alpha(mix_oklab(light.color(SemanticColor::Primary), ColorRgba::WHITE, 0.75), 0.5)
    );

    let env = StyleEnv {
        platform: PlatformKind::Ios,
        is_rtl: false,
        safe_insets: [47.0, 0.0, 34.0, 0.0],
        keyboard_bottom: 312.0,
        dpr: 3.0,
        text_scale: 1.25,
        density_scale: 0.8,
        reduced_motion: true,
        coarse_pointer: true,
    };

    assert_eq!(LengthExpr::Px(12.0).resolve_px(&light, &env), 12.0);
    assert_eq!(LengthExpr::Px(f32::NAN).resolve_px(&light, &env), 0.0);
    assert_eq!(LengthExpr::Pct(50.0).resolve_dimension(&light, &env), Dimension::Percent(50.0));
    assert!((LengthExpr::Rem(1.5).resolve_px(&light, &env) - 30.0).abs() < 1e-4);
    assert!((LengthExpr::SpaceStep(4.0).resolve_px(&light, &env) - 12.8).abs() < 1e-4);
    assert_eq!(LengthExpr::Radius(SemanticRadius::Lg).resolve_px(&light, &env), 8.0);
    assert!((LengthExpr::TextSize(SemanticTextSize::Sm).resolve_px(&light, &env) - 17.5).abs() < 1e-4);
    assert_eq!(LengthExpr::SafeArea(SafeAreaEdge::Top).resolve_px(&light, &env), 47.0);
    assert_eq!(LengthExpr::SafeArea(SafeAreaEdge::Bottom).resolve_px(&light, &env), 34.0);
    assert_eq!(LengthExpr::KeyboardBottom.resolve_px(&light, &env), 312.0);
    assert!((LengthExpr::Hairline.resolve_px(&light, &env) - (1.0 / 3.0)).abs() < 1e-5);
    assert_eq!(
        LengthExpr::Custom { id: CUSTOM_LEN, fallback_px: 100.0 }.resolve_px(&light, &env),
        280.0
    );
    assert_eq!(
        LengthExpr::Custom { id: MISSING, fallback_px: 100.0 }.resolve_px(&light, &env),
        100.0
    );
    assert_eq!(
        LengthExpr::CalcAdd { base_safe: SafeAreaEdge::Top, offset_px: 12.0 }.resolve_px(&light, &env),
        59.0
    );

    // StyleEnv::env_hash canonicalizes -0.0 and NaN, and changes when any field changes.
    let env_neg_zero = StyleEnv {
        safe_insets: [-0.0, f32::NAN, -5.0, 0.0],
        ..StyleEnv::default()
    };
    assert_eq!(env_neg_zero.env_hash(), StyleEnv::default().env_hash());
    let env_rtl = StyleEnv {
        is_rtl: true,
        ..StyleEnv::default()
    };
    assert_ne!(env_rtl.env_hash(), StyleEnv::default().env_hash());
}

#[test]
fn packed_style_matches_typed_style_rows_and_ring_maps_to_outline() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (n_typed, n_packed) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };

    let rich_scalar = TypedStyle::row()
        .width_px(240.0)
        .height_px(48.0)
        .padding_xy(16.0, 8.0)
        .gap(12.0)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::SpaceBetween)
        .display(Display::Flex)
        .direction(nativeview_tables::layout_ext::LayoutDirection::Rtl)
        .grid_column_span(2)
        .bg(ColorRgba::rgb(24, 24, 27))
        .border(1.0, ColorRgba::rgb(63, 63, 70))
        .radius(8.0)
        .outline(2.0, ColorRgba::rgb(59, 130, 246))
        .outline_offset(2.0)
        .opacity(0.95)
        .overflow(Overflow::Hidden)
        .color(ColorRgba::WHITE)
        .font_size(14.0)
        .font_weight(600)
        .transform(Transform2D::translate(4.0, -2.0))
        .cursor(CursorKind::Pointer)
        .pointer_events(PointerEvents::Auto)
        .group()
        .show_on(MediaQuery::expanded());

    let packed = PackedStyle::new_arc(rich_scalar.clone());
    assert!(packed.is_pure_patch());

    {
        let mut tx = store.tx();
        rich_scalar.apply_to_tx(&mut tx, n_typed);
        packed.apply_to_tx(&mut tx, n_packed);
        tx.commit_into(&mut changes);
    }

    // Verify exact row parity across all 7 touched core tables.
    assert_eq!(store.row::<Layout>(n_typed).width(), store.row::<Layout>(n_packed).width());
    assert_eq!(store.row::<Layout>(n_typed).flex_direction(), FlexDirection::Row);
    assert_eq!(store.row::<Layout>(n_packed).flex_direction(), FlexDirection::Row);
    assert_eq!(store.row::<Layout>(n_packed).direction(), Direction::Rtl);
    assert_eq!(store.row::<GridItem>(n_typed).column_end(), store.row::<GridItem>(n_packed).column_end());
    assert_eq!(store.row::<Visual>(n_packed).background(), Rgba::rgb(24, 24, 27));
    assert_eq!(store.row::<Visual>(n_packed).outline_width(), 2.0);
    assert_eq!(store.row::<Visual>(n_packed).outline_offset(), 2.0);
    assert_eq!(store.row::<Visual>(n_packed).outline_color(), Rgba::rgb(59, 130, 246));
    assert_eq!(store.row::<Typography>(n_packed).font_size(), 14.0);
    assert_eq!(store.row::<Typography>(n_packed).font_weight(), 600);
    assert_eq!(store.row::<Transform>(n_packed).translate_x(), 4.0);
    assert!(store.row::<Interaction>(n_packed).is_group());
    assert_eq!(store.row::<Interaction>(n_packed).cursor(), CursorKind::Pointer);
    assert_eq!(
        store.row::<Responsive>(n_typed).show_on_widths(),
        store.row::<Responsive>(n_packed).show_on_widths()
    );

    // Decoupled ring lives on BoxBorders without colliding with outline; ring_none zeroes ring only.
    let with_ring = rich_scalar
        .clone()
        .ring(3.0, ColorRgba::rgb(14, 165, 233))
        .ring_offset(2.0)
        .ring_offset_color(ColorRgba::WHITE)
        .ring_inset(true);
    let bb = with_ring.box_borders_value().expect("ring populates BoxBorders");
    assert_eq!(bb.ring_width, 3.0);
    assert_eq!(bb.ring_offset_width, 2.0);
    assert!(bb.ring_inset);
    assert_eq!(with_ring.style().outline_width, 2.0, "ring must not clobber outline");

    let cleared = with_ring.ring_none();
    assert_eq!(cleared.style().outline_width, 2.0, "ring_none must not clobber outline");
    let cleared_bb = cleared.box_borders_value().expect("ring_none stages cleared BoxBorders");
    assert_eq!(cleared_bb.ring_width, 0.0);
    assert_eq!(cleared_bb.ring_offset_width, 0.0);
    assert!(!cleared_bb.ring_inset);

    let with_rules = TypedStyle::new()
        .box_shadows([BoxShadow::new(0.0, 2.0, 4.0, Rgba::BLACK)])
        .on_focus_visible_with(|p| p.ring(2.0, ColorRgba::rgb(14, 165, 233)).ring_offset(2.0));
    let packed_rules = PackedStyle::new_arc(with_rules);
    assert!(!packed_rules.is_pure_patch());

    // Arc::ptr_eq diff skip returns false without touching the store; switching to another
    // PackedStyle diff-clears removed properties (e.g. ring/outline).
    let plain = PackedStyle::new_arc(TypedStyle::new().bg(ColorRgba::WHITE));
    {
        let mut tx = store.tx();
        assert!(!PackedStyle::apply_arc_with_prev(
            &packed,
            Some(&packed),
            &mut tx,
            n_packed,
            None,
        ));
        assert!(PackedStyle::apply_arc_with_prev(
            &plain,
            Some(&packed),
            &mut tx,
            n_packed,
            None,
        ));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(n_packed).outline_width(), 0.0);
    assert_eq!(store.row::<Visual>(n_packed).background(), Rgba::WHITE);
}

#[test]
fn style_spec_is_compact_and_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<StyleSpec>();
    assert_send_sync::<PackedStyle>();
    assert_send_sync::<ThemeValues>();
    assert!(
        core::mem::size_of::<StyleSpec>() <= 32,
        "StyleSpec should remain compact (<= 32B), got {}B",
        core::mem::size_of::<StyleSpec>()
    );
}

#[test]
fn style_spec_cn_tuple_merging_slot_recipe_and_theme_cache() {
    let light = ThemeValues::light();
    let dark = ThemeValues::dark();
    let env = StyleEnv::default();

    // Static tuple merge stays non-theme-dependent and follows last-writer-wins.
    let static_spec = cn((
        TypedStyle::row().padding(8.0).bg(ColorRgba::BLACK),
        None::<TypedStyle>,
        Some(TypedStyle::new().padding(16.0)),
        TypedStyle::new().radius(6.0),
    ));
    assert!(!static_spec.is_theme_dependent());
    let resolved_static = static_spec.resolve(&light, &env);
    assert_eq!(resolved_static.layout().padding.top, 16.0);
    assert_eq!(resolved_static.style().background, ColorRgba::BLACK);
    assert_eq!(resolved_static.style().border_radius, 6.0);

    // Mixing static + themed produces a dynamic spec that re-resolves on theme switch.
    fn card_theme(theme: &ThemeValues, _env: &StyleEnv) -> TypedStyle {
        TypedStyle::new()
            .bg(theme.color(SemanticColor::Card))
            .color(theme.color(SemanticColor::CardForeground))
    }
    let themed = StyleSpec::Themed {
        id: TokenId::of("test.card").raw(),
        resolve: card_theme,
    };
    let composed = cn((
        TypedStyle::col().gap(8.0),
        themed.clone(),
        Some(TypedStyle::new().radius(12.0)),
        None::<StyleSpec>,
        TypedStyle::new().padding(12.0),
        TypedStyle::new().opacity(0.9),
    ));
    assert!(composed.is_theme_dependent());
    let on_light = composed.resolve(&light, &env);
    let on_dark = composed.resolve(&dark, &env);
    assert_eq!(on_light.style().background, light.color(SemanticColor::Card));
    assert_eq!(on_dark.style().background, dark.color(SemanticColor::Card));
    assert_eq!(on_dark.style().border_radius, 12.0);
    assert_eq!(on_dark.layout().gap, 8.0);

    // StyleList push / push_if ergonomics.
    let list = StyleList::new()
        .push(TypedStyle::row().padding(4.0))
        .push_if(false, || TypedStyle::new().padding(99.0))
        .push_if(true, || TypedStyle::new().gap(6.0));
    assert_eq!(list.resolve(&light, &env).layout().padding.top, 4.0);
    assert_eq!(list.resolve(&light, &env).layout().gap, 6.0);

    // SlotRecipe trait ergonomics.
    struct DemoRecipe;
    #[derive(Default)]
    struct DemoVariants {
        large: bool,
    }
    struct DemoSlots {
        root: StyleSpec,
        label: StyleSpec,
    }
    impl SlotRecipe for DemoRecipe {
        type Slots = DemoSlots;
        type Variants = DemoVariants;
        const SLOT_NAMES: &'static [&'static str] = &["root", "label"];
        fn resolve_slots(&self, v: &DemoVariants) -> DemoSlots {
            DemoSlots {
                root: cn((
                    TypedStyle::row().padding(8.0),
                    v.large.then(|| TypedStyle::new().padding(16.0)),
                )),
                label: TypedStyle::new().font_size(if v.large { 16.0 } else { 13.0 }).into_style_spec(),
            }
        }
    }
    let defaults = DemoRecipe.default_slots();
    assert_eq!(defaults.root.resolve(&light, &env).layout().padding.top, 8.0);
    assert_eq!(defaults.label.resolve(&light, &env).style().font_size, 13.0);
    let large = DemoRecipe.resolve_slots(&DemoVariants { large: true });
    assert_eq!(large.root.resolve(&light, &env).layout().padding.top, 16.0);

    // ThemeStyleCache: hits share Arc::ptr_eq, epoch/env shifts recompute, capacity stays bounded.
    let cache = ThemeStyleCache::with_capacity(2);
    let a = themed.resolve_cached(&cache, &light, &env);
    let b = themed.resolve_cached(&cache, &light, &env);
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(cache.len(), 1);

    let c = themed.resolve_cached(&cache, &dark, &env);
    assert!(!Arc::ptr_eq(&a, &c));
    assert_eq!(cache.len(), 2);

    // Inserting a third entry at capacity 2 evicts stale epoch (light) before clearing.
    let mut env2 = env;
    env2.dpr = 2.0;
    let d = themed.resolve_cached(&cache, &dark, &env2);
    assert!(!Arc::ptr_eq(&c, &d));
    assert!(cache.len() <= 2);
}

#[test]
fn hot_token_resolution_cache_hit_and_packed_apply_are_zero_alloc() {
    register_core_tables();
    const CUSTOM_C: TokenId = TokenId::of("perf.custom_color");
    const CUSTOM_L: TokenId = TokenId::of("perf.custom_len");

    let theme = ThemeValues::light().with_override(
        &ThemeOverride::new()
            .custom_color(CUSTOM_C, ColorRgba::rgb(42, 84, 126))
            .custom_length(CUSTOM_L, 200.0),
    );
    let env = StyleEnv {
        platform: PlatformKind::Ios,
        safe_insets: [44.0, 0.0, 34.0, 0.0],
        keyboard_bottom: 260.0,
        dpr: 2.0,
        text_scale: 1.1,
        density_scale: 1.0,
        ..StyleEnv::default()
    };

    let color_exprs = [
        ColorExpr::Base(ColorRef::Fixed(ColorRgba::WHITE)),
        ColorExpr::Base(ColorRef::Semantic(SemanticColor::Primary)),
        ColorExpr::Base(ColorRef::custom(CUSTOM_C, ColorRgba::BLACK)),
        ColorExpr::Base(ColorRef::light_dark(ColorRgba::WHITE, ColorRgba::BLACK)),
        ColorRef::Semantic(SemanticColor::Accent).alpha(0.75),
        ColorRef::Semantic(SemanticColor::Primary).mix(ColorRef::Fixed(ColorRgba::WHITE), 0.6),
        ColorRef::Semantic(SemanticColor::Destructive).mix_srgb(ColorRef::Fixed(ColorRgba::BLACK), 0.4),
        ColorRef::Semantic(SemanticColor::Primary).lighten(0.08),
    ];
    let length_exprs = [
        LengthExpr::Px(12.0),
        LengthExpr::Pct(50.0),
        LengthExpr::Rem(1.25),
        LengthExpr::SpaceStep(4.0),
        LengthExpr::Radius(SemanticRadius::Lg),
        LengthExpr::TextSize(SemanticTextSize::Base),
        LengthExpr::SafeArea(SafeAreaEdge::Top),
        LengthExpr::KeyboardBottom,
        LengthExpr::Hairline,
        LengthExpr::Custom { id: CUSTOM_L, fallback_px: 16.0 },
        LengthExpr::CalcAdd { base_safe: SafeAreaEdge::Bottom, offset_px: 8.0 },
    ];

    fn resolve_card(t: &ThemeValues, e: &StyleEnv) -> TypedStyle {
        TypedStyle::col()
            .padding(LengthExpr::SpaceStep(4.0).resolve_px(t, e))
            .radius(LengthExpr::Radius(SemanticRadius::Lg).resolve_px(t, e))
            .bg(ColorRef::Semantic(SemanticColor::Card).resolve(t))
            .color(ColorRef::Semantic(SemanticColor::CardForeground).resolve(t))
    }

    let cache = ThemeStyleCache::new();
    let expr_id = TokenId::of("perf.card").raw();
    // Warm cache once.
    let packed = cache.get_or_resolve(expr_id, &theme, &env, resolve_card);
    assert!(packed.is_pure_patch());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        packed.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };

    let (checksum, stats) = measure_allocs(|| {
        let mut acc = 0u64;
        for _ in 0..64 {
            for ce in &color_exprs {
                let c = ce.resolve(&theme);
                acc = acc.wrapping_add(u64::from(c.r) + u64::from(c.a));
            }
            for le in &length_exprs {
                acc = acc.wrapping_add(le.resolve_px(&theme, &env).to_bits() as u64);
            }
            acc ^= env.env_hash();

            let hit = cache.get_or_resolve(expr_id, &theme, &env, resolve_card);
            let mut tx = store.tx();
            // Pure-patch direct apply is 0-alloc.
            hit.apply_to_tx(&mut tx, node);
            // Arc::ptr_eq fast skip is 0-alloc.
            let applied = PackedStyle::apply_arc_with_prev(&hit, Some(&packed), &mut tx, node, None);
            assert!(!applied);
            tx.commit_into(&mut changes);
        }
        acc
    });

    assert_ne!(checksum, 0);
    assert_eq!(
        stats.allocs, 0,
        "ColorExpr/LengthExpr resolve, ThemeStyleCache hit, and PackedStyle apply must perform 0 heap allocations, got {stats:?}"
    );
    assert_eq!(store.row::<Layout>(node).padding_top(), Length::points(16.0));
}
