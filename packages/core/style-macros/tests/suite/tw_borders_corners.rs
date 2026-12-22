//! End-to-end `tw!` lowering tests for S7: per-side borders, `border-*`/`outline-*` stroke
//! styles, decoupled `ring` + `ring-offset-<color>` + `ring-inset`, logical & per-corner
//! `rounded-*`, composable `corner-shape`, and parent-authored `divide-*`.

use nativeview_abi::ColorRgba;
use nativeview_store::{Rgba, SemanticColorSlot};
use nativeview_style::{
    tw, BorderStyle, BoxShape, CornerShapeKind, SemanticColor, StyleEnv, StyleSpec, ThemeValues,
};
use nativeview_tables::rules::StructuralFlags;
use nativeview_tables::tables::{
    SEM_SLOT_LEFT, SEM_SLOT_RING, SEM_SLOT_RING_OFFSET, SEM_SLOT_TOP,
};

#[test]
fn per_side_borders_styles_and_logical_inline_lower_cleanly() {
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let s = tw!("border-t-2 border-t-red-500 border-b-4 border-b-dashed border-s-[3px] border-e-blue-500 border-dotted")
        .resolve(&theme, &env);
    assert_eq!(s.style().border_style, BorderStyle::Dotted);
    let bb = s.box_borders_value().expect("box_borders");
    // `border-dotted` came last so uniform border_style clears earlier per-side style overrides.
    assert_eq!(bb.side_style_mask, 0);
    assert_eq!(bb.widths[0], 2.0);
    assert_eq!(bb.colors[0], Rgba::from(ColorRgba::rgb(0xef, 0x44, 0x44)));
    assert_eq!(bb.widths[2], 4.0);
    assert_eq!(bb.widths[3], 3.0);
    assert!(bb.logical_inline);
    assert_eq!(bb.colors[1], Rgba::from(ColorRgba::rgb(0x3b, 0x82, 0xf6)));

    // Per-side style after uniform style preserves the per-side override.
    let s2 = tw!("border-solid border-t-2 border-t-dashed border-b-double").resolve(&theme, &env);
    let bb2 = s2.box_borders_value().expect("box_borders");
    assert_eq!(bb2.styles[0], BorderStyle::Dashed);
    assert_eq!(bb2.styles[2], BorderStyle::Double);
    assert_ne!(bb2.side_style_mask & (1 << 0), 0);
    assert_ne!(bb2.side_style_mask & (1 << 2), 0);
}

#[test]
fn decoupled_ring_and_outline_never_collide_and_stay_pure_semantic() {
    let spec = tw!(
        "outline-2 outline-dashed outline-destructive outline-offset-4 \
         ring-2 ring-ring/50 ring-offset-2 ring-offset-background ring-inset"
    );
    assert!(
        matches!(spec, StyleSpec::Semantic { .. }),
        "semantic ring + ring-offset + outline must stay StyleSpec::Semantic"
    );

    let theme = ThemeValues::light();
    let s = spec.resolve(&theme, &StyleEnv::default());
    assert_eq!(s.style().outline_width, 2.0);
    assert_eq!(s.style().outline_style, BorderStyle::Dashed);
    assert_eq!(s.style().outline_offset, 4.0);
    assert_eq!(
        s.semantic_colors().outline_color,
        SemanticColorSlot::role(SemanticColor::Destructive.index() as u8)
    );

    let bb = s.box_borders_value().expect("ring box_borders");
    assert_eq!(bb.ring_width, 2.0);
    assert_eq!(bb.ring_offset_width, 2.0);
    assert!(bb.ring_inset);
    assert_eq!(
        bb.semantic_slots[SEM_SLOT_RING],
        SemanticColorSlot::role_alpha(SemanticColor::Ring.index() as u8, 0.5)
    );
    assert_eq!(
        bb.semantic_slots[SEM_SLOT_RING_OFFSET],
        SemanticColorSlot::role(SemanticColor::Background.index() as u8)
    );
}

