//! Verification tests for:
//! 1. Full 23-field Web ARIA parity (`visit_accessibility_attrs` == SSR HTML).
//! 2. Declarative pointer capture (`data-nv-capture="primary"`, `WebEventState::capture_count`,
//!    CSS touch-action/user-select reset) & disabled cursor CSS reset.
//! 3. CSS Anchor Positioning (`anchor-name`, `position-anchor`, `position-area`,
//!    `position-try-fallbacks`, UA popover/dialog reset, and JS fallback gating).

use std::collections::BTreeMap;

use nativeview_abi::{EventFlags, EventSet, InteractionEvent};
use nativeview_backend_web::overlay_anchor::{
    css_position_area, needs_js_anchor_fallback, should_reposition_overlay_anchors, write_overlay_anchor_css,
};
use nativeview_backend_web::{
    find_capture_target_in_chain, is_ancestor_disabled, resolve_pointerdown_dispatch,
    visit_accessibility_attrs, write_compositor_css, write_store_node_css, WebBackend,
    WebEventState, ALL_ACCESSIBILITY_ATTRS, NV_BASE_RESET_CSS,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatch};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaAutoComplete, AriaCurrent, AriaHasPopup, AriaLive,
    AriaOrientation, AriaRelations, AriaRole, AriaTriState, DebugId, Interaction, Isolation,
    Layout, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, PointerCaptureMode, Position,
    Transform, Visual,
};

#[test]
fn every_accessibility_attr_emits_identically_in_visitor_and_ssr() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (target, list) = {
        let mut tx = store.tx();
        let node = tx.create();
        tx.edit::<Accessibility>(node)
            .role(Some(AriaRole::ComboBox))
            .level(Some(2))
            .modal(true)
            .live(Some(AriaLive::Assertive))
            .orientation(Some(AriaOrientation::Vertical))
            .autocomplete(Some(AriaAutoComplete::List))
            .has_popup(Some(AriaHasPopup::Listbox))
            .current(Some(AriaCurrent::Page))
            .checked(Some(AriaTriState::Mixed))
            .selected(Some(AriaTriState::True))
            .expanded(Some(AriaTriState::False))
            .pressed(Some(AriaTriState::True))
            .hidden(true)
            .invalid(true)
            .multiselectable(true)
            .busy(true)
            .multiline(true)
            .read_only(true)
            .required(true)
            .label("Country")
            .hint("Choose a country")
            .key_shortcuts("Meta+K")
            .value_text("50 percent")
            .value_now(Some(50.0))
            .value_min(Some(0.0))
            .value_max(Some(100.0));
        tx.set_resource(
            node,
            Accessibility::RELATIONS,
            Some(&AriaRelations {
                controls: "panel-1".into(),
                labelled_by: "heading-1".into(),
                described_by: "hint-1".into(),
                active_descendant: "opt-3".into(),
            }),
        );
        // `start` / `reversed` exist only on an ordered list, never next to the widget attributes.
        let list = tx.create();
        tx.edit::<Accessibility>(list)
            .role(Some(AriaRole::List))
            .ordered(true)
            .list_start(Some(5))
            .reversed(true);
        tx.set_children(NodeId::ROOT, &[node, list]);
        tx.commit_into(&mut changes);
        (node, list)
    };

    let mut visited = BTreeMap::new();
    visit_accessibility_attrs(&store, target, |name, val| {
        assert!(visited.insert(name, val.to_owned()).is_none(), "{name} emitted twice");
    });
    assert!(!visited.contains_key("start") && !visited.contains_key("reversed"));
    visit_accessibility_attrs(&store, list, |name, val| {
        if name != "role" {
            assert!(visited.insert(name, val.to_owned()).is_none(), "{name} emitted twice");
        }
    });

    // The two nodes together carry every attribute the DOM shadow tracks, and nothing else.
    let mut all = ALL_ACCESSIBILITY_ATTRS.to_vec();
    all.sort_unstable();
    assert_eq!(visited.keys().copied().collect::<Vec<_>>(), all);
    let expected: &[(&str, &str)] = &[
        ("role", "combobox"),
        ("aria-level", "2"),
        ("aria-modal", "true"),
        ("aria-live", "assertive"),
        ("aria-orientation", "vertical"),
        ("aria-autocomplete", "list"),
        ("aria-haspopup", "listbox"),
        ("aria-current", "page"),
        ("aria-checked", "mixed"),
        ("aria-selected", "true"),
        ("aria-expanded", "false"),
        ("aria-pressed", "true"),
        ("aria-hidden", "true"),
        ("aria-invalid", "true"),
        ("aria-multiselectable", "true"),
        ("aria-busy", "true"),
        ("aria-multiline", "true"),
        ("aria-readonly", "true"),
        ("aria-required", "true"),
        ("aria-label", "Country"),
        ("aria-description", "Choose a country"),
        ("aria-keyshortcuts", "Meta+K"),
        ("aria-valuetext", "50 percent"),
        ("aria-valuenow", "50"),
        ("aria-valuemin", "0"),
        ("aria-valuemax", "100"),
        ("aria-controls", "panel-1"),
        ("aria-labelledby", "heading-1"),
        ("aria-describedby", "hint-1"),
        ("aria-activedescendant", "opt-3"),
        ("start", "5"),
        ("reversed", ""),
    ];
    for &(k, v) in expected {
        assert_eq!(
            visited.get(k).map(String::as_str),
            Some(v),
            "visitor attribute mismatch for {k}"
        );
    }

    // SSR output must emit the exact same attributes verbatim.
    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.renderer().render_ssr(&store, NodeId::ROOT);
    for &(k, v) in expected {
        let needle = format!("{k}=\"{v}\"");
        assert!(
            ssr.contains(&needle),
            "SSR missing `{needle}` in output: {ssr}"
        );
    }

    // Multi-frame clear-back: clearing `aria-current` removes `aria-current` in both visitor & SSR
    // while keeping the remaining Accessibility attributes intact.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(target).current(None);
        tx.commit_into(&mut changes);
    }
    let mut visited2 = BTreeMap::new();
    visit_accessibility_attrs(&store, target, |name, val| {
        visited2.insert(name, val.to_owned());
    });
    assert!(!visited2.contains_key("aria-current"));
    assert_eq!(visited2.get("aria-label").map(String::as_str), Some("Country"));

    web.commit(&store, &changes).unwrap();
    let ssr2 = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(!ssr2.contains("aria-current="), "clearing current must drop aria-current from SSR: {ssr2}");
    assert!(ssr2.contains("aria-label=\"Country\""));
}

