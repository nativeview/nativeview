//! Deep unit & edge-case tests for `nativeview_tables::interaction` and table-generic `RowPatch`.

use std::mem::{align_of, size_of};

use nativeview_abi::ColorRgba;
use nativeview_tables::interaction::{
    visit_state_rules_in_cascade, CursorKind, InteractionState, StateStyleRule,
};
use nativeview_tables::tables::Interaction;
use nativeview_tables::tables::{Display, Layout, StateRules, StateRulesView, Visual};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_store::{FlatResource, Length, Rgba, ValidatedWords};

/// Every patch `visit_state_rules_in_cascade` yields for `state`, merged in visit order (later
/// patches win), so assertions read the cascade's own output.
fn cascaded(rules: StateRulesView<'_>, state: InteractionState) -> RowPatch {
    let mut merged = RowPatch::new();
    visit_state_rules_in_cascade(rules, state, |p| merged.merge_view(p));
    merged
}

fn flat(rules: &[StateStyleRule]) -> Vec<u32> {
    let mut words = Vec::new();
    assert!(StateRules::new(rules.to_vec()).write_words(&mut words));
    words
}

fn view(words: &[u32]) -> StateRulesView<'_> {
    StateRules::view(ValidatedWords::try_new(words).expect("valid StateRules"))
}

#[test]
fn interaction_state_layout_bitops_and_cascade_ordering() {
    assert_eq!(size_of::<InteractionState>(), 4);
    assert_eq!(align_of::<InteractionState>(), 4);

    assert!(InteractionState::NONE.is_empty());
    assert!(!InteractionState::NONE.matches(InteractionState::ALL));
    assert!(!InteractionState::NONE.matches(InteractionState::NONE));
    assert_eq!(InteractionState::from_bits_truncate(u32::MAX), InteractionState::ALL);

    // Strict cascade priority: Group < Semantic < FocusWithin < Hover < Focus < FocusVisible < Active < DragOver < Disabled.
    let ordered = [
        InteractionState::GROUP_OPEN,
        InteractionState::GROUP_HOVER,
        InteractionState::GROUP_FOCUS_WITHIN,
        InteractionState::GROUP_FOCUS,
        InteractionState::GROUP_FOCUS_VISIBLE,
        InteractionState::GROUP_ACTIVE,
        InteractionState::GROUP_DISABLED,
        InteractionState::READ_ONLY,
        InteractionState::CHECKED,
        InteractionState::INDETERMINATE,
        InteractionState::SELECTED,
        InteractionState::OPEN,
        InteractionState::INVALID,
        InteractionState::FOCUS_WITHIN,
        InteractionState::HOVER,
        InteractionState::FOCUS,
        InteractionState::FOCUS_VISIBLE,
        InteractionState::ACTIVE,
        InteractionState::DRAG_OVER,
        InteractionState::DISABLED,
    ];
    for pair in ordered.windows(2) {
        assert!(
            pair[0].cascade_order() < pair[1].cascade_order(),
            "{:?} must precede {:?}",
            pair[0],
            pair[1]
        );
    }
    assert_eq!(InteractionState::NONE.cascade_tier(), None);
    assert_eq!(InteractionState::GROUP_HOVER.cascade_tier(), Some(0));
    assert_eq!(InteractionState::OPEN.cascade_tier(), Some(1));
    assert_eq!(InteractionState::FOCUS_WITHIN.cascade_tier(), Some(2));
    assert_eq!(InteractionState::HOVER.cascade_tier(), Some(3));
    assert_eq!(InteractionState::FOCUS.cascade_tier(), Some(4));
    assert_eq!(InteractionState::FOCUS_VISIBLE.cascade_tier(), Some(5));
    assert_eq!(InteractionState::ACTIVE.cascade_tier(), Some(6));
    assert_eq!(InteractionState::DRAG_OVER.cascade_tier(), Some(7));
    assert_eq!(InteractionState::DISABLED.cascade_tier(), Some(8));

    // Group projection maps ancestor states into child GROUP_* bits.
    let projected = InteractionState::from_group_ancestor(
        InteractionState::OPEN
            | InteractionState::HOVER
            | InteractionState::FOCUS_WITHIN
            | InteractionState::ACTIVE,
    );
    assert_eq!(
        projected,
        InteractionState::GROUP_OPEN
            | InteractionState::GROUP_HOVER
            | InteractionState::GROUP_FOCUS_WITHIN
            | InteractionState::GROUP_ACTIVE
    );
    assert!(projected.has_group());
    assert!(!projected.has_semantic());
    assert!(InteractionState::CHECKED.has_semantic());

    // Compound matching & cascade priority over constituents.
    let hf = InteractionState::HOVER | InteractionState::FOCUS_VISIBLE;
    assert!(hf.contains(InteractionState::HOVER));
    assert!(hf.contains(InteractionState::FOCUS_VISIBLE));
    assert!(!hf.contains(InteractionState::ACTIVE));
    assert!(hf.matches(InteractionState::HOVER | InteractionState::FOCUS_VISIBLE | InteractionState::FOCUS));
    assert!(!hf.matches(InteractionState::HOVER));
    assert!(!hf.matches(InteractionState::FOCUS_VISIBLE));
    assert!(hf.cascade_order() > InteractionState::HOVER.cascade_order());
    assert!(hf.cascade_order() > InteractionState::FOCUS_VISIBLE.cascade_order());
    assert!(hf.cascade_order() < InteractionState::ACTIVE.cascade_order());
    assert_eq!(hf.cascade_tier(), Some(5));

    // Bitwise operators round-trip cleanly.
    let mut s = InteractionState::HOVER;
    s |= InteractionState::ACTIVE;
    assert_eq!(s & InteractionState::ACTIVE, InteractionState::ACTIVE);
    assert_eq!(s ^ InteractionState::HOVER, InteractionState::ACTIVE);
    assert_eq!((!InteractionState::NONE), InteractionState::ALL);
    s &= InteractionState::HOVER;
    assert_eq!(s, InteractionState::HOVER);
}

