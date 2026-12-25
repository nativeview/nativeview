//! `ConstPackedStyle`, `ConstStyleBuilder`, `StylePayload` parity, and `CountingAlloc` zero-alloc
//! regression tests for Style IR v2 Slice S3.

use nativeview_abi::{ColorRgba, FlexDirection};
use nativeview_store::{
    ChangeSet, Length, NodeId, NodeStore, Rgba, SemanticColorSlot, SEMANTIC_COLOR_COUNT,
};
use nativeview_style::{
    ConstPackedStyle, ConstStyleBuilder, PackedStyle, SemanticColor, StyleOverrideMask,
    StylePayload, StyleSpec, ThemeValues, TypedStyle,
};
use nativeview_tables::tables::{
    register_core_tables, BorderStyle, CornerCurve, CornerShapeKind, Display, Layout,
    TextDecorationStyle, Transform, Typography, Visual,
};
use nativeview_test_support::measure_allocs;

const CARD_BUF: ConstStyleBuilder = ConstStyleBuilder::new()
    .display(Display::Flex)
    .flex_direction(FlexDirection::Column)
    .padding(16.0)
    .gap(8.0)
    .border_radius(8.0)
    .border_width(1.0)
    .border_style(BorderStyle::Dashed)
    .corner_shape(CornerShapeKind::Scoop)
    .bg_semantic(SemanticColorSlot::role(SemanticColor::Card.index() as u8))
    .border_color_semantic(SemanticColorSlot::role(SemanticColor::Border.index() as u8))
    .color_semantic(SemanticColorSlot::role(SemanticColor::CardForeground.index() as u8))
    .font_size(14.0)
    .font_weight(600)
    .text_decoration_style(TextDecorationStyle::Wavy);
const CARD_LEN: usize = CARD_BUF.word_len();
const CARD_WORDS: [u32; CARD_LEN] = CARD_BUF.write_into::<CARD_LEN>();
const CARD_STYLE: ConstPackedStyle = ConstPackedStyle::from_validated(
    &CARD_WORDS,
    CARD_BUF.layout_mask(),
    CARD_BUF.style_mask(),
    CARD_BUF.layout_ext_mask(),
    CARD_BUF.extra_mask(),
);

const RED_BUF: ConstStyleBuilder = ConstStyleBuilder::new()
    .display(Display::Flex)
    .padding(8.0)
    .bg(Rgba::rgb(239, 68, 68))
    .opacity(0.9)
    .skew_x(12.0);
const RED_LEN: usize = RED_BUF.word_len();
const RED_WORDS: [u32; RED_LEN] = RED_BUF.write_into::<RED_LEN>();
const RED_STYLE: ConstPackedStyle = ConstPackedStyle::from_validated(
    &RED_WORDS,
    RED_BUF.layout_mask(),
    RED_BUF.style_mask(),
    RED_BUF.layout_ext_mask(),
    RED_BUF.extra_mask(),
);

