//! Adversarial edge-case regression tests for Slice S1 (`color.rs`, `tokens/*`, `spec/*`).

use std::any::Any;
use std::collections::HashSet;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, Dimension};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, Transaction};
use nativeview_style::color::{mix_oklab, mix_srgb, scale_alpha};
use nativeview_style::tokens::{
    radii_from_base, BorderStyle, ChannelOp, ColorExpr, ColorRef, CssPropertyDef,
    CssPropertySyntax, CssThemePack, IntoTokenValue, LengthExpr, LineHeight, SafeAreaEdge,
    SemanticColor, SemanticShadow, SemanticTextSize, StyleEnv, ThemeOverride, ThemeValues, TokenId,
    TokenValue,
};
use nativeview_style::{
    PackedStyle, StyleExtension, StyleOverrideMask, ThemeStyleCache, TypedStyle, S_BG,
};
use nativeview_tables::{BoxShape, pct};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::font_settings::{FontVariationAxis, FontVariations};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};
use nativeview_tables::tables::{
    register_core_tables, BoxShadow, Interaction, Responsive, Typography, Visual,
};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::{assert_counts_only_this_thread, measure_allocs};

#[test]
fn color_mix_exact_identity_transparent_nonbleed_and_chained_alpha() {
    // Exact identity across edge/extreme RGB values at ratio 0.0, 1.0, +Inf, -Inf.
    let samples = [
        ColorRgba::rgb(0, 0, 0),
        ColorRgba::rgb(1, 0, 0),
        ColorRgba::rgb(0, 1, 255),
        ColorRgba::rgb(255, 254, 255),
        ColorRgba::rgb(255, 255, 255),
        ColorRgba::rgba(17, 133, 219, 180),
    ];
    for &a in &samples {
        for &b in &samples {
            assert_eq!(mix_oklab(a, b, 1.0), a, "oklab ratio=1.0 exact identity");
            assert_eq!(mix_oklab(a, b, 0.0), b, "oklab ratio=0.0 exact identity");
            assert_eq!(mix_oklab(a, b, f32::INFINITY), a);
            assert_eq!(mix_oklab(a, b, f32::NEG_INFINITY), b);
            assert_eq!(mix_srgb(a, b, 1.0), a, "srgb ratio=1.0 exact identity");
            assert_eq!(mix_srgb(a, b, 0.0), b, "srgb ratio=0.0 exact identity");
            assert_eq!(mix_srgb(a, b, f32::INFINITY), a);
            assert_eq!(mix_srgb(a, b, f32::NEG_INFINITY), b);
        }
    }

    // Transparent color with arbitrary dirty RGB [255, 255, 0, 0] or [0, 0, 0, 0] MUST NOT bleed
    // into opaque color's RGB when mixed in either order.
    let opaque = ColorRgba::rgb(37, 99, 235);
    for trans in [ColorRgba::rgba(0, 0, 0, 0), ColorRgba::rgba(255, 255, 0, 0)] {
        let m1 = mix_oklab(opaque, trans, 0.5);
        assert_eq!((m1.r, m1.g, m1.b, m1.a), (37, 99, 235, 128));
        let m2 = mix_oklab(trans, opaque, 0.5);
        assert_eq!((m2.r, m2.g, m2.b, m2.a), (37, 99, 235, 128));
        let s1 = mix_srgb(opaque, trans, 0.5);
        assert_eq!((s1.r, s1.g, s1.b, s1.a), (37, 99, 235, 128));
        let s2 = mix_srgb(trans, opaque, 0.5);
        assert_eq!((s2.r, s2.g, s2.b, s2.a), (37, 99, 235, 128));
    }

    // scale_alpha handles NEG_INFINITY too.
    assert_eq!(scale_alpha(opaque, f32::NEG_INFINITY).a, 0);

    // Chained ColorExpr::alpha sanitizes each step before multiplying (no negative*negative=positive!).
    let theme = ThemeValues::light();
    let neg_neg = ColorRef::Fixed(opaque).alpha(-1.0).alpha(-1.0);
    assert_eq!(neg_neg.resolve(&theme).a, 0);
    let over_half = ColorRef::Fixed(opaque).alpha(2.0).alpha(0.5);
    assert_eq!(over_half.resolve(&theme).a, 128);
    let mix_neg = ColorRef::Fixed(opaque)
        .mix(ColorRef::Fixed(ColorRgba::WHITE), 0.5)
        .alpha(-0.5)
        .alpha(-0.5);
    assert_eq!(mix_neg.resolve(&theme).a, 0);
}

