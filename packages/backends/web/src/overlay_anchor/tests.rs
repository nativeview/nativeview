use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, OverlayPlacement};

use super::{clamp_overlay_max_height, needs_js_anchor_fallback, write_overlay_anchor_css};

#[test]
fn clamp_overlay_max_height_respects_author_cap_and_handles_none() {
    use nativeview_store::Length;
    // Author point cap tighter than viewport space -> author cap wins.
    assert_eq!(clamp_overlay_max_height(Some(500.0), Length::points(280.0), 840.0), Some(280.0));
    // Viewport space tighter than author percent cap (`80%` of 840px = 672px).
    assert_eq!(clamp_overlay_max_height(Some(320.0), Length::percent(80.0), 840.0), Some(320.0));
    // Author percent cap tighter than viewport space (`30%` of 800px = 240px).
    assert_eq!(clamp_overlay_max_height(Some(410.0), Length::percent(30.0), 800.0), Some(240.0));
    // Author `AUTO` or zero falls back to computed viewport clamp.
    assert_eq!(clamp_overlay_max_height(Some(410.0), Length::AUTO, 840.0), Some(410.0));
    assert_eq!(clamp_overlay_max_height(Some(410.0), Length::points(0.0), 840.0), Some(410.0));
    // Non-AUTO_SIZE (`None`) stays `None`.
    assert_eq!(clamp_overlay_max_height(None, Length::points(280.0), 840.0), None);
    // AUTO_SIZE always engages fallback even when CSS Anchor Positioning is supported.
    assert!(needs_js_anchor_fallback(
        true,
        true,
        OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE
    ));
    assert!(!needs_js_anchor_fallback(true, true, OverlayFlags::OPEN));

    // Chrome 143+ (supports_css_anchored_queries = true): tactic-only stays pure CSS, Side* activates JS.
    use nativeview_layout::AnchoredFallbackSubtreeRules;
    let none = AnchoredFallbackSubtreeRules::default();
    let tactic_only = AnchoredFallbackSubtreeRules {
        has_tactic_rules: true,
        has_side_rules: false,
        has_layout_rules: false,
    };
    let side_only = AnchoredFallbackSubtreeRules {
        has_tactic_rules: false,
        has_side_rules: true,
        has_layout_rules: false,
    };
    assert!(!super::needs_js_anchored_fallback_state(true, none));
    assert!(!super::needs_js_anchored_fallback_state(true, tactic_only));
    assert!(super::needs_js_anchored_fallback_state(true, side_only));
    // Chrome 125-142 / Safari 26 (supports_css_anchored_queries = false): no rules stays pure CSS!
    assert!(!super::needs_js_anchored_fallback_state(false, none));
    assert!(super::needs_js_anchored_fallback_state(false, tactic_only));
    assert!(super::needs_js_anchored_fallback_state(false, side_only));
}

/// A share is one of the viewport. As one of the room beside the anchor, an overlay near an edge would be squashed
/// instead of flipping.
#[test]
fn a_cap_is_a_share_of_the_viewport() {
    use nativeview_store::Length;
    use nativeview_tables::tables::Layout;

    let css = |width: Length, height: Length, anchor: &str| {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.edit::<Overlay>(node)
            .layer(if anchor.is_empty() { OverlayLayer::Modal } else { OverlayLayer::Popover })
            .placement(OverlayPlacement::BottomStart)
            .anchor_id(anchor)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
        tx.edit::<Layout>(node).max_width(width).max_height(height);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());
        let mut css = String::new();
        write_overlay_anchor_css(&store, node, &mut css);
        css
    };
    for (anchor, margin) in [("day", 16), ("", 32)] {
        for (cap, width, height) in [
            (Length::percent(85.0), "85vw", "85dvh"),
            (Length::percent(33.5), "33.5vw", "33.5dvh"),
            (Length::points(320.0), "320px", "320px"),
            (Length::dvh(50.0), "50dvh", "50dvh"),
        ] {
            let css = css(cap, cap, anchor);
            for expected in [
                format!("max-width:min({width},calc(100vw - {margin}px));"),
                format!("max-height:min({height},calc(100dvh - {margin}px));"),
            ] {
                assert!(css.contains(&expected), "{expected} in {css}");
            }
        }
        let css = css(Length::AUTO, Length::AUTO, anchor);
        assert!(css.contains(&format!("max-height:calc(100dvh - {margin}px);")), "{css}");
    }
}