#[test]
#[cfg_attr(feature = "origins", ignore = "recording places allocates")]
fn const_packed_semantic_mount_flip_switch_and_clear_are_zero_alloc() {
    register_core_tables();
    let light = ThemeValues::light();
    let dark = ThemeValues::dark();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    // Pre-create a small tree of nodes and warm store/ChangeSet buffers once.
    let nodes: Vec<NodeId> = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light.colors);
        let ids: Vec<NodeId> = (0..16).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &ids);
        // Warm tables (`Layout`, `Visual`, `Typography`, `Transform`), `TokenTable` bindings slab,
        // and `ChangeSet` buffers once on node[0].
        CARD_STYLE.apply_to_tx(&mut tx, ids[0]);
        RED_STYLE.apply_with_prev(Some(&CARD_STYLE), None, &mut tx, ids[0], None, None);
        CARD_STYLE.apply_with_prev(Some(&RED_STYLE), None, &mut tx, ids[0], None, None);
        CARD_STYLE.clear_diff_from(None, &mut tx, ids[0], None);
        tx.commit_into(&mut changes);
        ids
    };
    // Warm one steady-state commit cycle (detach + attach) on `ChangeSet` buffers.
    {
        let mut tx = store.tx();
        CARD_STYLE.apply_to_tx(&mut tx, nodes[0]);
        tx.commit_into(&mut changes);
        let mut tx = store.tx();
        RED_STYLE.apply_with_prev(Some(&CARD_STYLE), None, &mut tx, nodes[0], None, None);
        tx.commit_into(&mut changes);
        let mut tx = store.tx();
        CARD_STYLE.apply_with_prev(Some(&RED_STYLE), None, &mut tx, nodes[0], None, None);
        tx.commit_into(&mut changes);
        let mut tx = store.tx();
        CARD_STYLE.clear_diff_from(None, &mut tx, nodes[0], None);
        tx.commit_into(&mut changes);
    }

    // 1. Mounting `CARD_STYLE` across pre-warmed node[0] + switching `CARD -> RED -> CARD` and
    //    clearing `CARD -> None` must perform ZERO heap allocations!
    let (_, stats) = measure_allocs(|| {
        let n = nodes[0];
        for _ in 0..50 {
            let mut tx = store.tx();
            CARD_STYLE.apply_to_tx(&mut tx, n);
            tx.commit_into(&mut changes);

            let mut tx = store.tx();
            assert!(!CARD_STYLE.apply_with_prev(Some(&CARD_STYLE), None, &mut tx, n, None, None));
            assert!(RED_STYLE.apply_with_prev(Some(&CARD_STYLE), None, &mut tx, n, None, None));
            tx.commit_into(&mut changes);

            let mut tx = store.tx();
            assert!(CARD_STYLE.apply_with_prev(Some(&RED_STYLE), None, &mut tx, n, None, None));
            tx.commit_into(&mut changes);

            let mut tx = store.tx();
            CARD_STYLE.clear_diff_from(None, &mut tx, n, None);
            tx.commit_into(&mut changes);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "ConstPackedStyle mount, ptr::eq skip, switch (a->b->a), and clear (a->None) must allocate 0 bytes, got {stats:?}"
    );

    // 2. Verify live semantic binding + Light -> Dark palette flip + unbind on switch to concrete red.
    let n = nodes[1];
    {
        let mut tx = store.tx();
        CARD_STYLE.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        store.row::<Visual>(n).background(),
        Rgba::from(light.color(SemanticColor::Card))
    );
    assert_eq!(
        store.row::<Visual>(n).border_color(),
        Rgba::from(light.color(SemanticColor::Border))
    );
    assert_eq!(store.row::<Visual>(n).border_style(), BorderStyle::Dashed);
    assert_eq!(store.row::<Visual>(n).corner_shape(), CornerShapeKind::Scoop);
    assert_eq!(
        store.row::<Typography>(n).color(),
        Rgba::from(light.color(SemanticColor::CardForeground))
    );
    assert_eq!(
        store.row::<Typography>(n).text_decoration_style(),
        TextDecorationStyle::Wavy
    );
    let b = store.semantic_color_bindings(n).expect("ConstPacked semantic bindings");
    assert_eq!(b.background, SemanticColorSlot::role(SemanticColor::Card.index() as u8));
    assert_eq!(b.border_color, SemanticColorSlot::role(SemanticColor::Border.index() as u8));
    assert_eq!(b.text_color, SemanticColorSlot::role(SemanticColor::CardForeground.index() as u8));

    // Flip palette Light -> Dark: store resolves dark color natively with 0 reconciliations.
    {
        let mut tx = store.tx();
        tx.set_root_token_palette(dark.colors);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        store.resolve_semantic_color(n, store.semantic_color_bindings(n).unwrap().background),
        Some(dark.color(SemanticColor::Card))
    );

    // Switch `CARD_STYLE -> RED_STYLE`: must unbind bg/border/text, clear dashed/scoop/typo, apply red/skew.
    {
        let mut tx = store.tx();
        RED_STYLE.apply_with_prev(Some(&CARD_STYLE), None, &mut tx, n, None, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(n).background(), Rgba::rgb(239, 68, 68));
    assert_eq!(store.row::<Visual>(n).border_width(), 0.0);
    assert_eq!(store.row::<Visual>(n).border_style(), BorderStyle::Solid);
    assert_eq!(store.row::<Visual>(n).corner_shape(), CornerShapeKind::Round);
    assert!((store.row::<Transform>(n).skew_x() - 12.0).abs() < 1e-5);
    assert!(!store.has::<Typography>(n), "dropped Typography table must detach cleanly");
    assert!(
        store.semantic_color_bindings(n).is_none(),
        "switching from semantic bg-card to concrete bg-red-500 must unbind all stale semantic colors"
    );
}

#[test]
fn const_packed_respects_override_mask_and_resolves_to_typed_style() {
    register_core_tables();
    let light = ThemeValues::light();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let n = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light.colors);
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        tx.edit::<Visual>(id).background(Rgba::rgb(1, 2, 3));
        tx.edit::<Layout>(id).padding_top(Length::points(99.0));
        tx.commit_into(&mut changes);
        id
    };

    let mut ov = StyleOverrideMask::new();
    ov.mark_style(nativeview_style::S_BG);
    ov.mark_layout(nativeview_style::L_PAD_TOP);

    {
        let mut tx = store.tx();
        CARD_STYLE.apply_to_tx_with_palette(&mut tx, n, None, Some(&ov));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(n).background(), Rgba::rgb(1, 2, 3));
    assert_eq!(store.row::<Layout>(n).padding_top(), Length::points(99.0));
    assert_eq!(store.row::<Layout>(n).padding_left(), Length::points(16.0));
    let bindings = store.semantic_color_bindings(n).expect("unmasked border+text bindings");
    assert!(bindings.background.is_none(), "overridden bg must not register semantic binding");
    assert!(bindings.border_color.is_some());
    assert!(bindings.text_color.is_some());

    // Resolve via StyleSpec::ConstPacked into TypedStyle.
    let spec = StyleSpec::ConstPacked(&CARD_STYLE);
    assert!(spec.is_pure_semantic());
    assert!(spec.is_theme_dependent());
    let resolved = spec.resolve(&light, &nativeview_style::StyleEnv::default());
    assert_eq!(resolved.style().background, light.color(SemanticColor::Card));
    assert_eq!(resolved.style().border_style, BorderStyle::Dashed);
    assert_eq!(resolved.style().corner_shape, CornerShapeKind::Scoop);
    assert_eq!(resolved.semantic_colors().background, SemanticColorSlot::role(SemanticColor::Card.index() as u8));
}