#[test]
fn inert_and_until_found_emit_and_clear_in_ssr() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (inert_node, hidden_node) = {
        let mut tx = store.tx();
        let inert_node = tx.create();
        tx.edit::<Interaction>(inert_node).inert(true);
        let hidden_node = tx.create();
        tx.edit::<Accessibility>(hidden_node).until_found(true);
        tx.set_children(NodeId::ROOT, &[inert_node, hidden_node]);
        tx.commit_into(&mut changes);
        (inert_node, hidden_node)
    };

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(ssr.contains(" inert"), "SSR missing inert attribute: {ssr}");
    assert!(
        ssr.contains("hidden=\"until-found\""),
        "SSR missing hidden=\"until-found\": {ssr}"
    );

    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(inert_node).inert(false);
        tx.edit::<Accessibility>(hidden_node).until_found(false);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let ssr2 = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(!ssr2.contains(" inert"), "clearing inert must remove it: {ssr2}");
    assert!(
        !ssr2.contains("hidden=\"until-found\""),
        "clearing until_found must remove hidden=\"until-found\": {ssr2}"
    );
}

#[test]
fn base_reset_css_pointer_capture_and_css_anchor_positioning_parity() {
    assert!(NV_BASE_RESET_CSS.contains(
        ":where(button.nv:disabled,.nv[aria-disabled=\"true\"]){cursor:not-allowed}"
    ));
    assert!(NV_BASE_RESET_CSS.contains(
        ":where([data-nv-capture=\"primary\"]){touch-action:none;user-select:none}"
    ));
    assert!(NV_BASE_RESET_CSS.contains(":where(dialog.nv,.nv[popover]){"));

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (slider, unreferenced, anchor, overlay) = {
        let mut tx = store.tx();
        let slider = tx.create();
        tx.edit::<Interaction>(slider).capture_mode(PointerCaptureMode::OnPrimaryDown);

        let unreferenced = tx.create();
        tx.edit::<DebugId>(unreferenced).id("plain-heading");

        let anchor = tx.create();
        tx.edit::<DebugId>(anchor).id("menu:trigger/1");

        let overlay = tx.create();
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Menu)
            .anchor_id("menu:trigger/1")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(6.0)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT);

        tx.set_children(NodeId::ROOT, &[slider, unreferenced, anchor, overlay]);
        tx.commit_into(&mut changes);
        (slider, unreferenced, anchor, overlay)
    };

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(ssr.contains("data-nv-capture=\"primary\""));
    assert!(ssr.contains("data-nv-overlay=\"open\""));

    let mut unref_css = String::new();
    write_overlay_anchor_css(&store, unreferenced, &mut unref_css);
    assert!(
        unref_css.is_empty(),
        "unreferenced DebugId must not emit spurious anchor-name: {unref_css}"
    );

    let mut anchor_css = String::new();
    write_overlay_anchor_css(&store, anchor, &mut anchor_css);
    assert_eq!(anchor_css, "anchor-name:--nv-a-menu_trigger_1;");

    let mut ov_css = String::new();
    write_overlay_anchor_css(&store, overlay, &mut ov_css);
    assert!(ov_css.contains("position:fixed;"));
    assert!(ov_css.contains("position-anchor:--nv-a-menu_trigger_1;"));
    assert!(ov_css.contains("position-area:bottom span-right;"));
    // Centered placements span the whole track so narrow anchors never squeeze content.
    for (p, area) in [
        (OverlayPlacement::Top, "top span-all"),
        (OverlayPlacement::Bottom, "bottom span-all"),
        (OverlayPlacement::Left, "left span-all"),
        (OverlayPlacement::Right, "right span-all"),
    ] {
        assert_eq!(css_position_area(p), area);
    }
    assert!(ov_css.contains("margin-top:6px;"));
    assert!(ov_css.contains("position-try-fallbacks:flip-block,flip-inline,flip-block flip-inline;"));

    assert!(!needs_js_anchor_fallback(true, true, OverlayFlags::OPEN | OverlayFlags::FLIP));
    assert!(needs_js_anchor_fallback(false, true, OverlayFlags::OPEN));
    assert!(needs_js_anchor_fallback(true, true, OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE));
    assert!(!needs_js_anchor_fallback(false, true, OverlayFlags::NONE));
    let _ = slider;
}