#[test]
fn auto_size_anchored_overlay_emits_min_width_anchor_size_css() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (auto_node, plain_node) = {
        let mut tx = store.tx();
        let auto_node = tx.create();
        tx.edit::<Overlay>(auto_node)
            .layer(OverlayLayer::Popover)
            .placement(OverlayPlacement::BottomStart)
            .anchor_id("cb-input")
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::AUTO_SIZE);
        let plain_node = tx.create();
        tx.edit::<Overlay>(plain_node)
            .layer(OverlayLayer::Popover)
            .placement(OverlayPlacement::BottomStart)
            .anchor_id("pop-trig")
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
        tx.set_children(NodeId::ROOT, &[auto_node, plain_node]);
        tx.commit_into(&mut changes);
        (auto_node, plain_node)
    };

    let mut css_auto = String::new();
    write_overlay_anchor_css(&store, auto_node, &mut css_auto);
    assert!(
        css_auto.contains("min-width:anchor-size(width);"),
        "AUTO_SIZE anchored overlay must emit min-width:anchor-size(width), got: {css_auto}"
    );

    let mut css_plain = String::new();
    write_overlay_anchor_css(&store, plain_node, &mut css_plain);
    assert!(
        !css_plain.contains("min-width:anchor-size(width);"),
        "non-AUTO_SIZE overlay must not emit min-width:anchor-size(width), got: {css_plain}"
    );
    assert!(
        css_plain.contains("max-width:calc(100vw - 16px);")
            && css_plain.contains("max-height:calc(100dvh - 16px);")
            && css_plain.contains("overflow-y:auto;"),
        "anchored overlay must emit viewport max-width/max-height/overflow-y clamps, got: {css_plain}"
    );
}

#[test]
fn fallback_style_sync_preserves_inline_on_retarget_and_reapplies_on_author_change() {
    use super::{
        fallback_style_sync_action, write_adjacent_anchor_inset_css, FallbackStyleAction,
        FallbackSyncState,
    };

    // Active retarget with unchanged author style must NOT touch DOM `style` (prevents snap).
    assert_eq!(
        fallback_style_sync_action(FallbackSyncState::Active { was_active: true }, false),
        FallbackStyleAction::Skip
    );
    // Active retarget with changed author style rewrites author CSS and re-applies cached fallback.
    assert_eq!(
        fallback_style_sync_action(FallbackSyncState::Active { was_active: true }, true),
        FallbackStyleAction::RewriteAndReapplyFallback
    );
    // First enter only writes when author style changed; exit always rewrites whole.
    assert_eq!(
        fallback_style_sync_action(FallbackSyncState::Active { was_active: false }, false),
        FallbackStyleAction::Skip
    );
    assert_eq!(
        fallback_style_sync_action(FallbackSyncState::Active { was_active: false }, true),
        FallbackStyleAction::RewriteWhole
    );
    assert_eq!(
        fallback_style_sync_action(FallbackSyncState::Exited, false),
        FallbackStyleAction::RewriteWhole
    );
    assert_eq!(
        fallback_style_sync_action(FallbackSyncState::Inactive, false),
        FallbackStyleAction::Skip
    );
    assert_eq!(
        fallback_style_sync_action(FallbackSyncState::Inactive, true),
        FallbackStyleAction::RewriteWhole
    );

    // All 12 adjacent placements emit `position-area:none!important;` + explicit `anchor()`.
    for pl in [
        OverlayPlacement::Top, OverlayPlacement::TopStart, OverlayPlacement::TopEnd,
        OverlayPlacement::Bottom, OverlayPlacement::BottomStart, OverlayPlacement::BottomEnd,
        OverlayPlacement::Left, OverlayPlacement::LeftStart, OverlayPlacement::LeftEnd,
        OverlayPlacement::Right, OverlayPlacement::RightStart, OverlayPlacement::RightEnd,
    ] {
        let mut css = String::new();
        write_adjacent_anchor_inset_css(pl, &mut css);
        assert!(css.starts_with("position-area:none!important;"), "{pl:?}: {css}");
        assert!(css.contains("anchor("), "{pl:?}: {css}");
    }
}

