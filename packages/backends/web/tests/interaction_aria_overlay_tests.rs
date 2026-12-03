//! Verification tests for:
//! 1. Full 21-field Web ARIA parity (`visit_accessibility_attrs` == SSR HTML).
//! 2. Declarative pointer capture (`data-nve-capture="primary"`, `WebEventState::capture_count`,
//!    CSS touch-action/user-select reset) & disabled cursor CSS reset.
//! 3. CSS Anchor Positioning (`anchor-name`, `position-anchor`, `position-area`,
//!    `position-try-fallbacks`, UA popover/dialog reset, and JS fallback gating).

use std::collections::BTreeMap;

use nve_abi::{EventFlags, EventSet, InteractionEvent};
use nve_backend_web::overlay_anchor::{
    css_position_area, needs_js_anchor_fallback, should_reposition_overlay_anchors, write_overlay_anchor_css,
};
use nve_backend_web::{
    find_capture_target_in_chain, is_ancestor_disabled, resolve_pointerdown_dispatch,
    visit_accessibility_attrs, write_compositor_css, write_store_node_css, WebBackend,
    WebEventState, ALL_ACCESSIBILITY_ATTRS, ALL_TABLE_SEMANTICS_ATTRS, NVE_BASE_RESET_CSS,
};
use nve_engine::StoreBackend;
use nve_store::{ChangeSet, NodeId, NodeStore, RowPatch};
use nve_tables::tables::{
    register_core_tables, Accessibility, AriaAutoComplete, AriaHasPopup, AriaLive, AriaOrientation,
    AriaRelations, AriaRole, AriaTriState, DebugId, Interaction, Isolation, Layout, Overlay,
    OverlayFlags, OverlayLayer, OverlayPlacement, PointerCaptureMode, Position, TableSemantics,
    TableSortDirection, Transform, Visual,
};

#[test]
fn table_semantics_attrs_emit_identically_in_visitor_and_ssr_without_accessibility_row() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (full, defaults) = {
        let mut tx = store.tx();
        let full = tx.create();
        tx.edit::<TableSemantics>(full)
            .row_count(12)
            .col_count(5)
            .row_index(3)
            .col_index(2)
            .row_span(2)
            .col_span(4)
            .sort(Some(TableSortDirection::Descending));

        let defaults = tx.create();
        tx.edit::<TableSemantics>(defaults)
            .row_count(0)
            .col_count(0)
            .row_index(0)
            .col_index(0)
            .row_span(1)
            .col_span(0)
            .sort(None);

        tx.set_children(NodeId::ROOT, &[full, defaults]);
        tx.commit_into(&mut changes);
        (full, defaults)
    };

    let mut visited = BTreeMap::new();
    visit_accessibility_attrs(&store, full, |name, val| {
        visited.insert(name, val.to_owned());
    });
    assert_eq!(visited.len(), ALL_TABLE_SEMANTICS_ATTRS.len());
    for (k, v) in [
        ("aria-rowcount", "12"),
        ("aria-colcount", "5"),
        ("aria-rowindex", "3"),
        ("aria-colindex", "2"),
        ("aria-rowspan", "2"),
        ("aria-colspan", "4"),
        ("aria-sort", "descending"),
    ] {
        assert_eq!(visited.get(k).map(String::as_str), Some(v), "mismatch for {k}");
    }

    let mut empty_visited = Vec::new();
    visit_accessibility_attrs(&store, defaults, |k, v| empty_visited.push((k, v.to_owned())));
    assert!(empty_visited.is_empty(), "0/1/None defaults must omit attrs: {empty_visited:?}");

    let mut backend = WebBackend::new();
    backend.commit(&store, &changes).unwrap();
    let ssr = backend.render_ssr(&store);
    for (k, v) in &visited {
        let needle = format!("{k}=\"{v}\"");
        assert!(ssr.html.contains(&needle), "missing {needle} in SSR:\n{}", ssr.html);
    }
}

