use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_segmented_control::{
    SegmentIndex, SegmentOptionItem, SegmentedControlValue, SegmentedOptions,
};
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaRole, Display, Layout, TextContent, Visual};

#[test]
fn segmented_control_web_renders_single_tab_stop_roving_buttons_and_preserves_composite() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let active = tx.create();
    let non_focusable = tx.create();
    let custom_tab = tx.create();
    let disabled_ctrl = tx.create();
    let composite = tx.create();
    let custom_child = tx.create();

    let opts = SegmentedOptions::new(vec![
        SegmentOptionItem::new("day", "Day"),
        SegmentOptionItem::new("week", "Week & <7d>").disabled(true),
        SegmentOptionItem::new("month", "Month"),
    ]);

    tx.edit::<Interaction>(active).focusable(true);
    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(2),
        disabled: false,
        label: "Calendar view".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, active);

    tx.edit::<Interaction>(non_focusable).focusable(false);
    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: "Non-focusable".to_owned(),
        tint: Some(Rgba::new(37, 99, 235, 40)),
    }
    .write(&mut tx, non_focusable);

    tx.edit::<Interaction>(custom_tab)
        .focusable(true)
        .tab_index(Some(2));
    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: "Custom tab".to_owned(),
        tint: None,
    }
    .write(&mut tx, custom_tab);

    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts.clone()),
        selected_index: SegmentIndex(0),
        disabled: true,
        label: "Locked".to_owned(),
        tint: None,
    }
    .write(&mut tx, disabled_ctrl);

    tx.edit::<Interaction>(composite).focusable(true);
    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::RadioGroup))
        .label("Custom group");
    SegmentedControlValue {
        sizing_labels: opts.sizing_labels(),
        options: Some(opts),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: "Custom group".to_owned(),
        tint: None,
    }
    .write(&mut tx, composite);
    tx.edit::<TextContent>(custom_child).text("Custom trigger");
    tx.set_children(composite, &[custom_child]);

    tx.set_children(
        NodeId::ROOT,
        &[active, non_focusable, custom_tab, disabled_ctrl, composite],
    );
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    // Standalone radiogroups omit outer tabindex (OWN_TABINDEX); only composite keeps outer tabindex="0".
    let active_tag = ssr
        .html
        .split("<div ")
        .find(|s| s.contains("aria-label=\"Calendar view\""))
        .and_then(|s| s.split('>').next())
        .expect("active outer tag");
    assert!(
        !active_tag.contains("tabindex="),
        "standalone radiogroup must not emit outer tabindex: {active_tag}"
    );
    let composite_tag = ssr
        .html
        .split("<div ")
        .find(|s| s.contains("aria-label=\"Custom group\""))
        .and_then(|s| s.split('>').next())
        .expect("composite outer tag");
    assert!(
        composite_tag.contains("tabindex=\"0\""),
        "composite control keeps outer tabindex: {composite_tag}"
    );

    // Selected index 2 gets aria-checked=true, tabindex=0, data-nv-seg-selected=true.
    assert!(
        ssr.html.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"2\" aria-checked=\"true\" tabindex=\"0\" data-nv-seg-selected=\"true\">Month</button>"
        ),
        "{}",
        ssr.html
    );
    // Custom tab_index(Some(2)) propagates onto the active inner button.
    assert!(
        ssr.html.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"0\" aria-checked=\"true\" tabindex=\"2\" data-nv-seg-selected=\"true\">Day</button>"
        ),
        "{}",
        ssr.html
    );
    // focusable(false) gives all inner buttons tabindex="-1" and no tabindex="0" inside its group.
    let nf_block = ssr
        .html
        .split("aria-label=\"Non-focusable\"")
        .nth(1)
        .and_then(|s| s.split("</div>").next())
        .expect("non-focusable block");
    assert!(!nf_block.contains("tabindex=\"0\""), "{nf_block}");
    assert!(nf_block.contains("tabindex=\"-1\""), "{nf_block}");

    // CSS assertions: block display so text-overflow:ellipsis works, min-height:0 so shorter caller
    // heights do not overflow, non-light-dark base fallback + @supports light-dark elevation,
    // positive outline-offset, min-width:0, scoped disabled opacity, translucent tint omits active fg.
    assert!(ssr.style_css.contains("min-width:0;min-height:0;"), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("display:block;align-content:center;text-align:center;"),
        "radio segment must use block container so text-overflow:ellipsis works: {}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("text-overflow:ellipsis;"), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("background:var(--nv-seg-tint,Canvas);"),
        "base active pill must keep pre-Baseline-2024 Canvas fallback: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("@supports (color:light-dark(white,black)){"),
        "light-dark elevation must be gated behind @supports: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("light-dark(Canvas,color-mix(in srgb,CanvasText 18%,Canvas))"),
        "active segment pill must elevate cleanly in dark color-scheme: {}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("outline-offset:2px;"), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains(":not([data-nv-segmented-disabled=\"true\"])>button[role=\"radio\"]:disabled{opacity:0.45;}"),
        "{}",
        ssr.style_css
    );
    assert_eq!(contrasting_tint_fg_css(Rgba::new(37, 99, 235, 40)), None);
    assert_eq!(contrasting_tint_fg_css(Rgba::rgb(37, 99, 235)), Some("#ffffff"));
    assert_eq!(contrasting_tint_fg_css(Rgba::rgb(250, 204, 21)), Some("#0f172a"));
}

#[test]
fn segmented_control_web_tracks_commits_suppresses_redundant_click_and_compact_hydration() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    let hidden_child = tx.create();
    let options = SegmentedOptions::new(vec![
        SegmentOptionItem::new("a", "Alpha"),
        SegmentOptionItem::new("b", "Beta").disabled(true),
        SegmentOptionItem::new("c", "Gamma"),
    ]);
    SegmentedControlValue {
        sizing_labels: options.sizing_labels(),
        options: Some(options),
        selected_index: SegmentIndex(0),
        disabled: false,
        label: "Choice".to_owned(),
        tint: Some(Rgba::rgb(250, 204, 21)),
    }
    .write(&mut tx, n);
    tx.edit::<Layout>(n).width(Length::points(260.0));
    tx.edit::<Visual>(n).border_radius(12.0);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(n, &[hidden_child]);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = SegmentedControlWebSystem::new();
    let mut web = WebBackend::new();
    web.table_registry_mut().register(sys.clone());
    web.commit(&store, &changes).expect("commit 1");
    assert_eq!(sys.active_control_count(), 1);
    assert_eq!(sys.committed_selected_index(n), Some(Some(0)));

    // Click resolution rejects already-selected (0), disabled (1), out-of-bounds (3), and disabled control.
    assert_eq!(resolve_clicked_segment_index(0, 3, 0b010, false, Some(0)), None);
    assert_eq!(resolve_clicked_segment_index(0, 3, 0b010, false, Some(2)), Some(0));
    assert_eq!(resolve_clicked_segment_index(1, 3, 0b010, false, Some(0)), None);
    assert_eq!(resolve_clicked_segment_index(2, 3, 0b010, false, Some(0)), Some(2));
    assert_eq!(resolve_clicked_segment_index(3, 3, 0b010, false, Some(0)), None);
    assert_eq!(resolve_clicked_segment_index(2, 3, 0b010, true, Some(0)), None);

    // Compact hydration keeps @layer nv-base strictly before @layer nv-s.
    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let ssr_compact = compact_web.render_ssr(&store);
    assert!(ssr_compact.style_css.contains("--nv-seg-active-fg:#0f172a;"), "{}", ssr_compact.style_css);
    let base_pos = ssr_compact.style_css.find("@layer nv-base{").expect("nv-base");
    let struct_pos = ssr_compact.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos);
    let mut cache = StyleSheetCache::new();
    cache.seed_ssr_hashes(ssr_compact.rule_hashes.iter().map(String::as_str));
    assert_eq!(cache.class_naming(), CssClassNaming::Compact);

    // Update selected_index -> committed state updates.
    let mut tx2 = store.tx();
    tx2.edit::<SegmentedControl>(n).selected_index(SegmentIndex(2));
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("commit 2");
    assert_eq!(sys.committed_selected_index(n), Some(Some(2)));

    // Remove node -> committed state cleaned up.
    let mut tx3 = store.tx();
    tx3.set_children(NodeId::ROOT, &[]);
    tx3.remove(n);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("commit 3");
    assert_eq!(sys.active_control_count(), 0);
}