#[test]
fn disabled_capture_is_excluded_and_accessibility_escaping_clearing_and_root_match() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (disabled_slider, escaped_node) = {
        let mut tx = store.tx();
        // Root Accessibility must be suppressed in SSR (aligned with live DOM).
        tx.edit::<Accessibility>(NodeId::ROOT)
            .role(Some(AriaRole::Navigation))
            .label("root-nav");

        let disabled_slider = tx.create();
        tx.edit::<Interaction>(disabled_slider)
            .capture_mode(PointerCaptureMode::OnPrimaryDown)
            .disabled(true);

        let escaped = tx.create();
        tx.edit::<Accessibility>(escaped)
            .role(Some(AriaRole::Button))
            .label("Save & \"Close\" <now>")
            .hint("Press <Enter> & \"confirm\"")
            .value_text("1 < 2 & \"3\"");
        tx.set_resource(
            escaped,
            Accessibility::RELATIONS,
            Some(&AriaRelations {
                controls: "p&1\"<x>".into(),
                labelled_by: String::new(),
                described_by: String::new(),
                active_descendant: String::new(),
            }),
        );

        tx.set_children(NodeId::ROOT, &[disabled_slider, escaped]);
        tx.commit_into(&mut changes);
        (disabled_slider, escaped)
    };

    // 1. Disabled capture target excluded from WebEventState and SSR `data-nv-capture`.
    let mut ev_state = WebEventState::new();
    ev_state.sync(&store, &changes, |_, _, _| {});
    assert!(!ev_state.has_capture_primary(disabled_slider));
    assert_eq!(ev_state.capture_count, 0);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(
        !ssr.contains("data-nv-capture=\"primary\""),
        "disabled capture target must not emit data-nv-capture: {ssr}"
    );
    assert!(
        !ssr.contains("role=\"navigation\"") && !ssr.contains("aria-label=\"root-nav\""),
        "NodeId::ROOT Accessibility must stay suppressed in SSR to match live DOM: {ssr}"
    );

    // 2. HTML escaping in Accessibility SSR attributes.
    assert!(
        ssr.contains("aria-label=\"Save &amp; &quot;Close&quot; &lt;now&gt;\""),
        "expected escaped aria-label in SSR: {ssr}"
    );
    assert!(
        ssr.contains("aria-description=\"Press &lt;Enter&gt; &amp; &quot;confirm&quot;\""),
        "expected escaped aria-description in SSR: {ssr}"
    );
    assert!(
        ssr.contains("aria-valuetext=\"1 &lt; 2 &amp; &quot;3&quot;\""),
        "expected escaped aria-valuetext in SSR: {ssr}"
    );
    assert!(
        ssr.contains("aria-controls=\"p&amp;1&quot;&lt;x&gt;\""),
        "expected escaped aria-controls in SSR: {ssr}"
    );

    // 3. Re-enabling slider turns capture on; detaching Accessibility clears all emitted attrs.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(disabled_slider).disabled(false);
        tx.detach::<Accessibility>(escaped_node);
        tx.commit_into(&mut changes);
    }
    ev_state.sync(&store, &changes, |_, _, _| {});
    assert!(ev_state.has_capture_primary(disabled_slider));
    assert_eq!(ev_state.capture_count, 1);

    let mut remaining = Vec::new();
    visit_accessibility_attrs(&store, escaped_node, |k, _| remaining.push(k));
    assert!(remaining.is_empty(), "detached Accessibility must emit 0 attrs");

    web.commit(&store, &changes).unwrap();
    let ssr2 = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(ssr2.contains("data-nv-capture=\"primary\""));
    assert!(!ssr2.contains("aria-label=\"Save"));
    assert!(!ssr2.contains("aria-controls="));
}

#[test]
fn p1_3_disabled_ancestor_blocks_capture_and_chorded_pointerdown_uses_capture_no_bubble() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (grandparent, capture_slider, child_thumb, outer_listener) = {
        let mut tx = store.tx();
        let outer_listener = tx.create();
        tx.edit::<Interaction>(outer_listener)
            .listeners(EventSet::one(InteractionEvent::PointerDown));
        let grandparent = tx.create();
        tx.edit::<Interaction>(grandparent).disabled(true);
        let capture_slider = tx.create();
        tx.edit::<Interaction>(capture_slider)
            .capture_mode(PointerCaptureMode::OnPrimaryDown);
        let child_thumb = tx.create();
        tx.set_children(NodeId::ROOT, &[outer_listener]);
        tx.set_children(outer_listener, &[grandparent]);
        tx.set_children(grandparent, &[capture_slider]);
        tx.set_children(capture_slider, &[child_thumb]);
        tx.commit_into(&mut changes);
        (grandparent, capture_slider, child_thumb, outer_listener)
    };

    let mut ev_state = WebEventState::new();
    ev_state.sync(&store, &changes, |_, _, _| {});
    assert!(ev_state.is_disabled(grandparent));
    assert!(is_ancestor_disabled(&store, capture_slider));
    assert!(is_ancestor_disabled(&store, child_thumb));

    // Full ancestor chain check MUST reject capture when grandparent is disabled!
    let chain = [
        (child_thumb, false, false),
        (capture_slider, false, true),
        (grandparent, false, false),
        (outer_listener, false, false),
    ];
    assert_eq!(find_capture_target_in_chain(&ev_state, chain.iter().copied()), None);

    // Re-enabling grandparent allows capture on `capture_slider` (index 1).
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(grandparent).disabled(false);
        tx.commit_into(&mut changes);
    }
    ev_state.sync(&store, &changes, |_, _, _| {});
    assert!(!is_ancestor_disabled(&store, child_thumb));
    assert_eq!(find_capture_target_in_chain(&ev_state, chain.iter().copied()), Some(1));

    // Chorded non-primary pointerdown while `capture_slider` holds capture:
    // 1) When `capture_slider` does NOT directly listen to PointerDown (even though `outer_listener` does),
    //    must emit NOTHING (never bubble out of active capture!).
    let chain_ids = [child_thumb, capture_slider, grandparent, outer_listener];
    assert_eq!(
        resolve_pointerdown_dispatch(&ev_state, chain_ids.iter().copied(), Some(capture_slider), false, 2),
        None
    );

    // 2) When `capture_slider` DOES listen to PointerDown, chorded non-primary emits directly to
    //    `capture_slider` with `CAPTURE | NO_BUBBLE`!
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(capture_slider)
            .listeners(EventSet::one(InteractionEvent::PointerDown));
        tx.commit_into(&mut changes);
    }
    ev_state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(
        resolve_pointerdown_dispatch(&ev_state, chain_ids.iter().copied(), Some(capture_slider), false, 2),
        Some((capture_slider, EventFlags::CAPTURE | EventFlags::NO_BUBBLE))
    );
}