/// On other hosts, the insets of an open overlay are those of the surface. In a page, a surface can be anywhere.
#[test]
fn an_absolute_overlay_belongs_to_the_surface_and_a_fixed_one_to_the_window() {
    use nativeview_store::Length;
    use nativeview_tables::tables::{Layout, Position, register_core_tables};

    // Its insets are left, right, top and bottom.
    let css_of = |position: Position, insets: [Option<f32>; 4], options: OverlayFlags| {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        let [left, right, top, bottom] = insets.map(|inset| inset.map_or(Length::AUTO, Length::points));
        tx.edit::<Layout>(node).position(position).inset_left(left).inset_right(right).inset_top(top).inset_bottom(bottom);
        tx.edit::<Overlay>(node).layer(OverlayLayer::Hint).options(options);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());
        let mut css = String::new();
        write_overlay_anchor_css(&store, node, &mut css);
        css
    };
    let nowhere = [None; 4];
    assert_eq!(css_of(Position::Fixed, nowhere, OverlayFlags::OPEN), "position:fixed;");
    assert_eq!(css_of(Position::Absolute, nowhere, OverlayFlags::NONE), "display:none;");
    let on_surface = "position:fixed;position-anchor:--nv-surface;position-area:center;";
    for (insets, x, y) in [
        (nowhere, "unsafe left", "unsafe start"),
        ([Some(0.0), None, Some(0.0), None], "unsafe left", "unsafe start"),
        ([None, Some(8.0), None, Some(8.0)], "unsafe right", "unsafe end"),
        // Between two insets, it is as wide as there is room.
        ([Some(0.0), Some(0.0), Some(4.0), Some(4.0)], "stretch", "stretch"),
    ] {
        let expected = format!("{on_surface}justify-self:{x};align-self:{y};");
        assert_eq!(css_of(Position::Absolute, insets, OverlayFlags::OPEN), expected);
    }
}

/// The same places as `position-area` gives in a browser that has it.
#[test]
fn without_anchor_positioning_an_overlay_is_placed_on_its_surface() {
    use super::place_on_surface;
    use nativeview_layout::overlay::{Rect, Size};
    use nativeview_store::Length;

    let (pt, auto) = (Length::points, Length::AUTO);
    // The surface is as wide as it is high, and the overlay too, so both axes give the same distance.
    let surface = Rect::new(100.0, 50.0, 200.0, 200.0);
    let size = Size::new(40.0, 40.0);
    for (name, axis, start, own) in [
        ("no inset", [auto, auto, auto], 0.0, None),
        ("start", [pt(10.0), auto, pt(40.0)], 10.0, None),
        ("outside", [pt(-10.0), auto, auto], -10.0, None),
        ("end", [auto, pt(10.0), auto], 150.0, None),
        ("both", [pt(10.0), pt(20.0), auto], 10.0, Some(170.0)),
        ("both, no room", [pt(150.0), pt(100.0), auto], 150.0, Some(0.0)),
        ("both, with a size", [pt(10.0), pt(20.0), pt(40.0)], 10.0, None),
        ("percent", [Length::percent(25.0), auto, auto], 50.0, None),
        ("half as wide", [auto, pt(10.0), Length::percent(50.0)], 90.0, Some(100.0)),
    ] {
        let expected = ((100.0 + start, 50.0 + start), [own, own]);
        assert_eq!(place_on_surface(surface, size, [axis, axis]), expected, "{name}");
    }
}
