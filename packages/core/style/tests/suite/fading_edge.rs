//! Tests for `fading-edge-*` utilities and conditional-only scroll-rule `Scroll` materialization.

use nativeview_abi::ScrollEvent;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_style::{StyleEnv, ThemeOverride, ThemeValues, TokenId, tw};
use nativeview_tables::StyleRules;
use nativeview_tables::tables::{Responsive, Scroll, ScrollAxes, register_core_tables};

#[test]
fn conditional_only_fading_edge_materializes_scroll_row_with_derived_axes() {
    register_core_tables();
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let h_node = tx.create();
    let v_node = tx.create();
    let non_scroll = tx.create();

    let h_style = tw!("overflow-x-auto md:fading-edge-6").resolve(&theme, &env);
    h_style.apply_to_tx(&mut tx, h_node);

    let v_style = tw!("overflow-y-scroll hover:fading-edge-[20px]").resolve(&theme, &env);
    v_style.apply_to_tx(&mut tx, v_node);

    // Without scrollable overflow, a conditional fading-edge rule must NOT create a bogus Scroll row.
    let no_scroll_style = tw!("overflow-hidden md:fading-edge-6").resolve(&theme, &env);
    no_scroll_style.apply_to_tx(&mut tx, non_scroll);

    tx.commit_into(&mut changes);

    let h_sc = store
        .try_row::<Scroll>(h_node)
        .expect("conditional fading-edge on overflow-x-auto must materialize Scroll");
    assert_eq!(h_sc.axes(), ScrollAxes::Horizontal);
    assert_eq!(h_sc.fading_edge_length(), 0.0);
    let h_rules_id = store
        .try_row::<Responsive>(h_node)
        .expect("Responsive row")
        .style_rules();
    let h_rules = store
        .resource::<StyleRules>(h_rules_id)
        .expect("StyleRules resource");
    assert_eq!(h_rules.len(), 1);
    assert_eq!(
        h_rules
            .iter()
            .next()
            .unwrap()
            .patch
            .get_prop(Scroll::FADING_EDGE_LENGTH),
        Some(24.0)
    );

    let v_sc = store
        .try_row::<Scroll>(v_node)
        .expect("conditional fading-edge on overflow-y-scroll must materialize Scroll");
    assert_eq!(v_sc.axes(), ScrollAxes::Vertical);
    assert_eq!(v_sc.fading_edge_length(), 0.0);

    assert!(
        !store.has::<Scroll>(non_scroll),
        "non-scrollable node must not materialize a Scroll row"
    );
}

#[test]
fn base_fading_edge_utilities_write_expected_lengths() {
    register_core_tables();
    let theme = ThemeValues::light()
        .with_override(&ThemeOverride::new().custom_length(TokenId::of("--fade"), 18.0));
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let n1 = tx.create();
    let n2 = tx.create();
    let n3 = tx.create();
    let n4 = tx.create();

    tw!("overflow-x-auto fading-edge-6").resolve(&theme, &env).apply_to_tx(&mut tx, n1);
    tw!("overflow-x-auto fading-edge-[1.5rem]").resolve(&theme, &env).apply_to_tx(&mut tx, n2);
    tw!("overflow-x-auto fading-edge-(--fade)").resolve(&theme, &env).apply_to_tx(&mut tx, n3);
    tw!("overflow-x-auto fading-edge-6 fading-edge-none").resolve(&theme, &env).apply_to_tx(&mut tx, n4);
    tx.commit_into(&mut changes);

    assert_eq!(store.try_row::<Scroll>(n1).unwrap().fading_edge_length(), 24.0);
    assert_eq!(store.try_row::<Scroll>(n2).unwrap().fading_edge_length(), 24.0);
    assert_eq!(store.try_row::<Scroll>(n3).unwrap().fading_edge_length(), 18.0);
    assert_eq!(store.try_row::<Scroll>(n4).unwrap().fading_edge_length(), 0.0);
}