#[test]
fn p1_5_overlay_anchor_reposition_gate_skips_unrelated_120hz_composite_and_css_stacking_parity() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (anchor_parent, anchor, overlay, unrelated) = {
        let mut tx = store.tx();
        let anchor_parent = tx.create();
        let anchor = tx.create();
        tx.edit::<DebugId>(anchor).id("btn-a");
        let overlay = tx.create();
        tx.edit::<Overlay>(overlay)
            .anchor_id("btn-a")
            .options(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE);
        let unrelated = tx.create();
        tx.edit::<Visual>(unrelated).opacity(1.0);
        tx.set_children(anchor_parent, &[anchor]);
        tx.set_children(NodeId::ROOT, &[anchor_parent, overlay, unrelated]);
        tx.commit_into(&mut changes);
        (anchor_parent, anchor, overlay, unrelated)
    };
    let mut targets = nativeview_abi::hash::HashMap::default();
    targets.insert(overlay, anchor);

    // 1. Unrelated 120 Hz opacity / z_index / Transform MUST NOT force reflow!
    for step in 0..3 {
        let mut tx = store.tx();
        match step {
            0 => {
                tx.edit::<Visual>(unrelated).opacity(0.6);
            }
            1 => {
                tx.edit::<Visual>(unrelated).z_index(Some(4));
            }
            _ => {
                tx.edit::<Transform>(unrelated).translate_x(25.0);
            }
        }
        tx.commit_into(&mut changes);
        assert!(
            !should_reposition_overlay_anchors(true, false, false, &store, &changes, &targets),
            "unrelated COMPOSITE animation step {step} must not trigger overlay reflow"
        );
    }

    // 2. Transform on anchor OR anchor's ancestor MUST trigger reposition!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(anchor_parent).translate_y(12.0);
        tx.commit_into(&mut changes);
    }
    assert!(should_reposition_overlay_anchors(
        true, false, false, &store, &changes, &targets
    ));

    // 3. Deferred scroll sync (`scroll_synced = true`) or `fallback_dirty = true` triggers reposition.
    changes = ChangeSet::default();
    assert!(should_reposition_overlay_anchors(
        true, false, true, &store, &changes, &targets
    ));
    assert!(should_reposition_overlay_anchors(
        true, true, false, &store, &changes, &targets
    ));
    assert!(!should_reposition_overlay_anchors(
        false, true, true, &store, &changes, &targets
    ));

    // 4. Web CSS stacking parity: no `position:relative` in `:where(.nv)`, `Position::Static` omitted,
    //    `z_index: Some(0)` emitted, `z_index: None` omitted, `Isolation::Isolate` emitted, RowPatch `auto`/`static`.
    let base_rule = NV_BASE_RESET_CSS
        .split_once(":where(.nv){")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(decls, _)| decls)
        .expect("base reset has a `:where(.nv)` rule");
    assert!(!base_rule.contains("position:"), "{base_rule}");
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(unrelated).position(Position::Static);
        tx.edit::<Visual>(unrelated)
            .z_index(Some(0))
            .isolation(Isolation::Isolate);
        tx.commit_into(&mut changes);
    }
    let mut css = String::new();
    write_store_node_css(&store, unrelated, false, &mut css);
    assert!(!css.contains("position:"), "static is CSS default: {css}");
    let mut comp = String::new();
    write_compositor_css(&store, unrelated, &mut comp);
    assert!(comp.contains("z-index:0;"), "Some(0) must emit z-index:0: {comp}");
    assert!(comp.contains("isolation:isolate;"), "Isolate must emit isolation:isolate: {comp}");

    let mut patch = RowPatch::new();
    patch.set(Layout::POSITION, Position::Static);
    patch.set(Visual::Z_INDEX, None);
    patch.set(Visual::ISOLATION, Isolation::Auto);
    let mut words = Vec::new();
    nativeview_store::FlatResource::write_words(&patch, &mut words);
    let view = nativeview_store::RowPatchView::from_words(&words).unwrap();
    let mut pcss = String::new();
    nativeview_backend_web::patch_css::write_row_patch_view_decls(view, Some(&store), &mut pcss);
    assert!(pcss.contains("position:static;"), "patch static: {pcss}");
    assert!(pcss.contains("z-index:auto;"), "patch z-index:auto: {pcss}");
    assert!(pcss.contains("isolation:auto;"), "patch isolation:auto: {pcss}");
}

#[test]
fn unanchored_modal_emits_centered_inset_unless_explicit_insets_are_set() {
    use nativeview_store::Length;
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (centered_dialog, bottom_sheet) = {
        let mut tx = store.tx();
        let dlg = tx.create();
        tx.edit::<Layout>(dlg).width(Length::points(420.0));
        tx.edit::<Overlay>(dlg)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);

        let sheet = tx.create();
        tx.edit::<Layout>(sheet)
            .position(Position::Fixed)
            .inset_bottom(Length::points(0.0))
            .inset_left(Length::points(0.0))
            .inset_right(Length::points(0.0))
            .width(Length::percent(100.0))
            .height(Length::points(360.0));
        tx.edit::<Overlay>(sheet)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);

        tx.set_children(NodeId::ROOT, &[dlg, sheet]);
        tx.commit_into(&mut changes);
        (dlg, sheet)
    };

    let mut dlg_css = String::new();
    write_overlay_anchor_css(&store, centered_dialog, &mut dlg_css);
    assert!(
        dlg_css.contains("position:fixed;") && dlg_css.contains("inset:16px;margin:auto;"),
        "unanchored centered modal must emit inset:16px;margin:auto;: {dlg_css}"
    );
    assert!(dlg_css.contains("height:fit-content;"), "{dlg_css}");
    assert!(!dlg_css.contains("width:fit-content;"), "explicit width must not be overridden: {dlg_css}");

    let mut sheet_css = String::new();
    write_overlay_anchor_css(&store, bottom_sheet, &mut sheet_css);
    assert_eq!(
        sheet_css, "position:fixed;",
        "explicit-inset modal (BottomSheet) must not emit inset:16px;margin:auto;: {sheet_css}"
    );
}