/// Curve and shape of the corners reset each other, whichever way the style is written.
#[test]
fn a_constant_keeps_the_last_curve_or_shape_of_the_corners() {
    const SQUIRCLE: CornerCurve = CornerCurve::Continuous;
    macro_rules! same {
        ($($name:ident($value:expr)),+ => $curve:ident $shape:ident) => {{
            const BUILT: ConstStyleBuilder = ConstStyleBuilder::new()$(.$name($value))+;
            const WORDS: [u32; BUILT.word_len()] = BUILT.write_into::<{ BUILT.word_len() }>();
            static PACKED: ConstPackedStyle = ConstPackedStyle::from_validated(
                &WORDS,
                BUILT.layout_mask(),
                BUILT.style_mask(),
                BUILT.layout_ext_mask(),
                BUILT.extra_mask(),
            );
            let decoded = StyleSpec::ConstPacked(&PACKED)
                .resolve(&ThemeValues::light(), &nativeview_style::StyleEnv::default());
            let style = decoded.style();
            let expected = (CornerCurve::$curve, CornerShapeKind::$shape);
            assert_eq!((style.corner_curve, style.corner_shape), expected);
        }};
    }
    same!(corner_curve(SQUIRCLE) => Continuous Round);
    same!(corner_curve(CornerCurve::Circular) => Circular Round);
    same!(corner_shape(CornerShapeKind::Round) => Circular Round);
    same!(corner_shape(CornerShapeKind::Bevel) => Circular Bevel);
    same!(corner_curve(SQUIRCLE), corner_shape(CornerShapeKind::Bevel) => Continuous Bevel);
    same!(corner_curve(SQUIRCLE), corner_shape(CornerShapeKind::Round) => Circular Round);
    same!(corner_shape(CornerShapeKind::Bevel), corner_curve(SQUIRCLE) => Continuous Round);
}

