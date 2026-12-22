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
    register_core_tables, BorderStyle, CornerShapeKind, Display, Layout, TextDecorationStyle,
    Transform, Typography, Visual,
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