#[test]
fn theme_override_concurrent_epochs_cow_custom_and_radii_monotonicity() {
    // 1. Radii are strictly non-decreasing for all non-negative base_radius values, including 0.0.
    for base in [0.0, 0.5, 1.0, 2.0, 4.0, 6.0, 8.0, 12.0, 100.0, f32::MAX, f32::NAN, -5.0] {
        let r = radii_from_base(base);
        for w in r.windows(2) {
            assert!(w[0].is_finite() && w[1].is_finite(), "non-finite radius for base={base}: {r:?}");
            assert!(w[0] <= w[1], "non-monotonic radii for base={base}: {r:?}");
        }
    }
    let sharp = radii_from_base(0.0);
    assert_eq!((sharp[0], sharp[1], sharp[2], sharp[3], sharp[4]), (0.0, 0.0, 0.0, 0.0, 0.0));

    // 2. Custom map COW leaves parent untouched when child overrides a different key.
    const K1: TokenId = TokenId::of("cow.k1");
    const K2: TokenId = TokenId::of("cow.k2");
    let parent = ThemeValues::light()
        .with_override(&ThemeOverride::new().custom_color(K1, ColorRgba::rgb(1, 2, 3)));
    let child = parent
        .with_override(&ThemeOverride::new().custom_color(K2, ColorRgba::rgb(4, 5, 6)));
    assert_eq!(parent.custom_color(K1), Some(ColorRgba::rgb(1, 2, 3)));
    assert_eq!(parent.custom_color(K2), None);
    assert_eq!(child.custom_color(K1), Some(ColorRgba::rgb(1, 2, 3)));
    assert_eq!(child.custom_color(K2), Some(ColorRgba::rgb(4, 5, 6)));

    // 3. Concurrent rapid overrides produce globally unique epochs across threads.
    let base = Arc::new(ThemeValues::light());
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let b = Arc::clone(&base);
            std::thread::spawn(move || {
                let ov = ThemeOverride::new().spacing_unit(4.0);
                (0..64).map(|_| b.with_override(&ov).epoch).collect::<Vec<_>>()
            })
        })
        .collect();
    let mut epochs = HashSet::new();
    for h in handles {
        for e in h.join().unwrap() {
            assert!(epochs.insert(e), "duplicate theme epoch {e}");
        }
    }
    assert_eq!(epochs.len(), 256);
}