#[test]
fn style_payload_unifies_s7_s8_and_semantic_fields_in_packed_style() {
    register_core_tables();
    let light = ThemeValues::light();
    let style = TypedStyle::col()
        .padding(12.0)
        .bg_semantic(SemanticColor::Primary)
        .border_style(BorderStyle::Dotted)
        .outline_style(BorderStyle::Double)
        .corner_shape_kind(CornerShapeKind::Bevel)
        .decoration_wavy()
        .skew(10.0, -5.0)
        .peer();

    let payload = StylePayload::from_typed_style(&style);
    assert!(payload.is_pure_patch, "scalar + semantic + S7/S8 style must be a pure patch");
    assert!(payload.has_semantic_colors);

    let packed = PackedStyle::from_style(style);
    assert!(packed.is_pure_patch());
    assert!(packed.has_semantic_colors());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light.colors);
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        packed.apply_to_tx(&mut tx, id);
        tx.commit_into(&mut changes);
        id
    };
    assert_eq!(store.row::<Visual>(n).background(), Rgba::from(light.color(SemanticColor::Primary)));
    assert_eq!(store.row::<Visual>(n).border_style(), BorderStyle::Dotted);
    assert_eq!(store.row::<Visual>(n).outline_style(), BorderStyle::Double);
    assert_eq!(store.row::<Visual>(n).corner_shape(), CornerShapeKind::Bevel);
    assert_eq!(store.row::<Typography>(n).text_decoration_style(), TextDecorationStyle::Wavy);
    assert!((store.row::<Transform>(n).skew_x() - 10.0).abs() < 1e-5);
    assert!((store.row::<Transform>(n).skew_y() + 5.0).abs() < 1e-5);
    assert!(store.row::<nativeview_tables::tables::Interaction>(n).is_peer());
    assert_eq!(
        store.semantic_color_bindings(n).unwrap().background,
        SemanticColorSlot::role(SemanticColor::Primary.index() as u8)
    );
    let _ = ColorRgba::TRANSPARENT;
    let _ = SEMANTIC_COLOR_COUNT;
}

#[test]
fn packed_style_cache_id_is_monotonic_and_immune_to_aba_address_reuse() {
    use nativeview_style::{StyleEnv, ThemeStyleCache};

    let cache = ThemeStyleCache::new();
    let tv = ThemeValues::light();
    let env = StyleEnv::default();
    let mut ids = Vec::with_capacity(64);
    for i in 0..64u8 {
        let color = ColorRgba::rgb(i, i.wrapping_mul(3), i.wrapping_mul(7));
        let p = PackedStyle::new_arc(TypedStyle::new().bg(color));
        ids.push(p.cache_id());
        let resolved = StyleSpec::Packed(p).resolve_cached(&cache, &tv, &env);
        assert_eq!(
            resolved.style().style().background,
            color,
            "ThemeStyleCache must not return stale ABA entry for freshly allocated PackedStyle"
        );
    }
    for w in ids.windows(2) {
        assert!(
            w[1] > w[0],
            "PackedStyle cache_id must be strictly monotonic even across drop/realloc ABA reuse: {} vs {}",
            w[0],
            w[1]
        );
    }
}

#[test]
fn const_packed_fallback_palette_reapplies_even_when_same_const_packed_ptr() {
    register_core_tables();
    let light = ThemeValues::light();
    let dark = ThemeValues::dark();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let n = {
        let mut tx = store.tx();
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        CARD_STYLE.apply_to_tx_with_palette(&mut tx, id, Some(&light.colors), None);
        tx.commit_into(&mut changes);
        id
    };
    assert_eq!(
        store.row::<Visual>(n).background(),
        Rgba::from(light.color(SemanticColor::Card))
    );

    // Same ConstPackedStyle pointer with `fallback_palette == Some(&dark.colors)` MUST NOT
    // early-return via `ptr::eq`; it must re-apply dark palette colors cleanly.
    {
        let mut tx = store.tx();
        let applied = CARD_STYLE.apply_with_prev(
            Some(&CARD_STYLE),
            None,
            &mut tx,
            n,
            Some(&dark.colors),
            None,
        );
        assert!(applied, "same ConstPackedStyle with fallback_palette must re-apply");
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        store.row::<Visual>(n).background(),
        Rgba::from(dark.color(SemanticColor::Card))
    );
    assert_eq!(
        store.row::<Typography>(n).color(),
        Rgba::from(dark.color(SemanticColor::CardForeground))
    );

    // Without fallback_palette (store-native TokenTable path), same ptr still skips in O(1).
    {
        let mut tx = store.tx();
        let applied = CARD_STYLE.apply_with_prev(Some(&CARD_STYLE), None, &mut tx, n, None, None);
        assert!(!applied, "same ConstPackedStyle without fallback_palette must skip via ptr::eq");
        tx.commit_into(&mut changes);
    }
}