#[test]
fn cursor_kind_roundtrips_u8_and_css_keywords() {
    let expected = [
        (0u8, CursorKind::Auto, "auto"),
        (1, CursorKind::Default, "default"),
        (2, CursorKind::Pointer, "pointer"),
        (3, CursorKind::Text, "text"),
        (4, CursorKind::Grab, "grab"),
        (5, CursorKind::Grabbing, "grabbing"),
        (6, CursorKind::NotAllowed, "not-allowed"),
        (7, CursorKind::ColResize, "col-resize"),
        (8, CursorKind::RowResize, "row-resize"),
        (9, CursorKind::Move, "move"),
        (10, CursorKind::Crosshair, "crosshair"),
        (11, CursorKind::Progress, "progress"),
        (12, CursorKind::Wait, "wait"),
        (13, CursorKind::Copy, "copy"),
        (14, CursorKind::Alias, "alias"),
    ];
    for (raw, kind, kw) in expected {
        assert_eq!(kind as u8, raw);
        assert_eq!(CursorKind::try_from_word(u32::from(raw)), Some(kind));
        assert_eq!(CursorKind::parse_css(kw), Some(kind));
        assert_eq!(CursorKind::parse_css(&format!("  {}  ", kw.to_ascii_uppercase())), Some(kind));
    }
    assert_eq!(CursorKind::try_from_word(15), None);
    assert_eq!(CursorKind::try_from_word(255), None);
    assert_eq!(CursorKind::parse_css("invalid-cursor"), None);
}