#[test]
fn length_expr_sanitizes_adversarial_dpr_scales_and_overflow() {
    let theme = ThemeValues::light();
    for bad_dpr in [0.0, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let env = StyleEnv { dpr: bad_dpr, ..StyleEnv::default() };
        assert_eq!(LengthExpr::Hairline.resolve_px(&theme, &env), 1.0);
    }
    for (dpr, expected) in [(1.0, 1.0), (2.0, 0.5), (3.0, 1.0 / 3.0), (4.0, 0.25), (8.0, 0.25)] {
        let env = StyleEnv { dpr, ..StyleEnv::default() };
        assert!((LengthExpr::Hairline.resolve_px(&theme, &env) - expected).abs() < 1e-6);
    }
    for bad_scale in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let env = StyleEnv {
            text_scale: bad_scale,
            density_scale: bad_scale,
            ..StyleEnv::default()
        };
        assert_eq!(LengthExpr::TextSize(SemanticTextSize::Base).resolve_px(&theme, &env), 16.0);
        assert_eq!(LengthExpr::SpaceStep(4.0).resolve_px(&theme, &env), 16.0);
    }

    // Overflow protection on huge inputs & CalcAdd with f32::MAX safe insets.
    let extreme_env = StyleEnv {
        safe_insets: [f32::MAX, f32::INFINITY, f32::NAN, -10.0],
        keyboard_bottom: f32::MAX,
        text_scale: 3.5,
        density_scale: 2.0,
        ..StyleEnv::default()
    };
    let max = nativeview_abi::num::MAX_STYLE_SCALAR;
    let calc = LengthExpr::CalcAdd {
        base_safe: SafeAreaEdge::Top,
        offset_px: 100.0,
    }
    .resolve_px(&theme, &extreme_env);
    assert!(calc.is_finite() && calc <= max);
    assert!(LengthExpr::Rem(f32::MAX).resolve_px(&theme, &extreme_env).is_finite());
    assert!(LengthExpr::SpaceStep(f32::MAX).resolve_px(&theme, &extreme_env).is_finite());
    assert_eq!(
        LengthExpr::Pct(f32::NAN).resolve_dimension(&theme, &extreme_env),
        Dimension::Percent(0.0)
    );
}

#[derive(Debug, Clone, Default, PartialEq)]
struct MarkerExt(u8);
impl StyleExtension for MarkerExt {
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(self.clone())
    }
    #[expect(clippy::disallowed_methods, reason = "test StyleExtension equality")]
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other.as_any().downcast_ref::<Self>() == Some(self)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    #[expect(clippy::disallowed_methods, reason = "test StyleExtension merge")]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, _overridden: u8) -> bool {
        if let Some(o) = other.and_then(|o| o.as_any().downcast_ref::<Self>()) {
            self.0 = o.0;
        }
        self.0 != 0
    }
    fn clear_color_channels(&mut self, _channels: u8) -> bool {
        self.0 != 0
    }
    fn apply_to_tx(
        &self,
        _prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        _override_color_channels: u8,
    ) {
        tx.edit::<Visual>(node).border_width(f32::from(self.0));
    }
    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, _override_color_channels: u8) {
        tx.edit::<Visual>(node).border_width(0.0);
    }
}