#[test]
fn const_packed_clear_diff_preserves_standalone_font_family_and_background_fill_overrides() {
    register_core_tables();
    let light = ThemeValues::light();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let mut ov = StyleOverrideMask::new();
    ov.mark_extra(nativeview_style::OVERRIDE_FONT_FAMILY);
    ov.mark_extra(nativeview_style::OVERRIDE_BACKGROUND_FILL);

    let (n, font_res, fill_res) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light.colors);
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        TypedStyle::new()
            .font_family("JetBrains Mono")
            .linear_gradient(
                90.0,
                vec![
                    nativeview_tables::GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    nativeview_tables::GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ],
            )
            .apply_to_tx(&mut tx, id);
        let font = tx.store().row::<Typography>(id).font_family();
        let fill = tx.store().row::<Visual>(id).background_fill();
        assert_ne!(font, nativeview_store::ResourceId::NONE);
        assert_ne!(fill, nativeview_store::ResourceId::NONE);
        CARD_STYLE.apply_to_tx_with_palette(&mut tx, id, None, Some(&ov));
        tx.commit_into(&mut changes);
        (id, font, fill)
    };

    // Clearing CARD_STYLE -> None must NOT detach Visual or Typography and MUST keep the
    // standalone font_family and background_fill overrides intact!
    {
        let mut tx = store.tx();
        CARD_STYLE.clear_diff_from(None, &mut tx, n, Some(&ov));
        tx.commit_into(&mut changes);
    }
    assert!(
        store.has::<Typography>(n),
        "Typography must stay attached when OVERRIDE_FONT_FAMILY is active"
    );
    assert!(
        store.has::<Visual>(n),
        "Visual must stay attached when OVERRIDE_BACKGROUND_FILL is active"
    );
    assert_eq!(store.row::<Typography>(n).font_family(), font_res);
    assert_eq!(store.row::<Visual>(n).background_fill(), fill_res);
    // Non-overridden CARD_STYLE fields must still have cleared to defaults.
    assert_eq!(store.row::<Visual>(n).border_width(), 0.0);
    assert!(store.semantic_color_bindings(n).is_none());
}