#[test]
fn reactive_overflow_hidden_detaches_style_materialized_scroll_row() {
    register_core_tables();
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let base_node = tx.create();
    let rule_node = tx.create();
    let overridden_node = tx.create();

    let s_base = tw!("overflow-x-auto fading-edge-6").resolve(&theme, &env);
    let s_rule = tw!("overflow-x-auto md:fading-edge-6").resolve(&theme, &env);
    let s_hidden = tw!("overflow-hidden").resolve(&theme, &env);

    s_base.apply_to_tx(&mut tx, base_node);
    s_rule.apply_to_tx(&mut tx, rule_node);
    // Standalone ScrollProps::axes override must NOT be detached by style updates.
    tx.edit::<Scroll>(overridden_node).axes(ScrollAxes::Horizontal);
    let mut ov = nativeview_style::StyleOverrideMask::EMPTY;
    ov.mark_extra(nativeview_style::OVERRIDE_SCROLL_AXES);
    s_base.apply_to_tx_with_prev(None, &mut tx, overridden_node, Some(&ov));
    tx.commit_into(&mut changes);

    assert_eq!(store.try_row::<Scroll>(base_node).unwrap().axes(), ScrollAxes::Horizontal);
    assert_eq!(store.try_row::<Scroll>(rule_node).unwrap().axes(), ScrollAxes::Horizontal);
    assert_eq!(store.try_row::<Scroll>(overridden_node).unwrap().fading_edge_length(), 24.0);

    let mut tx = store.tx();
    s_base.clear_diff_from(Some(&s_hidden), &mut tx, base_node, None);
    s_hidden.apply_to_tx_with_prev(Some(&s_base), &mut tx, base_node, None);
    s_rule.clear_diff_from(Some(&s_hidden), &mut tx, rule_node, None);
    s_hidden.apply_to_tx_with_prev(Some(&s_rule), &mut tx, rule_node, None);
    s_base.clear_diff_from(Some(&s_hidden), &mut tx, overridden_node, Some(&ov));
    s_hidden.apply_to_tx_with_prev(Some(&s_base), &mut tx, overridden_node, Some(&ov));
    tx.commit_into(&mut changes);

    assert!(
        !store.has::<Scroll>(base_node),
        "switching overflow-x-auto fading-edge-6 -> overflow-hidden must detach style-materialized Scroll"
    );
    assert!(
        !store.has::<Scroll>(rule_node),
        "switching overflow-x-auto md:fading-edge-6 -> overflow-hidden must detach style-materialized Scroll"
    );
    let ov_sc = store
        .try_row::<Scroll>(overridden_node)
        .expect("standalone OVERRIDE_SCROLL_AXES must preserve Scroll row");
    assert_eq!(ov_sc.axes(), ScrollAxes::Horizontal);
    assert_eq!(ov_sc.fading_edge_length(), 0.0);
}

#[test]
fn scroll_props_owned_and_de_morgan_transitions_preserve_scroll_rows() {
    register_core_tables();
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let owned_hover = tx.create();
    let owned_fade = tx.create();
    let owned_hidden = tx.create();
    let style_keep_scroll = tx.create();

    let mut owned_ov = nativeview_style::StyleOverrideMask::EMPTY;
    owned_ov.mark_extra(nativeview_style::OVERRIDE_SCROLL_OWNED);

    // 1. ScrollProps::new() + `bg-primary hover:bg-primary/90` -> `bg-surface`
    tx.edit::<Scroll>(owned_hover).axes(ScrollAxes::Vertical);
    let s_hover = tw!("bg-primary hover:bg-primary/90").resolve(&theme, &env);
    let s_surface = tw!("bg-surface").resolve(&theme, &env);
    s_hover.apply_to_tx_with_prev(None, &mut tx, owned_hover, Some(&owned_ov));

    // 2. ScrollProps::new() + `fading-edge-6` -> `fading-edge-4`
    tx.edit::<Scroll>(owned_fade).axes(ScrollAxes::Vertical);
    let s_fe6 = tw!("fading-edge-6").resolve(&theme, &env);
    let s_fe4 = tw!("fading-edge-4").resolve(&theme, &env);
    s_fe6.apply_to_tx_with_prev(None, &mut tx, owned_fade, Some(&owned_ov));

    // 3. ScrollProps::new() + `overflow-hidden`
    tx.edit::<Scroll>(owned_hidden).axes(ScrollAxes::Vertical);
    let s_hidden = tw!("overflow-hidden").resolve(&theme, &env);
    s_hidden.apply_to_tx_with_prev(None, &mut tx, owned_hidden, Some(&owned_ov));

    // 4. Style-only `overflow-x-auto fading-edge-6` -> `overflow-x-auto` (De Morgan fix)
    let s_ox_fe6 = tw!("overflow-x-auto fading-edge-6").resolve(&theme, &env);
    let s_ox = tw!("overflow-x-auto").resolve(&theme, &env);
    s_ox_fe6.apply_to_tx(&mut tx, style_keep_scroll);
    tx.commit_into(&mut changes);

    assert_eq!(store.try_row::<Scroll>(owned_fade).unwrap().fading_edge_length(), 24.0);
    assert_eq!(store.try_row::<Scroll>(owned_hidden).unwrap().axes(), ScrollAxes::Vertical);

    let mut tx = store.tx();
    s_hover.clear_diff_from(Some(&s_surface), &mut tx, owned_hover, Some(&owned_ov));
    s_surface.apply_to_tx_with_prev(Some(&s_hover), &mut tx, owned_hover, Some(&owned_ov));

    s_fe6.clear_diff_from(Some(&s_fe4), &mut tx, owned_fade, Some(&owned_ov));
    s_fe4.apply_to_tx_with_prev(Some(&s_fe6), &mut tx, owned_fade, Some(&owned_ov));

    s_ox_fe6.clear_diff_from(Some(&s_ox), &mut tx, style_keep_scroll, None);
    s_ox.apply_to_tx_with_prev(Some(&s_ox_fe6), &mut tx, style_keep_scroll, None);
    tx.commit_into(&mut changes);

    assert_eq!(
        store.try_row::<Scroll>(owned_hover).expect("ScrollProps must survive hover:bg clear").axes(),
        ScrollAxes::Vertical
    );
    let sc_fe = store.try_row::<Scroll>(owned_fade).expect("ScrollProps must survive fading-edge update");
    assert_eq!(sc_fe.axes(), ScrollAxes::Vertical);
    assert_eq!(sc_fe.fading_edge_length(), 16.0);
    assert_eq!(
        store.try_row::<Scroll>(owned_hidden).expect("ScrollProps must survive overflow-hidden").axes(),
        ScrollAxes::Vertical
    );
    let sc_ox = store
        .try_row::<Scroll>(style_keep_scroll)
        .expect("overflow-x-auto fading-edge-6 -> overflow-x-auto must keep Scroll row");
    assert_eq!(sc_ox.axes(), ScrollAxes::Horizontal);
    assert_eq!(sc_ox.fading_edge_length(), 0.0);
}