#[test]
fn all_21_accessibility_fields_emit_identically_in_visitor_and_ssr() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let target = {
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
            .checked(Some(AriaTriState::Mixed))
            .selected(Some(AriaTriState::True))
            .expanded(Some(AriaTriState::False))
            .pressed(Some(AriaTriState::True))
            .hidden(true)
            .invalid(true)
            .multiselectable(true)
            .busy(true)
            .label("Country")
            .hint("Choose a country")
            .value_text("50 percent")
            .value_now(Some(50.0))
            .value_min(Some(0.0))
            .value_max(Some(100.0));
        tx.set_resource(
            node,
            Accessibility::RELATIONS,
            Some(AriaRelations {
                controls: "panel-1".into(),
                labelled_by: "heading-1".into(),
                described_by: "hint-1".into(),
                active_descendant: "opt-3".into(),
            }),
        );
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut changes);
        node
    };

    let mut visited = BTreeMap::new();
    visit_accessibility_attrs(&store, target, |name, val| {
        visited.insert(name, val.to_owned());
    });

    // Every single one of the 25 HTML attributes backed by the 22 `Accessibility` fields must be present.
    assert_eq!(visited.len(), ALL_ACCESSIBILITY_ATTRS.len());
    let expected: &[(&str, &str)] = &[
        ("role", "combobox"),
        ("aria-level", "2"),
        ("aria-modal", "true"),
        ("aria-live", "assertive"),
        ("aria-orientation", "vertical"),
        ("aria-autocomplete", "list"),
        ("aria-haspopup", "listbox"),
        ("aria-checked", "mixed"),
        ("aria-selected", "true"),
        ("aria-expanded", "false"),
        ("aria-pressed", "true"),
        ("aria-hidden", "true"),
        ("aria-invalid", "true"),
        ("aria-multiselectable", "true"),
        ("aria-busy", "true"),
        ("aria-label", "Country"),
        ("aria-description", "Choose a country"),
        ("aria-valuetext", "50 percent"),
        ("aria-valuenow", "50"),
        ("aria-valuemin", "0"),
        ("aria-valuemax", "100"),
        ("aria-controls", "panel-1"),
        ("aria-labelledby", "heading-1"),
        ("aria-describedby", "hint-1"),
        ("aria-activedescendant", "opt-3"),
    ];
    for &(k, v) in expected {
        assert_eq!(
            visited.get(k).map(String::as_str),
            Some(v),
            "visitor attribute mismatch for {k}"
        );
    }

    // SSR output must emit the exact same 24 attributes verbatim.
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
}