#[test]
fn auto_size_in_tree_anchor_fill_scope_and_anchored_fallback_css_lowering() {
    use nativeview_backend_web::css::state::compile_node_style_rules_view;
    use nativeview_store::{RowPatch, Rgba};
    use nativeview_tables::container::{AnchoredFallbackQuery, ContainerQuery};
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{
        AnchorFlags, AnchorPlacement, AnchorSizeMatch, ContainerType, Responsive, Side, Visual,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scope_box, tab, pill, auto_ov, flip_ov, caret) = {
        let mut tx = store.tx();

        let scope_box = tx.create();
        tx.edit::<Responsive>(scope_box).anchor_flags(AnchorFlags::SCOPE_ALL);

        let tab = tx.create();
        tx.edit::<Responsive>(tab).anchor_name("active-tab");
        tx.edit::<DebugId>(tab).id("tab-dom-id");

        let pill = tx.create();
        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill)
            .anchor_target("active-tab")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);

        // In-tree anchor targeting `tab` via its `DebugId::id` -> triggers comma-separated anchor-name!
        let dbg_pill = tx.create();
        tx.edit::<Layout>(dbg_pill).position(Position::Absolute);
        tx.edit::<Responsive>(dbg_pill).anchor_target("tab-dom-id");

        let auto_ov = tx.create();
        tx.edit::<Overlay>(auto_ov)
            .layer(OverlayLayer::Popover)
            .placement(OverlayPlacement::BottomStart)
            .anchor_id("cb-input")
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::AUTO_SIZE);

        let flip_ov = tx.create();
        tx.edit::<Layout>(flip_ov).container_type(ContainerType::InlineSize);
        tx.edit::<Overlay>(flip_ov)
            .layer(OverlayLayer::Hint)
            .placement(OverlayPlacement::Bottom)
            .anchor_id("active-tab")
            .size_match(AnchorSizeMatch::Width)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP);

        let caret = tx.create();
        let mut flip_patch = RowPatch::new();
        flip_patch.set(Visual::BACKGROUND, Rgba::rgb(220, 38, 38));
        let mut side_patch = RowPatch::new();
        side_patch.set(Visual::OPACITY, 0.5);
        let mut combo_patch = RowPatch::new();
        combo_patch.set(Visual::BORDER_RADIUS, 8.0);
        tx.edit::<Responsive>(caret).style_rules(Some(&StyleRules::new(vec![
            StyleRule::container(
                ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock),
                flip_patch,
            ),
            StyleRule::container(ContainerQuery::anchored_side(Side::Top), side_patch),
            StyleRule::named_container(
                "card",
                ContainerQuery::min_width(200).and_anchored_fallback(AnchoredFallbackQuery::SideTop),
                combo_patch.clone(),
            ),
            StyleRule::container(
                ContainerQuery::min_width(200).and_anchored_fallback(AnchoredFallbackQuery::FlipBlock),
                combo_patch,
            ),
        ])));

        tx.set_children(flip_ov, &[caret]);
        tx.set_children(scope_box, &[tab, pill, dbg_pill, auto_ov, flip_ov]);
        tx.set_children(NodeId::ROOT, &[scope_box]);
        tx.commit_into(&mut changes);
        (scope_box, tab, pill, auto_ov, flip_ov, caret)
    };

    // 1. Auto-size overlay keeps min-width:anchor-size(width), and Overlay WITHOUT a `Layout` row
    //    still emits `container-type:anchored;`.
    let mut css_auto = String::new();
    nativeview_backend_web::css::write_store_node_css(&store, auto_ov, true, &mut css_auto);
    assert!(css_auto.contains("min-width:anchor-size(width);"), "{css_auto}");
    assert!(
        css_auto.contains("container-type:anchored;"),
        "Overlay without Layout row must still emit container-type:anchored;, got: {css_auto}"
    );

    // 2. Scope box + comma-separated `anchor-name` (Responsive + referenced DebugId) + Inset CSS.
    let mut css_scope = String::new();
    write_overlay_anchor_css(&store, scope_box, &mut css_scope);
    assert!(css_scope.contains("anchor-scope:all;"), "{css_scope}");

    let mut css_tab = String::new();
    write_overlay_anchor_css(&store, tab, &mut css_tab);
    assert!(
        css_tab.contains("anchor-name:--nv-a-active-tab,--nv-a-tab-dom-id;"),
        "both Responsive::anchor_name and referenced DebugId::id must emit comma-separated anchor-name, got: {css_tab}"
    );

    let mut css_pill = String::new();
    write_overlay_anchor_css(&store, pill, &mut css_pill);
    assert!(css_pill.contains("position-anchor:--nv-a-active-tab;"), "{css_pill}");
    assert!(css_pill.contains("top:anchor(top);left:anchor(left);"), "{css_pill}");
    assert!(css_pill.contains("width:anchor-size(width);"), "{css_pill}");
    assert!(css_pill.contains("height:anchor-size(height);"), "{css_pill}");

    // 3. SSR attributes + container-type: inline-size anchored merge + stylesheet compilation.
    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(ssr.contains("data-nv-anchor-scope=\"all\""), "{ssr}");
    assert!(ssr.contains("data-nv-anchor-name=\"active-tab\""), "{ssr}");

    let mut css_flip_ov = String::new();
    nativeview_backend_web::css::write_store_node_css(&store, flip_ov, true, &mut css_flip_ov);
    assert!(
        css_flip_ov.contains("container-type:inline-size anchored;"),
        "inline-size + anchored must combine cleanly, got: {css_flip_ov}"
    );
    assert!(
        css_flip_ov.contains("width:anchor-size(width);"),
        "Overlay::size_match Width must emit width:anchor-size(width), got: {css_flip_ov}"
    );

    // 4. @container anchored(fallback: flip-block) emits native CSS + `@supports not` + `@scope`
    //    (preventing outer fallback leak into nested containers); `Side*` emits `@scope` WITHOUT
    //    `@supports not` (so it works on Chrome 143+); combined `size + Side*` & `size + FlipBlock`
    //    preserve `@container [name ](200px <= width)`.
    let rules_id = store.row::<Responsive>(caret).style_rules();
    let rules_view = store.resource::<StyleRules>(rules_id).unwrap();
    let mut compiled = Vec::new();
    compile_node_style_rules_view(rules_view, Some(&store), false, true, &mut compiled);
    assert_eq!(compiled.len(), 4);
    let r0 = compiled[0].to_css_rule();
    assert!(r0.contains("@container anchored(fallback: flip-block)"), "{r0}");
    assert!(
        r0.contains("@supports not (container-type: anchored){@scope ([data-nv-anchor-fallback=\"flip-block\"]) to ([data-nv-anchor-fallback]){:scope ."),
        "expected @supports not + @scope guard for tactic fallback, got: {r0}"
    );
    let r1 = compiled[1].to_css_rule();
    assert!(!r1.contains("@supports not"), "Side* must not be hidden by @supports not: {r1}");
    assert!(
        r1.contains("@scope ([data-nv-anchor-side=\"top\"]) to ([data-nv-anchor-side],[data-nv-anchor-fallback]){:scope ."),
        "expected @scope-isolated side selector, got: {r1}"
    );
    let r2 = compiled[2].to_css_rule();
    assert!(
        r2.contains("@container card (200px <= width){@scope ([data-nv-anchor-side=\"top\"]) to ([data-nv-anchor-side],[data-nv-anchor-fallback]){:scope ."),
        "named combined size + Side* must not be dropped, got: {r2}"
    );
    let r3 = compiled[3].to_css_rule();
    assert!(r3.contains("@container (200px <= width) and anchored(fallback: flip-block)"), "{r3}");
    assert!(
        r3.contains("@supports not (container-type: anchored){@container (200px <= width){@scope ([data-nv-anchor-fallback=\"flip-block\"]) to ([data-nv-anchor-fallback])"),
        "combined size + FlipBlock must emit guarded fallback, got: {r3}"
    );
}

