use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_segmented_control::{SegmentOptionItem, SegmentedControlValue, SegmentedOptions};
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaRole, Display, Layout, TextContent, Visual};

#[test]
fn segmented_control_web_renders_radiogroup_buttons_roving_tabindex_and_preserves_composite() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let active = tx.create();
    let unselected = tx.create();
    let disabled_ctrl = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let custom_child = tx.create();

    let opts = SegmentedOptions::new(vec![
        SegmentOptionItem::new("day", "Day"),
        SegmentOptionItem::new("week", "Week & <7d>").disabled(true),
        SegmentOptionItem::new("month", "Month"),
    ]);

    SegmentedControlValue {
        options: Some(opts.clone()),
        selected_index: 2,
        disabled: false,
        label: "Calendar view".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, active);

    SegmentedControlValue {
        options: Some(opts.clone()),
        selected_index: -1,
        disabled: false,
        label: "Unselected".to_owned(),
        tint: None,
    }
    .write(&mut tx, unselected);

    SegmentedControlValue {
        options: Some(opts.clone()),
        selected_index: 0,
        disabled: true,
        label: "Locked".to_owned(),
        tint: None,
    }
    .write(&mut tx, disabled_ctrl);

    SegmentedControlValue {
        options: Some(opts.clone()),
        selected_index: 0,
        disabled: false,
        label: "Hidden child".to_owned(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::RadioGroup))
        .label("Custom group");
    SegmentedControlValue {
        options: Some(opts),
        selected_index: 0,
        disabled: false,
        label: "Custom group".to_owned(),
        tint: None,
    }
    .write(&mut tx, composite);
    tx.edit::<TextContent>(custom_child).text("Custom trigger");
    tx.set_children(composite, &[custom_child]);

    tx.set_children(
        NodeId::ROOT,
        &[active, unselected, disabled_ctrl, with_hidden, composite],
    );
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert!(ssr.html.contains("role=\"radiogroup\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-segmented-control=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-segmented-disabled=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Calendar view\""), "{}", ssr.html);
    // Selected index 2 gets aria-checked=true, tabindex=0, data-nv-seg-selected=true.
    assert!(
        ssr.html.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"2\" aria-checked=\"true\" tabindex=\"0\" data-nv-seg-selected=\"true\">Month</button>"
        ),
        "{}",
        ssr.html
    );
    // Disabled option 1 is escaped and disabled.
    assert!(
        ssr.html.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"1\" aria-checked=\"false\" tabindex=\"-1\" disabled>Week &amp; &lt;7d&gt;</button>"
        ),
        "{}",
        ssr.html
    );
    // Unselected control gives first enabled segment tabindex=0.
    assert!(
        ssr.html.contains(
            "<button type=\"button\" role=\"radio\" data-nv-seg-idx=\"0\" aria-checked=\"false\" tabindex=\"0\">Day</button>"
        ),
        "{}",
        ssr.html
    );
    // Composite child preserved without injecting inner segment buttons.
    assert!(ssr.html.contains(">Custom trigger<"), "{}", ssr.html);
    assert_eq!(ssr.html.matches("aria-label=\"Custom group\"").count(), 1);
    // Tint and @layer nv-base CSS rules emitted cleanly.
    assert!(!ssr.html.contains("style=\""));
    assert!(ssr.style_css.contains("--nv-seg-tint:#2563eb;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("--nv-seg-active-fg:#ffffff;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains(".nv-segmented-control>button[role=\"radio\"]"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains(":focus-visible{outline:2px solid"), "{}", ssr.style_css);
}

#[test]
fn segmented_control_web_tracks_live_commits_and_compact_hydration() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    SegmentedControlValue {
        options: Some(SegmentedOptions::new(vec![
            SegmentOptionItem::new("a", "Alpha"),
            SegmentOptionItem::new("b", "Beta").disabled(true),
            SegmentOptionItem::new("c", "Gamma"),
        ])),
        selected_index: 0,
        disabled: false,
        label: "Choice".to_owned(),
        tint: Some(Rgba::rgb(250, 204, 21)),
    }
    .write(&mut tx, n);
    tx.edit::<Layout>(n).width(Length::points(260.0));
    tx.edit::<Visual>(n).border_radius(12.0);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = SegmentedControlWebSystem::new();
    let mut web = WebBackend::new();
    web.table_registry_mut().register(sys.clone());
    web.commit(&store, &changes).expect("commit 1");
    assert_eq!(sys.active_control_count(), 1);
    assert_eq!(sys.committed_selected_index(n), Some(Some(0)));

    // Click resolution helper rejects disabled segment 1 and out-of-bounds indices.
    assert_eq!(resolve_clicked_segment_index("0", 3, 0b010, false), Some(0));
    assert_eq!(resolve_clicked_segment_index("1", 3, 0b010, false), None);
    assert_eq!(resolve_clicked_segment_index("2", 3, 0b010, false), Some(2));
    assert_eq!(resolve_clicked_segment_index("3", 3, 0b010, false), None);
    assert_eq!(resolve_clicked_segment_index("0", 3, 0b010, true), None);

    // Compact hydration keeps @layer nv-base strictly before @layer nv-s and light tint gets dark fg.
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
    tx2.edit::<SegmentedControl>(n).selected_index(2);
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