#[test]
fn per_corner_and_logical_rounded_compose_with_corner_shape() {
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let s = tw!("rounded-s-xl corner-scoop").resolve(&theme, &env);
    assert!(s.style().corners_logical);
    assert_eq!(s.style().corner_shape, CornerShapeKind::Scoop);
    match s.border_shape_value() {
        Some(BoxShape::Rect { corners }) => {
            assert_eq!(corners.map(|c| c.radius.px), [12.0, 0.0, 0.0, 12.0]);
        }
        other => panic!("expected Rect border_shape, got {other:?}"),
    }

    let ss_ee = tw!("rounded-ss-[10px] rounded-ee-[18px] corner-square").resolve(&theme, &env);
    assert!(ss_ee.style().corners_logical);
    assert_eq!(ss_ee.style().corner_shape, CornerShapeKind::Square);
    match ss_ee.border_shape_value() {
        Some(BoxShape::Rect { corners }) => {
            assert_eq!(corners.map(|c| c.radius.px), [10.0, 0.0, 18.0, 0.0]);
        }
        other => panic!("expected Rect border_shape, got {other:?}"),
    }
}

#[test]
fn divide_utilities_lower_to_children_not_first_rules() {
    let spec = tw!("divide-y-2 divide-dashed divide-border");
    assert!(
        matches!(spec, StyleSpec::Semantic { .. }),
        "divide with semantic color must stay StyleSpec::Semantic"
    );
    let s = spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    assert_eq!(s.style_rules().len(), 1);
    let rule = &s.style_rules()[0];
    assert!(rule
        .predicate
        .state
        .structural
        .contains(StructuralFlags::CHILDREN_NOT_FIRST));
    let bb = rule.patch.box_borders.expect("divide box_borders");
    assert_eq!(bb.widths[0], 2.0);
    assert_eq!(bb.styles[0], BorderStyle::Dashed);
    assert_eq!(
        bb.semantic_slots[SEM_SLOT_TOP],
        SemanticColorSlot::role(SemanticColor::Border.index() as u8)
    );

    let rev = tw!("divide-x-4 divide-x-reverse divide-red-500")
        .resolve(&ThemeValues::light(), &StyleEnv::default());
    let rev_bb = rev.style_rules()[0].patch.box_borders.expect("divide-x-reverse");
    assert!(rev_bb.logical_inline);
    assert_eq!(rev_bb.widths[1], 4.0, "divide-x-reverse targets inline-end (index 1)");
    assert_eq!(rev_bb.colors[1], Rgba::from(ColorRgba::rgb(0xef, 0x44, 0x44)));

    let fwd = tw!("divide-x divide-border").resolve(&ThemeValues::light(), &StyleEnv::default());
    let fwd_bb = fwd.style_rules()[0].patch.box_borders.expect("divide-x");
    assert!(fwd_bb.logical_inline);
    assert_eq!(fwd_bb.widths[3], 1.0, "divide-x targets inline-start (index 3)");
    assert_eq!(
        fwd_bb.semantic_slots[SEM_SLOT_LEFT],
        SemanticColorSlot::role(SemanticColor::Border.index() as u8)
    );

    // Standalone conditional `md:divide-x-reverse` inherits base `divide-x-4` width and swaps
    // inline-start (3 -> 0px) to inline-end (1 -> 4px).
    let cond_rev = tw!("divide-x-4 md:divide-x-reverse")
        .resolve(&ThemeValues::light(), &StyleEnv::default());
    assert_eq!(cond_rev.style_rules().len(), 2);
    let md_bb = cond_rev.style_rules()[1].patch.box_borders.expect("md:divide-x-reverse");
    assert!(md_bb.logical_inline);
    assert_eq!(md_bb.widths[3], 0.0, "md:divide-x-reverse clears inline-start width");
    assert_eq!(md_bb.widths[1], 4.0, "md:divide-x-reverse moves base width 4 to inline-end");
}