#[test]
fn split_scroll_chrome_and_viewport_separates_inner_flex_layout_and_mirrors_direction() {
    register_core_tables();
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let (outer_spec, inner_spec) = tw!(
        "rounded-lg bg-subtle border border-border max-h-[200px] gap-3 px-4 py-2 justify-center items-center"
    )
    .split_scroll_chrome_and_viewport();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let o = tx.create();
    let i = tx.create();
    let (o_nv, i_nv) = nativeview_style::TypedStyle::new()
        .direction(nativeview_tables::LayoutDirection::Rtl)
        .padding_x(12.0)
        .split_scroll_chrome_and_viewport();
    outer_spec.resolve(&theme, &env).merge(&o_nv).apply_to_tx(&mut tx, o);
    inner_spec.resolve(&theme, &env).merge(&i_nv).apply_to_tx(&mut tx, i);
    tx.commit_into(&mut changes);

    let ol = store.try_row::<nativeview_tables::tables::Layout>(o).unwrap();
    let il = store.try_row::<nativeview_tables::tables::Layout>(i).unwrap();
    let ov = store.try_row::<nativeview_tables::tables::Visual>(o).unwrap();
    assert!(ov.border_width() > 0.0 && ov.border_radius() > 0.0);
    assert_eq!(ol.padding_left(), nativeview_store::Length::ZERO);
    assert_eq!(ol.padding_top(), nativeview_store::Length::ZERO);
    assert_eq!(ol.direction(), nativeview_tables::tables::Direction::Rtl);
    assert_eq!(il.padding_left(), nativeview_store::Length::points(12.0));
    assert_eq!(il.padding_top(), nativeview_store::Length::points(8.0));
    assert_eq!(il.column_gap(), nativeview_store::Length::points(12.0));
    assert_eq!(il.justify_content(), nativeview_tables::tables::JustifyContent::Center);
    assert_eq!(il.align_items(), nativeview_tables::tables::AlignItems::Center);
    assert_eq!(il.direction(), nativeview_tables::tables::Direction::Rtl);
}

/// A box that scrolls only some of the time, for example beside a text in a wide window.
#[test]
fn a_box_that_scrolls_no_more_keeps_who_listens_and_where_the_app_wants_it_to_be() {
    register_core_tables();
    let (theme, env) = (ThemeValues::light(), StyleEnv::default());
    let scrolls = tw!("overflow-y-auto fading-edge-6").resolve(&theme, &env);
    let stands = tw!("overflow-visible").resolve(&theme, &env);
    for owner in ["a listener", "a request", "a virtual list", "nobody"] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut tx = store.tx();
        let node = tx.create();
        scrolls.apply_to_tx(&mut tx, node);
        let row = tx.edit::<Scroll>(node);
        let _ = match owner {
            "a listener" => row.listen(ScrollEvent::Scroll),
            "a request" => row.requested_scroll_y(Some(40.0)).requested_scroll_seq(3),
            "a virtual list" => row.virtual_total_height(Some(900.0)),
            _ => row,
        };
        let kept = |tx: &nativeview_store::Transaction<'_>| {
            let row = tx.store().row::<Scroll>(node);
            (row.listeners().contains(ScrollEvent::Scroll), row.requested_scroll_y(), row.requested_scroll_seq(), row.virtual_total_height())
        };
        let before = kept(&tx);
        for (from, to, axes, edge) in [(&scrolls, &stands, ScrollAxes::None, 0.0), (&stands, &scrolls, ScrollAxes::Vertical, 24.0)] {
            from.clear_diff_from(Some(to), &mut tx, node, None);
            to.apply_to_tx_with_prev(Some(from), &mut tx, node, None);
            if let Some(row) = tx.store().try_row::<Scroll>(node) {
                assert_eq!((row.axes(), row.fading_edge_length()), (axes, edge), "{owner}");
            }
            assert_eq!(kept(&tx), before, "{owner}");
            assert_eq!(tx.store().has::<Scroll>(node), owner != "nobody" || axes != ScrollAxes::None, "{owner}");
        }
        tx.commit_into(&mut changes);
    }
}