#[test]
fn ssr_css_emits_overflow_anchor_auto_for_maintain_visible_content_position() {
    use nativeview_backend_web::write_store_node_css;
    use nativeview_tables::tables::{
        MaintainVisibleContentPosition, OverflowAnchor, Scroll, ScrollAxes,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (maintained, disabled) = {
        let mut tx = store.tx();
        let m = tx.create();
        tx.edit::<Scroll>(m)
            .axes(ScrollAxes::Vertical)
            .overflow_anchor(OverflowAnchor::None)
            .set_maintain_visible_content_position(Some(
                MaintainVisibleContentPosition::new(1).autoscroll_to_top_threshold(10.0),
            ));
        let d = tx.create();
        tx.edit::<Scroll>(d)
            .axes(ScrollAxes::Vertical)
            .overflow_anchor(OverflowAnchor::None);
        tx.set_children(NodeId::ROOT, &[m, d]);
        tx.commit_into(&mut changes);
        (m, d)
    };

    let mut m_css = String::new();
    write_store_node_css(&store, maintained, true, &mut m_css);
    assert!(
        m_css.contains("overflow-anchor:auto;"),
        "maintainVisibleContentPosition must emit overflow-anchor:auto;: {m_css}"
    );
    assert!(
        !m_css.contains("overflow-anchor:none;"),
        "maintainVisibleContentPosition must override overflow-anchor:none;: {m_css}"
    );

    let mut d_css = String::new();
    write_store_node_css(&store, disabled, true, &mut d_css);
    assert!(
        d_css.contains("overflow-anchor:none;"),
        "disabled container with OverflowAnchor::None must emit overflow-anchor:none;: {d_css}"
    );
}

#[test]
fn scroll_snap_listener_tracks_zero_to_one_transitions_and_isolates_nested_targets() {
    use nativeview_abi::{EventSet, ScrollEvent};
    use nativeview_backend_web::events::{
        resolve_scroll_dispatch, resolve_scroll_snap_dispatch, ProgrammaticScrollGuard,
        ScrollSnapFallbackTracker, WebEventState,
    };
    use nativeview_store::NvTable;
    use nativeview_tables::tables::{Scroll, ScrollAxes};

    let mut store = NodeStore::new();
    let mut state = WebEventState::new();
    let mut changes = ChangeSet::default();
    let mut transitions = Vec::new();

    // ScrollEvent::Scroll alone must NOT attach scrollsnapchange.
    let scroller = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.edit::<Scroll>(sc).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
        sc
    };
    state.sync(&store, &changes, |slot, ev, active| transitions.push((slot, ev, active)));
    assert!(!state.want_scroll_snap_listener());
    assert_eq!(resolve_scroll_snap_dispatch(&state, [scroller].into_iter()), None);

    // 0 -> 1 transition on ScrollEvent::Snap enables lazy listener and attributes ONLY to chain.first().
    transitions.clear();
    let inner = {
        let mut tx = store.tx();
        let child = tx.create();
        tx.set_children(scroller, &[child]);
        tx.edit::<Scroll>(scroller).listeners(ScrollEvent::Scroll | ScrollEvent::Snap);
        tx.commit_into(&mut changes);
        child
    };
    state.sync(&store, &changes, |slot, ev, active| transitions.push((slot, ev, active)));
    assert!(state.want_scroll_snap_listener());
    assert!(transitions.contains(&(Scroll::slot(), ScrollEvent::Snap.event_id(), true)));
    // Non-bubbling DOM events on an inner node must NEVER be misattributed to an outer ancestor!
    assert_eq!(
        resolve_scroll_snap_dispatch(&state, [inner, scroller].into_iter()),
        None,
        "nested inner scrollsnapchange must NOT misattribute to outer listening container"
    );
    assert_eq!(
        resolve_scroll_dispatch(&state, [inner, scroller].into_iter(), ScrollEvent::Scroll),
        None,
        "nested inner scroll must NOT misattribute to outer listening container"
    );
    assert_eq!(
        resolve_scroll_snap_dispatch(&state, [scroller].into_iter()),
        Some(scroller)
    );
    assert_eq!(
        resolve_scroll_dispatch(&state, [scroller].into_iter(), ScrollEvent::Scroll),
        Some(scroller)
    );

    // 1 -> 0 transition detaches scrollsnapchange cleanly.
    transitions.clear();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |slot, ev, active| transitions.push((slot, ev, active)));
    assert!(!state.want_scroll_snap_listener());
    assert!(transitions.contains(&(Scroll::slot(), ScrollEvent::Snap.event_id(), false)));
    assert_eq!(resolve_scroll_snap_dispatch(&state, [scroller].into_iter()), None);

    // ProgrammaticScrollGuard suppresses exact & subpixel programmatic coordinates once and allows user events.
    let mut snap_guard = ProgrammaticScrollGuard::default();
    snap_guard.record(scroller, 300.0, 0.0);
    assert!(snap_guard.consume_if_matches(scroller, 300.0, 0.0));
    assert!(!snap_guard.consume_if_matches(scroller, 300.0, 0.0));
    snap_guard.record(scroller, 600.0, 0.0);
    assert!(!snap_guard.consume_if_matches(scroller, 300.0, 0.0));
    assert!(!snap_guard.consume_if_matches(scroller, 600.0, 0.0));
    // Retina/HiDPI subpixel precision: exact fractional match suppresses once; 0.5px user delta passes through.
    snap_guard.record(scroller, 12.5, 148.3333);
    assert!(snap_guard.consume_if_matches(scroller, 12.5002, 148.3331));
    snap_guard.record(scroller, 12.5, 148.5);
    assert!(!snap_guard.consume_if_matches(scroller, 12.5, 149.0));

    // ScrollSnapFallbackTracker (Safari/Firefox fallback) suppresses programmatic jumps and dedups subpixel settles.
    let mut fallback = ScrollSnapFallbackTracker::default();
    assert!(!fallback.commit_settle(scroller, 0.0, 0.0));
    fallback.sync_programmatic(scroller, 300.5, 0.0);
    assert!(!fallback.commit_settle(scroller, 300.5, 0.0));
    assert!(fallback.commit_settle(scroller, 301.0, 0.0));
    assert!(!fallback.commit_settle(scroller, 301.0002, 0.0));
    assert!(fallback.commit_settle(scroller, 600.0, 0.0));
    assert!(!fallback.commit_settle(scroller, 600.0, 0.0));

    // ScrollEvent::Prepare lazy subscription tracking, disabled-subtree guard & nested target isolation.
    use nativeview_backend_web::events::{
        compute_scroll_prepare_rect, resolve_scroll_prepare_dispatch, ScrollMetrics,
    };
    let rect = |offset: (f64, f64), viewport: (f64, f64), content: (f64, f64), delta: (f64, f64)| {
        compute_scroll_prepare_rect(ScrollMetrics { offset, viewport, content }, delta)
    };
    assert!(!state.want_scroll_prepare_listener());
    assert_eq!(resolve_scroll_prepare_dispatch(&state, [scroller].into_iter()), None);
    transitions.clear();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).listeners(ScrollEvent::Scroll | ScrollEvent::Prepare);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |slot, ev, active| transitions.push((slot, ev, active)));
    assert!(state.want_scroll_prepare_listener());
    assert!(transitions.contains(&(Scroll::slot(), ScrollEvent::Prepare.event_id(), true)));
    assert_eq!(resolve_scroll_prepare_dispatch(&state, [inner, scroller].into_iter()), None);
    assert_eq!(resolve_scroll_prepare_dispatch(&state, [scroller].into_iter()), Some(scroller));

    // Disabled target or disabled ancestor must suppress Scroll/Snap/Prepare dispatch.
    let disabled_ancestor = {
        let mut tx = store.tx();
        let anc = tx.create();
        tx.edit::<Interaction>(anc).disabled(true);
        tx.edit::<Scroll>(scroller).listeners(ScrollEvent::Scroll | ScrollEvent::Snap | ScrollEvent::Prepare);
        tx.commit_into(&mut changes);
        anc
    };
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(
        resolve_scroll_dispatch(&state, [scroller, disabled_ancestor].into_iter(), ScrollEvent::Scroll),
        None,
        "disabled ancestor must suppress ScrollEvent::Scroll"
    );
    assert_eq!(
        resolve_scroll_snap_dispatch(&state, [scroller, disabled_ancestor].into_iter()),
        None,
        "disabled ancestor must suppress ScrollEvent::Snap"
    );
    assert_eq!(
        resolve_scroll_prepare_dispatch(&state, [scroller, disabled_ancestor].into_iter()),
        None,
        "disabled ancestor must suppress ScrollEvent::Prepare"
    );
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(scroller).disabled(true);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(
        resolve_scroll_prepare_dispatch(&state, [scroller].into_iter()),
        None,
        "disabled target must suppress ScrollEvent::Prepare"
    );
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(scroller).disabled(false);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(resolve_scroll_prepare_dispatch(&state, [scroller].into_iter()), Some(scroller));

    // compute_scroll_prepare_rect lookahead geometry & boundary/non-finite safety.
    let down = rect((0.0, 200.0), (300.0, 200.0), (300.0, 2000.0), (0.0, 120.0))
        .expect("downward lookahead");
    assert_eq!(down, (0.0, 200.0, 300.0, 560.0));
    let up = rect((0.0, 500.0), (300.0, 200.0), (300.0, 2000.0), (0.0, -120.0))
        .expect("upward lookahead");
    assert_eq!(up, (0.0, 140.0, 300.0, 560.0));
    assert!(rect((0.0, 1800.0), (300.0, 200.0), (300.0, 2000.0), (0.0, 120.0)).is_none());
    assert!(rect((0.0, 0.0), (300.0, 200.0), (300.0, 2000.0), (0.0, -120.0)).is_none());
    assert!(rect((0.0, 0.0), (300.0, 200.0), (300.0, 200.0), (0.0, 120.0)).is_none());
    assert!(rect((0.0, 100.0), (f64::NAN, 200.0), (300.0, 2000.0), (0.0, 120.0)).is_none());
    assert!(rect((0.0, 100.0), (300.0, 200.0), (300.0, 2000.0), (0.0, 0.0)).is_none());

    transitions.clear();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |slot, ev, active| transitions.push((slot, ev, active)));
    assert!(!state.want_scroll_prepare_listener());
    assert!(transitions.contains(&(Scroll::slot(), ScrollEvent::Prepare.event_id(), false)));

    // CSS `scroll-snap-type` emission for `Scroll::paging(true)` across axes.
    let mut css_store = NodeStore::new();
    let mut css_changes = ChangeSet::default();
    let (h_page, v_page, b_page, n_page, plain_h) = {
        let mut tx = css_store.tx();
        let h_page = tx.create();
        let v_page = tx.create();
        let b_page = tx.create();
        let n_page = tx.create();
        let plain_h = tx.create();
        tx.edit::<Scroll>(h_page).axes(ScrollAxes::Horizontal).paging(true);
        tx.edit::<Scroll>(v_page).axes(ScrollAxes::Vertical).paging(true);
        tx.edit::<Scroll>(b_page).axes(ScrollAxes::Both).paging(true);
        tx.edit::<Scroll>(n_page).axes(ScrollAxes::None).paging(true);
        tx.edit::<Scroll>(plain_h).axes(ScrollAxes::Horizontal).paging(false);
        tx.set_children(NodeId::ROOT, &[h_page, v_page, b_page, n_page, plain_h]);
        tx.commit_into(&mut css_changes);
        (h_page, v_page, b_page, n_page, plain_h)
    };
    let css_of = |id: NodeId| {
        let mut out = String::new();
        write_store_node_css(&css_store, id, true, &mut out);
        out
    };
    assert!(css_of(h_page).contains("scroll-snap-type:x mandatory;"));
    assert!(css_of(v_page).contains("scroll-snap-type:y mandatory;"));
    assert!(css_of(b_page).contains("scroll-snap-type:both mandatory;"));
    assert!(!css_of(n_page).contains("scroll-snap-type:"));
    assert!(!css_of(plain_h).contains("scroll-snap-type:"));
}