#[test]
fn const_packed_physical_padding_and_margin_clear_logical_flags_and_respect_overrides() {
    register_core_tables();
    // 1. `ConstStyleBuilder::padding_left` after `padding_inline_start` must clear
    //    `PADDING_INLINE_LOGICAL` (and same for margin), matching `TypedStyle`.
    const MIXED_BUF: ConstStyleBuilder = ConstStyleBuilder::new()
        .padding_inline_start(8.0)
        .padding_left(12.0)
        .margin_inline_end(6.0)
        .margin_right(14.0);
    const MIXED_LEN: usize = MIXED_BUF.word_len();
    const MIXED_WORDS: [u32; MIXED_LEN] = MIXED_BUF.write_into::<MIXED_LEN>();
    const MIXED_STYLE: ConstPackedStyle = ConstPackedStyle::from_validated(
        &MIXED_WORDS,
        MIXED_BUF.layout_mask(),
        MIXED_BUF.style_mask(),
        MIXED_BUF.layout_ext_mask(),
        MIXED_BUF.extra_mask(),
    );

    const LOGICAL_BUF: ConstStyleBuilder = ConstStyleBuilder::new()
        .padding_inline_start(20.0)
        .margin_inline_start(10.0);
    const LOGICAL_LEN: usize = LOGICAL_BUF.word_len();
    const LOGICAL_WORDS: [u32; LOGICAL_LEN] = LOGICAL_BUF.write_into::<LOGICAL_LEN>();
    const LOGICAL_STYLE: ConstPackedStyle = ConstPackedStyle::from_validated(
        &LOGICAL_WORDS,
        LOGICAL_BUF.layout_mask(),
        LOGICAL_BUF.style_mask(),
        LOGICAL_BUF.layout_ext_mask(),
        LOGICAL_BUF.extra_mask(),
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (n1, n2) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        MIXED_STYLE.apply_to_tx(&mut tx, a);

        // Node b has physical padding_left and margin_left overridden; applying logical ps-/ms-
        // must NOT clobber PADDING_INLINE_LOGICAL / MARGIN_INLINE_LOGICAL!
        tx.edit::<Layout>(b)
            .padding_left(Length::points(33.0))
            .margin_left(Length::points(17.0));
        let mut ov = StyleOverrideMask::new();
        ov.mark_layout(nativeview_style::L_PAD_LEFT | nativeview_style::L_MAR_LEFT);
        LOGICAL_STYLE.apply_to_tx_with_palette(&mut tx, b, None, Some(&ov));
        tx.commit_into(&mut changes);
        (a, b)
    };

    assert!(!store.row::<Layout>(n1).padding_inline_logical());
    assert_eq!(store.row::<Layout>(n1).padding_left(), Length::points(12.0));
    assert!(!store.row::<Layout>(n1).margin_inline_logical());
    assert_eq!(store.row::<Layout>(n1).margin_right(), Length::points(14.0));

    assert!(
        !store.row::<Layout>(n2).padding_inline_logical(),
        "L_PAD_LEFT override must block ps-* from flipping PADDING_INLINE_LOGICAL"
    );
    assert_eq!(store.row::<Layout>(n2).padding_left(), Length::points(33.0));
    assert!(
        !store.row::<Layout>(n2).margin_inline_logical(),
        "L_MAR_LEFT override must block ms-* from flipping MARGIN_INLINE_LOGICAL"
    );
    assert_eq!(store.row::<Layout>(n2).margin_left(), Length::points(17.0));
}

#[test]
fn const_packed_hit_outset_packs_u8_px_matching_typed_style() {
    use nativeview_tables::tables::{HitOutset, Interaction};

    register_core_tables();
    const ALL_BUF: ConstStyleBuilder = ConstStyleBuilder::new().hit_outset(12.0, 12.0, 12.0, 12.0);
    const ALL_LEN: usize = ALL_BUF.word_len();
    const ALL_WORDS: [u32; ALL_LEN] = ALL_BUF.write_into::<ALL_LEN>();
    const ALL_STYLE: ConstPackedStyle = ConstPackedStyle::from_validated(
        &ALL_WORDS,
        ALL_BUF.layout_mask(),
        ALL_BUF.style_mask(),
        ALL_BUF.layout_ext_mask(),
        ALL_BUF.extra_mask(),
    );

    const XY_BUF: ConstStyleBuilder = ConstStyleBuilder::new()
        .hit_outset_x(16.0)
        .hit_outset_y(8.4);
    const XY_LEN: usize = XY_BUF.word_len();
    const XY_WORDS: [u32; XY_LEN] = XY_BUF.write_into::<XY_LEN>();
    const XY_STYLE: ConstPackedStyle = ConstPackedStyle::from_validated(
        &XY_WORDS,
        XY_BUF.layout_mask(),
        XY_BUF.style_mask(),
        XY_BUF.layout_ext_mask(),
        XY_BUF.extra_mask(),
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (n1, n2) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        ALL_STYLE.apply_to_tx(&mut tx, a);
        XY_STYLE.apply_to_tx(&mut tx, b);
        tx.commit_into(&mut changes);
        (a, b)
    };

    assert_eq!(HitOutset::read(&store, n1), HitOutset::all(12.0));
    assert_eq!(HitOutset::read(&store, n2), HitOutset::xy(16.0, 8.4));
    assert_eq!(store.row::<Interaction>(n1).hit_outset_left(), 12);
    assert_eq!(store.row::<Interaction>(n2).hit_outset_left(), 16);
    assert_eq!(store.row::<Interaction>(n2).hit_outset_top(), 8);
}