#[test]
fn unified_row_patch_resolves_cascade_priority_compounds_and_large_rule_lists() {
    let _ = RowPatch::new().display(Display::None).cursor(CursorKind::Wait);

    // Deliberately registered in reverse priority order to prove cascade priority wins over order.
    let rules = [
        StateStyleRule::new(
            InteractionState::DISABLED,
            RowPatch::new()
                .bg(ColorRgba::rgb(100, 100, 100))
                .opacity(0.4)
                .cursor(CursorKind::NotAllowed),
        ),
        StateStyleRule::new(
            InteractionState::ACTIVE,
            RowPatch::new()
                .bg(ColorRgba::rgb(30, 64, 175))
                .cursor(CursorKind::Grabbing),
        ),
        StateStyleRule::new(
            InteractionState::HOVER | InteractionState::FOCUS_VISIBLE,
            RowPatch::new()
                .bg(ColorRgba::rgb(14, 165, 233))
                .border(3.0, ColorRgba::rgb(250, 204, 21)),
        ),
        StateStyleRule::new(
            InteractionState::FOCUS_VISIBLE,
            RowPatch::new()
                .bg(ColorRgba::rgb(56, 189, 248))
                .border(2.0, ColorRgba::rgb(56, 189, 248)),
        ),
        StateStyleRule::new(
            InteractionState::FOCUS,
            RowPatch::new().border_color(ColorRgba::rgb(99, 102, 241)),
        ),
        StateStyleRule::new(
            InteractionState::HOVER,
            RowPatch::new()
                .bg(ColorRgba::rgb(59, 130, 246))
                .cursor(CursorKind::Pointer),
        ),
    ];
    let rules_words = flat(&rules);
    let rules = view(&rules_words);

    let bg = |p: &RowPatch| p.get_prop(Visual::BACKGROUND);
    let cursor = |p: &RowPatch| p.get_prop(Interaction::CURSOR);

    // No state -> nothing visited.
    assert!(cascaded(rules, InteractionState::NONE).is_empty());

    // Hover only.
    let hover = cascaded(rules, InteractionState::HOVER);
    assert_eq!(bg(&hover), Some(Rgba::rgb(59, 130, 246)));
    assert_eq!(cursor(&hover), Some(CursorKind::Pointer));

    // Hover + Focus: Focus border color layers on top of Hover background.
    let hf = cascaded(rules, InteractionState::HOVER | InteractionState::FOCUS);
    assert_eq!(bg(&hf), Some(Rgba::rgb(59, 130, 246)));
    assert_eq!(hf.get_prop(Visual::BORDER_COLOR), Some(Rgba::rgb(99, 102, 241)));

    // Hover + Focus + FocusVisible: compound `HOVER | FOCUS_VISIBLE` beats both single HOVER and single FOCUS_VISIBLE.
    let hfv = cascaded(
        rules,
        InteractionState::HOVER | InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE,
    );
    assert_eq!(bg(&hfv), Some(Rgba::rgb(14, 165, 233)));
    assert_eq!(hfv.get_prop(Visual::BORDER_WIDTH), Some(3.0));
    assert_eq!(hfv.get_prop(Visual::BORDER_COLOR), Some(Rgba::rgb(250, 204, 21)));

    // Active beats Hover | FocusVisible on overlapping fields (background + cursor), preserving border.
    let act = cascaded(
        rules,
        InteractionState::HOVER | InteractionState::FOCUS_VISIBLE | InteractionState::ACTIVE,
    );
    assert_eq!(bg(&act), Some(Rgba::rgb(30, 64, 175)));
    assert_eq!(act.get_prop(Visual::BORDER_WIDTH), Some(3.0));
    assert_eq!(
        cursor(&cascaded(rules, InteractionState::HOVER | InteractionState::ACTIVE)),
        Some(CursorKind::Grabbing)
    );

    // Disabled beats everything on overlapping fields.
    let dis = cascaded(rules, InteractionState::ALL);
    assert_eq!(bg(&dis), Some(Rgba::rgb(100, 100, 100)));
    assert_eq!(dis.get_prop(Visual::OPACITY), Some(0.4));
    assert_eq!(cursor(&dis), Some(CursorKind::NotAllowed));

    // Layout fields cascade through the same visit.
    let layout_rules = [StateStyleRule::new(
        InteractionState::HOVER,
        RowPatch::new().gap(12.0).padding(8.0).opacity(0.9),
    )];
    let lay = cascaded(view(&flat(&layout_rules)), InteractionState::HOVER);
    assert_eq!(lay.get_prop(Layout::ROW_GAP), Some(Length::points(12.0)));
    assert_eq!(lay.get_prop(Layout::PADDING_TOP), Some(Length::points(8.0)));
    assert_eq!(lay.get_prop(Visual::OPACITY), Some(0.9));

    // >16 rules exercises the Vec fallback path and preserves tie-break declaration order.
    let mut many = Vec::new();
    for i in 0..20u8 {
        many.push(StateStyleRule::new(
            InteractionState::HOVER,
            RowPatch::new().bg(ColorRgba::rgb(i, i, i)),
        ));
    }
    let patch = cascaded(view(&flat(&many)), InteractionState::HOVER);
    assert_eq!(patch.get_prop(Visual::BACKGROUND), Some(Rgba::rgb(19, 19, 19)));
}