#[test]
fn opposite_insets_emit_explicit_auto_size_to_override_dialog_fit_content() {
    use nativeview_store::Length;
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (bottom_drawer, side_drawer, popover, centered_dialog, relative_box) = {
        let mut tx = store.tx();
        let bottom_drawer = tx.create();
        tx.edit::<Layout>(bottom_drawer)
            .position(Position::Fixed)
            .inset_left(Length::points(8.0))
            .inset_right(Length::points(8.0))
            .inset_bottom(Length::points(8.0))
            .width(Length::AUTO)
            .height(Length::points(340.0));

        let side_drawer = tx.create();
        tx.edit::<Layout>(side_drawer)
            .position(Position::Fixed)
            .inset_top(Length::points(8.0))
            .inset_bottom(Length::points(8.0))
            .inset_right(Length::points(8.0))
            .width(Length::points(300.0))
            .height(Length::AUTO);

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .position(Position::Fixed)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(120.0));

        let centered_dialog = tx.create();
        tx.edit::<Layout>(centered_dialog)
            .position(Position::Fixed)
            .inset_top(Length::points(16.0))
            .inset_right(Length::points(16.0))
            .inset_bottom(Length::points(16.0))
            .inset_left(Length::points(16.0))
            .margin_top(Length::AUTO)
            .margin_right(Length::AUTO)
            .margin_bottom(Length::AUTO)
            .margin_left(Length::AUTO);

        let relative_box = tx.create();
        tx.edit::<Layout>(relative_box)
            .position(Position::Relative)
            .inset_top(Length::points(8.0))
            .inset_right(Length::points(8.0))
            .inset_bottom(Length::points(8.0))
            .inset_left(Length::points(8.0));

        tx.set_children(NodeId::ROOT, &[bottom_drawer, side_drawer, popover, centered_dialog, relative_box]);
        tx.commit_into(&mut changes);
        (bottom_drawer, side_drawer, popover, centered_dialog, relative_box)
    };

    let css_of = |id: NodeId| {
        let mut out = String::new();
        write_store_node_css(&store, id, true, &mut out);
        out
    };
    let b_css = css_of(bottom_drawer);
    assert!(b_css.contains("width:auto;"), "left+right floating dialog must emit width:auto; got: {b_css}");
    assert!(!b_css.contains("height:auto;"), "explicit height must not emit height:auto; got: {b_css}");

    let s_css = css_of(side_drawer);
    assert!(s_css.contains("height:auto;"), "top+bottom floating dialog must emit height:auto; got: {s_css}");
    assert!(!s_css.contains("width:auto;"), "explicit width must not emit width:auto; got: {s_css}");

    let p_css = css_of(popover);
    assert!(!p_css.contains("width:auto;"), "single-inset popover keeps fit-content sizing; got: {p_css}");
    assert!(!p_css.contains("height:auto;"), "single-inset popover keeps fit-content sizing; got: {p_css}");

    let c_css = css_of(centered_dialog);
    assert!(!c_css.contains("width:auto;"), "margin:auto centered fixed dialog must not force width:auto; got: {c_css}");
    assert!(!c_css.contains("height:auto;"), "margin:auto centered fixed dialog must not force height:auto; got: {c_css}");

    let r_css = css_of(relative_box);
    assert!(!r_css.contains("width:auto;"), "Position::Relative with opposing insets must not emit width:auto; got: {r_css}");
    assert!(!r_css.contains("height:auto;"), "Position::Relative with opposing insets must not emit height:auto; got: {r_css}");
}
