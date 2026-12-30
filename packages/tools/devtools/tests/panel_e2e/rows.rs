//! Visible-depth indentation and live keyed row changes.
use super::*;

fn resize(
    app: &mut ReactiveRuntimeApp,
    backend: &mut HeadlessBackend,
    width: f32,
    height: f32,
    frame: u64,
) {
    backend.set_viewport(PANEL, viewport(width, height));
    draw(app, backend, frame);
    draw(app, backend, frame + 2);
}

fn runs(app: &ReactiveRuntimeApp) -> u32 {
    let store = app.surface().store();
    let row = store.get_by_test_id("nv-dt-row-2").unwrap();
    let count = app
        .surface()
        .reactivity_graph_wire()
        .effects
        .iter()
        .filter(|e| e.target_node == Some(row.raw()))
        .map(|e| e.run_count)
        .sum::<u32>();
    assert!(count > 0, "row must have a bound style effect");
    count
}

#[test]
fn height_only_resize_does_not_run_tree_row_styles() {
    let (mut app, _) = panel(Rc::default());
    let mut backend = HeadlessBackend::new();
    resize(&mut app, &mut backend, 420., 560., 1);
    let initial = runs(&app);
    resize(&mut app, &mut backend, 420., 640., 5);
    assert_eq!(runs(&app), initial);
    resize(&mut app, &mut backend, 540., 640., 9);
    assert!(runs(&app) > initial);
}

#[test]
fn six_visible_levels_keep_twelve_pixel_indents_on_first_paint_and_after_collapse() {
    for width in [320., 420.] {
        let (mut app, state) = panel(Rc::default());
        let mut backend = HeadlessBackend::new();
        app.surface().run_in_runtime(|| state.toggle_collapse(6));
        backend.set_viewport(PANEL, viewport(width, 500.));
        app.surface_mut()
            .commit_to(FrameId(1), &mut backend)
            .unwrap();
        let delta = |app: &ReactiveRuntimeApp, b: &HeadlessBackend| {
            let at = |id| {
                rect(
                    b,
                    app.surface()
                        .store()
                        .get_by_test_id(&format!("nv-dt-toggle-{id}"))
                        .unwrap(),
                )
                .x
            };
            at(6) - at(1)
        };
        assert_eq!(delta(&app, &backend), 60.);
        draw(&mut app, &mut backend, 2);
        assert_eq!(delta(&app, &backend), 60.);
        app.surface().run_in_runtime(|| state.toggle_collapse(6));
        draw(&mut app, &mut backend, 4);
        let deep = delta(&app, &backend);
        assert!(deep > 0. && deep < 60.);
        app.surface().run_in_runtime(|| state.toggle_collapse(6));
        draw(&mut app, &mut backend, 6);
        assert_eq!(delta(&app, &backend), 60.);
    }
}

#[test]
fn keyed_leaf_becomes_a_collapsible_container_with_fresh_metadata() {
    let (mut app, state) = panel(Rc::default());
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(PANEL, viewport(420., 760.));
    let mut tree = app.surface().run_in_runtime(|| state.tree.get().unwrap());
    tree.nodes.truncate(4);
    tree.nodes[1].child_count = 0;
    tree.nodes[1].test_id = None;
    tree.nodes[1].text_preview = None;
    tree.nodes[1].component = None;
    let mut next = tree.clone();
    tree.nodes.truncate(2);
    app.surface().run_in_runtime(|| state.tree.set(Some(tree)));
    draw(&mut app, &mut backend, 1);
    let store = app.surface().store();
    let toggle = store.get_by_test_id("nv-dt-toggle-2").unwrap();
    let row = store.get_by_test_id("nv-dt-row-2").unwrap();
    assert_eq!(subtree_text(store, toggle, TextScope::Visible), "·");

    let node = &mut next.nodes[1];
    node.child_count = 2;
    node.primary_table = "section".into();
    node.component = Some("InspectorGroup".into());
    node.test_id = Some("new-group".into());
    node.text_preview = Some("updated".into());
    let parent = node.node_id;
    for child in &mut next.nodes[2..] {
        child.parent_id = parent;
        child.depth = 2;
        child.child_count = 0;
    }
    app.surface()
        .run_in_runtime(|| state.tree.set(Some(next.clone())));
    draw(&mut app, &mut backend, 3);
    let store = app.surface().store();
    assert_eq!(store.get_by_test_id("nv-dt-row-2").unwrap(), row);
    assert_eq!(subtree_text(store, toggle, TextScope::Visible), "▾");
    let text = subtree_text(store, row, TextScope::Visible);
    for field in ["<section>", "InspectorGroup", "#new-group", r#""updated""#] {
        assert!(text.contains(field), "{field} missing from {text}");
    }
    click(&mut app, &mut backend, toggle, 5);
    assert_eq!(
        subtree_text(app.surface().store(), toggle, TextScope::Visible),
        "▸"
    );
    assert!(
        app.surface()
            .store()
            .find_by_test_id("nv-dt-row-3")
            .is_none()
    );
    next.nodes[0].component = Some("InspectorGroup".into());
    next.nodes[1].test_id = None;
    next.nodes[1].text_preview = None;
    app.surface().run_in_runtime(|| state.tree.set(Some(next)));
    draw(&mut app, &mut backend, 7);
    let text = subtree_text(app.surface().store(), row, TextScope::Visible);
    assert!(
        !text.contains("InspectorGroup")
            && !text.contains("new-group")
            && !text.contains("updated"),
        "{text}"
    );
}

#[test]
fn rtl_disclosures_indent_from_the_right_and_labels_do_not_overlap() {
    use nativeview_tables::tables::{Direction, Layout};
    let (mut app, state) = panel(Rc::default());
    app.surface().run_in_runtime(|| {
        state.set_dock_mode(DevToolsDockMode::Right);
        state.toggle_collapse(6);
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(PANEL, viewport(420., 760.));
    draw(&mut app, &mut backend, 1);
    let mut changes = ChangeSet::default();
    {
        let mut tx = app.surface_mut().store_mut().tx();
        tx.edit::<Layout>(NodeId::ROOT).direction(Direction::Rtl);
        tx.commit_into(&mut changes);
    }
    let store = app.surface().store();
    backend.commit(store, &changes).unwrap();
    let mut prev = None;
    for id in 1..=6 {
        let row = store.get_by_test_id(&format!("nv-dt-row-{id}")).unwrap();
        let toggle = store.get_by_test_id(&format!("nv-dt-toggle-{id}")).unwrap();
        assert_separated(store, &backend, row, 9);
        let r = rect(&backend, toggle);
        assert!(r.x > rect(&backend, row).x + rect(&backend, row).width / 2.);
        if let Some(previous) = prev {
            assert_eq!(previous - r.x, 12.);
        }
        prev = Some(r.x);
    }
}