#[test]
fn packed_style_diff_clears_all_non_scalar_fields_and_honors_override_mask() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut rich_style = TypedStyle::new()
        .bg(ColorRgba::rgb(10, 20, 30))
        .group()
        .font_family("Inter")
        .font_variations(FontVariations::new([
            FontVariationAxis::weight(650.0).unwrap(),
        ]))
        .box_shadows([BoxShadow::new(0.0, 2.0, 6.0, Rgba::BLACK)])
        .background_fill(BackgroundFill::Linear(LinearGradient::new(
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::WHITE),
                GradientStop::new(1.0, ColorRgba::BLACK),
            ],
        )))
        .clip_path(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))
        .on_hover_with(|p| p.opacity(0.5))
        .at_with(MediaQuery::expanded(), |p| p.opacity(0.8))
        .at_container_with(ContainerQuery::min_width(300), |p| p.opacity(0.7));
    rich_style.extension_mut::<MarkerExt>().0 = 3;
    let rich = PackedStyle::new_arc(rich_style);
    assert!(!rich.is_pure_patch());

    // Apply with S_BG masked out via StyleOverrideMask: background must NOT be overwritten.
    let mut bg_ov = StyleOverrideMask::default();
    bg_ov.style |= S_BG;
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(node).background(Rgba::rgb(200, 100, 50));
        assert!(PackedStyle::apply_arc_with_prev_and_overrides(
            &rich,
            None,
            None,
            &mut tx,
            node,
            Some(&bg_ov),
        ));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(node).background(), Rgba::rgb(200, 100, 50));
    // `S_BG` also masks `background_fill` until unmasked.
    assert!(store.row::<Visual>(node).background_fill().is_none());
    assert!(store.row::<Interaction>(node).is_group());
    assert!(!store.row::<Interaction>(node).state_rules().is_none());
    assert!(!store.row::<Responsive>(node).rules().is_none());
    assert!(!store.row::<Responsive>(node).container_rules().is_none());
    assert!(!store.row::<Visual>(node).box_shadows().is_none());
    assert!(!store.row::<Visual>(node).clip_path().is_none());
    assert_eq!(store.text_res(store.row::<Typography>(node).font_family()), "Inter");
    assert!(!store.row::<Typography>(node).font_variations().is_none());
    assert_eq!(store.row::<Visual>(node).border_width(), 3.0);

    // Unmasking S_BG while keeping the EXACT SAME `Arc<PackedStyle>` MUST NOT falsely skip via ptr_eq!
    {
        let mut tx = store.tx();
        assert!(PackedStyle::apply_arc_with_prev_and_overrides(
            &rich,
            Some(&rich),
            Some(&bg_ov),
            &mut tx,
            node,
            None,
        ));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(node).background(), Rgba::rgb(10, 20, 30));
    assert!(!store.row::<Visual>(node).background_fill().is_none());

    // Replacing `rich` with a minimal pure `PackedStyle` must diff-clear EVERY removed non-scalar field.
    let empty = PackedStyle::new_arc(TypedStyle::new());
    {
        let mut tx = store.tx();
        empty.apply_to_tx_with_prev(Some(&rich), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert!(!store.row::<Interaction>(node).is_group());
    assert!(store.row::<Interaction>(node).state_rules().is_none());
    assert!(store.row::<Responsive>(node).rules().is_none());
    assert!(store.row::<Responsive>(node).container_rules().is_none());
    assert_eq!(store.row::<Visual>(node).background(), Rgba::TRANSPARENT);
    assert_eq!(store.row::<Visual>(node).border_width(), 0.0);
    assert!(store.row::<Visual>(node).box_shadows().is_none());
    assert!(store.row::<Visual>(node).background_fill().is_none());
    assert!(store.row::<Visual>(node).clip_path().is_none());
    assert!(!store.has::<Typography>(node));
}

#[test]
fn theme_style_cache_clock_eviction_prevents_thrashing_and_hits_zero_alloc() {
    assert_counts_only_this_thread();
    let light = ThemeValues::light();
    let dark = ThemeValues::dark();
    let env = StyleEnv::default();

    fn mk(t: &ThemeValues, _e: &StyleEnv) -> TypedStyle {
        TypedStyle::new().bg(t.color(SemanticColor::Card))
    }

    // 1. Capacity 1 works without panic.
    let c1 = ThemeStyleCache::with_capacity(1);
    let _ = c1.get_or_resolve(1, &light, &env, mk);
    let _ = c1.get_or_resolve(2, &dark, &env, mk);
    assert_eq!(c1.len(), 1);

    // 2. Dual-theme split-screen (light + dark): hot entries survive eviction instead of whole-epoch wipe!
    let cache = ThemeStyleCache::with_capacity(4);
    let hot_light = cache.get_or_resolve(10, &light, &env, mk);
    let hot_dark = cache.get_or_resolve(20, &dark, &env, mk);
    let _cold1 = cache.get_or_resolve(30, &light, &env, mk);
    let _cold2 = cache.get_or_resolve(40, &dark, &env, mk);
    // Mark hot_light and hot_dark as recently used via hits.
    assert!(Arc::ptr_eq(&hot_light, &cache.get_or_resolve(10, &light, &env, mk)));
    assert!(Arc::ptr_eq(&hot_dark, &cache.get_or_resolve(20, &dark, &env, mk)));

    // Inserting 2 new entries evicts the 2 cold entries, keeping BOTH hot_light and hot_dark!
    let _new1 = cache.get_or_resolve(50, &light, &env, mk);
    let _new2 = cache.get_or_resolve(60, &dark, &env, mk);
    assert_eq!(cache.len(), 4);
    assert!(Arc::ptr_eq(&hot_light, &cache.get_or_resolve(10, &light, &env, mk)));
    assert!(Arc::ptr_eq(&hot_dark, &cache.get_or_resolve(20, &dark, &env, mk)));

    // 3. Hit path is strictly 0-alloc (with positive control).
    assert!(measure_allocs(|| std::hint::black_box(Box::new(1u64))).1.allocs >= 1);
    let (_, stats) = measure_allocs(|| {
        for _ in 0..128 {
            let a = cache.get_or_resolve(10, &light, &env, mk);
            let b = cache.get_or_resolve(20, &dark, &env, mk);
            assert!(Arc::ptr_eq(&a, &hot_light));
            assert!(Arc::ptr_eq(&b, &hot_dark));
        }
    });
    assert_eq!(stats.allocs, 0, "ThemeStyleCache hit must perform 0 heap allocations, got {stats:?}");
}

#[test]
fn runtime_relative_oklch_color_expr_matches_compile_time_and_stays_copy_zero_alloc() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<ColorExpr>();
    assert_copy::<ChannelOp>();

    let theme = ThemeValues::light();
    let origin_rgba = ColorRgba::rgba(0x3b, 0x82, 0xf6, 200);

    // 1. Identity preserves RGB and alpha.
    let identity = ColorRef::Fixed(origin_rgba).relative_oklch(
        ChannelOp::KEEP,
        ChannelOp::KEEP,
        ChannelOp::KEEP,
        ChannelOp::KEEP,
    );
    assert!(!identity.is_theme_dependent());
    assert_eq!(identity.resolve(&theme), origin_rgba);

    // 2. Semantic relative derivation tracks theme changes and matches Oklch::from_srgb math.
    let hover = ColorRef::Semantic(SemanticColor::Primary).relative_oklch(
        ChannelOp::add(0.08),
        ChannelOp::scale(0.85),
        ChannelOp::KEEP,
        ChannelOp::set(0.8),
    );
    assert!(hover.is_theme_dependent());
    let primary = theme.color(SemanticColor::Primary);
    let base_lch = nativeview_style::Oklch::from_srgb(primary);
    let expected_rgb =
        nativeview_style::Oklch::new((base_lch.l + 0.08).clamp(0.0, 1.0), base_lch.c * 0.85, base_lch.h)
            .to_srgb();
    let resolved = hover.resolve(&theme);
    assert_eq!(resolved, ColorRgba::rgba(expected_rgb.r, expected_rgb.g, expected_rgb.b, 204));

    // 3. Chained `.alpha()` composes multiplicatively AFTER clamping the relative alpha channel.
    let half_hover = hover.alpha(0.5);
    assert_eq!(half_hover.resolve(&theme).a, 102);

    let clamped_set = ColorRef::Fixed(ColorRgba::rgb(0x3b, 0x82, 0xf6))
        .relative_oklch(
            ChannelOp::KEEP,
            ChannelOp::KEEP,
            ChannelOp::KEEP,
            ChannelOp::set(2.0),
        )
        .alpha(0.5);
    assert_eq!(clamped_set.resolve(&theme).a, 128);

    let clamped_add = ColorRef::Fixed(ColorRgba::rgb(0x3b, 0x82, 0xf6))
        .relative_oklch(
            ChannelOp::KEEP,
            ChannelOp::KEEP,
            ChannelOp::KEEP,
            ChannelOp::add(0.5),
        )
        .alpha(0.5);
    assert_eq!(clamped_add.resolve(&theme).a, 128);

    // 4. Strictly 0 heap allocations on ColorExpr::RelativeOklch::resolve (with positive control).
    assert!(measure_allocs(|| std::hint::black_box(Box::new(1u64))).1.allocs >= 1);
    let (acc, stats) = measure_allocs(|| {
        let mut sum = 0u64;
        for _ in 0..64 {
            let a = hover.resolve(&theme);
            let b = half_hover.resolve(&theme);
            let c = clamped_set.resolve(&theme);
            sum = sum.wrapping_add(u64::from(a.to_u32()) + u64::from(b.to_u32()) + u64::from(c.to_u32()));
        }
        sum
    });
    assert_ne!(acc, 0);
    assert_eq!(
        stats.allocs, 0,
        "ColorExpr::RelativeOklch::resolve must perform 0 heap allocations, got {stats:?}"
    );

    // 5. Non-finite channel ops sanitize cleanly without panic or NaN poison.
    let bad = ColorRef::Fixed(origin_rgba).relative_oklch(
        ChannelOp::affine(f32::NAN, f32::INFINITY),
        ChannelOp::scale(-5.0),
        ChannelOp::add(f32::NAN),
        ChannelOp::set(f32::NEG_INFINITY),
    );
    assert_eq!(bad.resolve(&theme), ColorRgba::rgba(0, 0, 0, 0));

    // 6. CssThemePack::with_property deduplicates with last-wins semantics.
    let p1 = CssPropertyDef {
        name: std::borrow::Cow::Borrowed("--glow"),
        id: TokenId::of("--glow"),
        syntax: CssPropertySyntax::Color,
        inherits: true,
        initial_value: Some(TokenValue::Color(ColorRgba::BLACK)),
        initial_raw: Some(std::borrow::Cow::Borrowed("#000000")),
    };
    let p2 = CssPropertyDef {
        name: std::borrow::Cow::Borrowed("--glow"),
        id: TokenId::of("--glow"),
        syntax: CssPropertySyntax::Color,
        inherits: false,
        initial_value: Some(TokenValue::Color(ColorRgba::WHITE)),
        initial_raw: Some(std::borrow::Cow::Borrowed("#ffffff")),
    };
    let pack = CssThemePack::default().with_property(p1).with_property(p2);
    assert_eq!(pack.properties().len(), 1);
    let stored = pack.property("--glow").expect("--glow stored");
    assert!(!stored.inherits);
    assert_eq!(stored.initial_value, Some(TokenValue::Color(ColorRgba::WHITE)));
}