#[test]
fn base_reset_css_pointer_capture_and_css_anchor_positioning_parity() {
    assert!(NVE_BASE_RESET_CSS.contains(
        ":where(button.nve:disabled,.nve[aria-disabled=\"true\"]){cursor:not-allowed}"
    ));
    assert!(NVE_BASE_RESET_CSS.contains(
        ":where([data-nve-capture=\"primary\"]){touch-action:none;user-select:none}"
    ));
    assert!(NVE_BASE_RESET_CSS.contains(":where(dialog.nve,.nve[popover]){"));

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
    assert!(ssr.contains("data-nve-capture=\"primary\""));
    assert!(ssr.contains("data-nve-overlay=\"open\""));

    let mut unref_css = String::new();
    write_overlay_anchor_css(&store, unreferenced, &mut unref_css);
    assert!(
        unref_css.is_empty(),
        "unreferenced DebugId must not emit spurious anchor-name: {unref_css}"
    );

    let mut anchor_css = String::new();
    write_overlay_anchor_css(&store, anchor, &mut anchor_css);
    assert_eq!(anchor_css, "anchor-name:--nve-a-menu_trigger_1;");

    let mut ov_css = String::new();
    write_overlay_anchor_css(&store, overlay, &mut ov_css);
    assert!(ov_css.contains("position:fixed;"));
    assert!(ov_css.contains("position-anchor:--nve-a-menu_trigger_1;"));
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
            Some(AriaRelations {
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

    // 1. Disabled capture target excluded from WebEventState and SSR `data-nve-capture`.
    let mut ev_state = WebEventState::new();
    ev_state.sync(&store, &changes, |_, _, _| {});
    assert!(!ev_state.has_capture_primary(disabled_slider));
    assert_eq!(ev_state.capture_count, 0);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(
        !ssr.contains("data-nve-capture=\"primary\""),
        "disabled capture target must not emit data-nve-capture: {ssr}"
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
    assert!(ssr2.contains("data-nve-capture=\"primary\""));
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
    assert_eq!(find_capture_target_in_chain(&ev_state, &chain), None);

    // Re-enabling grandparent allows capture on `capture_slider` (index 1).
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(grandparent).disabled(false);
        tx.commit_into(&mut changes);
    }
    ev_state.sync(&store, &changes, |_, _, _| {});
    assert!(!is_ancestor_disabled(&store, child_thumb));
    assert_eq!(find_capture_target_in_chain(&ev_state, &chain), Some(1));

    // Chorded non-primary pointerdown while `capture_slider` holds capture:
    // 1) When `capture_slider` does NOT directly listen to PointerDown (even though `outer_listener` does),
    //    must emit NOTHING (never bubble out of active capture!).
    let chain_ids = [child_thumb, capture_slider, grandparent, outer_listener];
    assert_eq!(
        resolve_pointerdown_dispatch(&ev_state, &chain_ids, Some(capture_slider), false, 2),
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
        resolve_pointerdown_dispatch(&ev_state, &chain_ids, Some(capture_slider), false, 2),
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
    let mut targets = nve_abi::hash::HashMap::default();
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

    // 4. Web CSS stacking parity: no `position:relative` in `:where(.nve)`, `Position::Static` omitted,
    //    `z_index: Some(0)` emitted, `z_index: None` omitted, `Isolation::Isolate` emitted, RowPatch `auto`/`static`.
    assert!(!NVE_BASE_RESET_CSS.contains("position:relative"));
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
    nve_store::FlatResource::write_words(&patch, &mut words);
    let view = nve_store::RowPatchView::from_words(&words).unwrap();
    let mut pcss = String::new();
    nve_backend_web::patch_css::write_row_patch_view_decls(view, Some(&store), &mut pcss);
    assert!(pcss.contains("position:static;"), "patch static: {pcss}");
    assert!(pcss.contains("z-index:auto;"), "patch z-index:auto: {pcss}");
    assert!(pcss.contains("isolation:auto;"), "patch isolation:auto: {pcss}");
}

#[test]
fn p1_1_overlay_exit_preserves_author_inline_styles() {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use nve_backend_web::overlay_anchor::{
        FALLBACK_STYLE_PROPS, apply_overlay_and_inline_style, needs_js_anchor_fallback,
    };

    register_core_tables();
    let parse_style = |raw: &str| -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        for decl in raw.split(';') {
            let decl = decl.trim();
            if let Some((k, v)) = decl.split_once(':') {
                m.insert(k.trim().to_owned(), v.trim().to_owned());
            }
        }
        m
    };

    let seed_fallback = |m: &mut BTreeMap<String, String>| {
        m.insert("position".into(), "fixed".into());
        m.insert("position-area".into(), "none".into());
        m.insert("margin".into(), "0".into());
        m.insert("left".into(), "40px".into());
        m.insert("top".into(), "80px".into());
        m.insert("max-width".into(), "300px".into());
        m.insert("max-height".into(), "200px".into());
    };

    let author_inline =
        "position:relative;margin:12px;left:10px;top:20px;max-width:480px;max-height:320px;";

    let run_sync = |store: &NodeStore,
                    id: NodeId,
                    supports_css_anchor: bool,
                    fallback_active: &mut bool,
                    style_map: &RefCell<BTreeMap<String, String>>,
                    overlay_attr: &mut Option<&'static str>| {
        apply_overlay_and_inline_style(
            store,
            id,
            author_inline,
            |ov| {
                let keep = ov.is_some_and(|o| {
                    needs_js_anchor_fallback(
                        supports_css_anchor,
                        !o.anchor_id().is_empty(),
                        o.options(),
                    )
                });
                if !keep && *fallback_active {
                    let mut m = style_map.borrow_mut();
                    for prop in FALLBACK_STYLE_PROPS {
                        m.remove(prop);
                    }
                    *fallback_active = false;
                } else if keep {
                    *fallback_active = true;
                }
            },
            |inline| {
                *style_map.borrow_mut() = parse_style(inline);
            },
            |attr| {
                *overlay_attr = attr;
            },
        );
    };

    let assert_author_preserved = |style_map: &BTreeMap<String, String>, case: &str| {
        assert_eq!(style_map.get("position").map(String::as_str), Some("relative"), "{case}: position");
        assert_eq!(style_map.get("margin").map(String::as_str), Some("12px"), "{case}: margin");
        assert_eq!(style_map.get("left").map(String::as_str), Some("10px"), "{case}: left");
        assert_eq!(style_map.get("top").map(String::as_str), Some("20px"), "{case}: top");
        assert_eq!(style_map.get("max-width").map(String::as_str), Some("480px"), "{case}: max-width");
        assert_eq!(style_map.get("max-height").map(String::as_str), Some("320px"), "{case}: max-height");
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ov = {
        let mut tx = store.tx();
        let ov = tx.create();
        tx.edit::<Overlay>(ov)
            .anchor_id("btn-1")
            .options(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE);
        tx.set_children(NodeId::ROOT, &[ov]);
        tx.commit_into(&mut changes);
        ov
    };

    let mut fallback_active = true;
    let style_map = RefCell::new(BTreeMap::new());
    let mut attr = Some("open");

    // 1. Exiting AUTO_SIZE on a CSS-Anchor-capable browser preserves author inline styles.
    seed_fallback(&mut style_map.borrow_mut());
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    run_sync(&store, ov, true, &mut fallback_active, &style_map, &mut attr);
    assert!(!fallback_active);
    assert_eq!(attr, Some("open"));
    assert_author_preserved(&style_map.borrow(), "exit AUTO_SIZE");

    // 2. Closing overlay preserves author inline styles.
    fallback_active = true;
    seed_fallback(&mut style_map.borrow_mut());
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).options(OverlayFlags::NONE);
        tx.commit_into(&mut changes);
    }
    run_sync(&store, ov, false, &mut fallback_active, &style_map, &mut attr);
    assert!(!fallback_active);
    assert_eq!(attr, Some("closed"));
    assert_author_preserved(&style_map.borrow(), "close overlay");

    // 3. Clearing anchor_id preserves author inline styles.
    fallback_active = true;
    seed_fallback(&mut style_map.borrow_mut());
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).anchor_id("").options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    run_sync(&store, ov, false, &mut fallback_active, &style_map, &mut attr);
    assert!(!fallback_active);
    assert_eq!(attr, Some("open"));
    assert_author_preserved(&style_map.borrow(), "clear anchor_id");

    // 4. Detaching Overlay table preserves author inline styles and removes data-nve-overlay.
    fallback_active = true;
    seed_fallback(&mut style_map.borrow_mut());
    {
        let mut tx = store.tx();
        tx.detach::<Overlay>(ov);
        tx.commit_into(&mut changes);
    }
    run_sync(&store, ov, false, &mut fallback_active, &style_map, &mut attr);
    assert!(!fallback_active);
    assert_eq!(attr, None);
    assert_author_preserved(&style_map.borrow(), "detach Overlay");
}

#[test]
fn unanchored_modal_emits_centered_inset_unless_explicit_insets_are_set() {
    use nve_store::Length;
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