#[test]
fn outline_state_rules_cascade_with_positive_and_negative_offsets() {
    use nativeview_tables::snapshots::{apply_patch_to_visual, VisualSnapshot};

    let rules = [
        StateStyleRule::new(
            InteractionState::FOCUS,
            RowPatch::new()
                .outline(2.0, ColorRgba::rgb(59, 130, 246))
                .outline_offset(-2.0),
        ),
        StateStyleRule::new(
            InteractionState::FOCUS_VISIBLE,
            RowPatch::new()
                .outline_width(3.0)
                .outline_color(ColorRgba::rgb(37, 99, 235))
                .outline_offset(2.0),
        ),
    ];
    let rules_words = flat(&rules);
    let rv = view(&rules_words);

    let mut snap = VisualSnapshot::default();
    let f = cascaded(rv, InteractionState::FOCUS);
    apply_patch_to_visual(&f, &mut snap);
    assert_eq!(snap.outline_width, 2.0);
    assert_eq!(snap.outline_color, ColorRgba::rgb(59, 130, 246));
    assert_eq!(snap.outline_offset, -2.0);

    let mut fv_snap = VisualSnapshot::default();
    let fv = cascaded(rv, InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE);
    apply_patch_to_visual(&fv, &mut fv_snap);
    assert_eq!(fv_snap.outline_width, 3.0);
    assert_eq!(fv_snap.outline_color, ColorRgba::rgb(37, 99, 235));
    assert_eq!(fv_snap.outline_offset, 2.0);
}

#[test]
fn typography_text_decoration_and_font_style_cascade_in_state_rules() {
    use nativeview_tables::tables::{FontStyle, TextDecoration, Typography};

    let rules = [
        StateStyleRule::new(
            InteractionState::HOVER,
            RowPatch::new()
                .text_decoration(TextDecoration::UNDERLINE)
                .font_style(FontStyle::Italic),
        ),
        StateStyleRule::new(
            InteractionState::ACTIVE,
            RowPatch::new().text_decoration(TextDecoration::EMPTY),
        ),
    ];
    let rules_words = flat(&rules);
    let rv = view(&rules_words);

    let hover_patch = cascaded(rv, InteractionState::HOVER);
    assert_eq!(
        hover_patch.get_prop(Typography::TEXT_DECORATION),
        Some(TextDecoration::UNDERLINE)
    );
    assert_eq!(
        hover_patch.get_prop(Typography::FONT_STYLE),
        Some(FontStyle::Italic)
    );

    // Active overrides hover's underline with explicit EMPTY (text-decoration-line: none).
    let active_patch = cascaded(rv, InteractionState::HOVER | InteractionState::ACTIVE);
    assert_eq!(
        active_patch.get_prop(Typography::TEXT_DECORATION),
        Some(TextDecoration::EMPTY)
    );
    assert_eq!(
        active_patch.get_prop(Typography::FONT_STYLE),
        Some(FontStyle::Italic)
    );
}