#[test]
fn broadened_token_values_and_content_hash_detect_all_changes_zero_alloc() {
    use nativeview_store::Length;
    use nativeview_tables::tables::TextTransform;

    const K_FILL: TokenId = TokenId::of("tok.fill");
    const K_BSTYLE: TokenId = TokenId::of("tok.border_style");
    const K_TFORM: TokenId = TokenId::of("tok.text_transform");
    const K_WEIGHT: TokenId = TokenId::of("tok.font_weight");
    const K_LH: TokenId = TokenId::of("tok.line_height");
    const K_RADII: TokenId = TokenId::of("tok.radius_scale");

    let grad = BackgroundFill::linear(
        135.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(10, 20, 30)),
            GradientStop::new(1.0, ColorRgba::rgb(40, 50, 60)),
        ],
    );
    let radii_scale = radii_from_base(12.0);
    let ov = ThemeOverride::new()
        .custom(K_FILL, grad.clone().into_token_value())
        .custom(K_BSTYLE, BorderStyle::Dashed.into_token_value())
        .custom(K_TFORM, TextTransform::Uppercase.into_token_value())
        .custom(K_WEIGHT, 700u16.into_token_value())
        .custom(K_LH, LineHeight::Ratio(1.45).into_token_value())
        .custom(K_RADII, radii_scale.into_token_value());

    let t = ThemeValues::light().with_override(&ov);
    assert_eq!(t.custom_background_fill(K_FILL).map(|a| a.as_ref()), Some(&grad));
    assert_eq!(t.custom_border_style(K_BSTYLE), Some(BorderStyle::Dashed));
    assert_eq!(t.custom_text_transform(K_TFORM), Some(TextTransform::Uppercase));
    assert_eq!(t.custom_font_weight(K_WEIGHT), Some(700));
    assert_eq!(t.custom_line_height(K_LH), Some(LineHeight::Ratio(1.45)));
    assert_eq!(t.custom_radius_scale(K_RADII), Some(radii_scale));
    // Type mismatch returns None.
    assert_eq!(t.custom_color(K_WEIGHT), None);
    assert_eq!(t.custom_font_weight(K_BSTYLE), None);
    // FontWeight clamps via IntoTokenValue.
    assert_eq!(0u16.into_token_value(), TokenValue::FontWeight(1));
    assert_eq!(1500u16.into_token_value(), TokenValue::FontWeight(1000));
    // LineHeight::to_length conversions.
    assert_eq!(LineHeight::Auto.to_length(), Length::AUTO);
    assert_eq!(LineHeight::Ratio(1.5).to_length(), Length::percent(150.0));
    assert_eq!(LineHeight::Px(22.0).to_length(), Length::points(22.0));

    // 1. Same-length different font stacks must produce distinct hashes & derived epochs!
    let f1 = ThemeValues::light().with_override(&ThemeOverride::new().font_sans("Inter"));
    let f2 = ThemeValues::light().with_override(&ThemeOverride::new().font_sans("Arial"));
    assert_ne!(f1.content_hash(), f2.content_hash());
    assert_ne!(f1.derived_epoch(), f2.derived_epoch());
    assert_ne!(f1.derived_epoch() & (1u64 << 63), 0);

    // 2. Shadow changes must change content_hash / derived_epoch.
    let s1 = ThemeValues::light().with_override(&ThemeOverride::new().shadow(
        SemanticShadow::Md,
        [BoxShadow::new(0.0, 2.0, 6.0, Rgba::new(0, 0, 0, 32))],
    ));
    let s2 = ThemeValues::light().with_override(&ThemeOverride::new().shadow(
        SemanticShadow::Md,
        [BoxShadow::new(0.0, 4.0, 12.0, Rgba::new(0, 0, 0, 48))],
    ));
    assert_ne!(s1.content_hash(), s2.content_hash());

    // 3. Every broadened custom TokenValue variant affects content_hash.
    let t_border2 = t.with_override(&ThemeOverride::new().custom(K_BSTYLE, BorderStyle::Dotted.into_token_value()));
    let t_weight2 = t.with_override(&ThemeOverride::new().custom(K_WEIGHT, 600u16.into_token_value()));
    let t_lh2 = t.with_override(&ThemeOverride::new().custom(K_LH, LineHeight::Px(24.0).into_token_value()));
    let t_radii2 = t.with_override(&ThemeOverride::new().custom(K_RADII, radii_from_base(4.0).into_token_value()));
    assert_ne!(t.content_hash(), t_border2.content_hash());
    assert_ne!(t.content_hash(), t_weight2.content_hash());
    assert_ne!(t.content_hash(), t_lh2.content_hash());
    assert_ne!(t.content_hash(), t_radii2.content_hash());

    // 4. content_hash, derived_epoch, and custom_* lookups allocate 0 bytes.
    let (h, stats) = measure_allocs(|| {
        let mut acc = 0u64;
        for _ in 0..32 {
            acc = acc.wrapping_add(t.content_hash());
            acc = acc.wrapping_add(t.derived_epoch());
            acc = acc.wrapping_add(u64::from(t.custom_font_weight(K_WEIGHT).unwrap_or(0)));
            acc = acc.wrapping_add(u64::from(t.custom_border_style(K_BSTYLE).unwrap() as u8));
            acc = acc.wrapping_add(u64::from(t.custom_text_transform(K_TFORM).unwrap() as u8));
            assert!(t.custom_background_fill(K_FILL).is_some());
            assert!(t.custom_line_height(K_LH).is_some());
            assert!(t.custom_radius_scale(K_RADII).is_some());
        }
        acc
    });
    assert_ne!(h, 0);
    assert_eq!(stats.allocs, 0, "ThemeValues hashing and custom lookups must be 0-alloc, got {stats:?}");
}
