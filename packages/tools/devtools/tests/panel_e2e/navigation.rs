//! Tree navigation through the host event and layout paths.
use super::*;
use nativeview_abi::ScrollEventInput;

fn scrolled() -> (
    ReactiveRuntimeApp,
    DevToolsState,
    HeadlessBackend,
    NodeId,
    f32,
) {
    let (mut app, state) = panel(Rc::default());
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(PANEL, viewport(320., 260.));
    draw(&mut app, &mut backend, 1);
    draw(&mut app, &mut backend, 3);
    let list = app
        .surface()
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    let x = scroll(&mut app, &mut backend, list, 75., 0.);
    assert!(x > 0.);
    (app, state, backend, list, x)
}

pub(super) fn scroll(
    app: &mut ReactiveRuntimeApp,
    backend: &mut HeadlessBackend,
    node: NodeId,
    left: f32,
    top: f32,
) -> f32 {
    let store = app.surface().store();
    let scene = backend.scene_mut();
    let (x, y, _) = scene.set_scroll_offset_clamped(store, node, left, top);
    let (content_width, content_height) = scene.scroll_content_size(store, node).unwrap();
    let mut events = EventBatchBuf::new();
    events.push_scroll(ScrollEventInput {
        surface: PANEL,
        node,
        timestamp: TimestampUs(5),
        x,
        y,
        content_width,
        content_height,
    });
    app.surface_mut().dispatch_events(events.as_validated());
    x
}

pub(super) fn assert_selected(
    app: &ReactiveRuntimeApp,
    state: &DevToolsState,
    backend: &HeadlessBackend,
    list: NodeId,
    x: f32,
    index: usize,
) {
    let id = app.surface().run_in_runtime(|| {
        let id = state.visible_tree_rows()[index].node_id.raw();
        assert_eq!(state.selected_id.get(), Some(id));
        id
    });
    let store = app.surface().store();
    let row = store.get_by_test_id(&format!("nv-dt-row-{id}")).unwrap();
    let r = backend.scene().visual_rect_of(store, row).unwrap();
    let view = rect(backend, list);
    assert_eq!(
        backend.scroll_offset(list).0,
        x,
        "selection {index} at {r:?}"
    );
    assert!(
        r.y >= view.y && r.y + r.height <= view.y + view.height,
        "row {index} at {r:?} outside {view:?}, offset {:?}",
        backend.scroll_offset(list)
    );
    let content = if x > 0. {
        view
    } else {
        backend
            .layout_engine()
            .box_edges_of(list)
            .unwrap_or_else(|| nativeview_layout::resolve_fallback_box_edges(store, list, view))
            .content_box(view)
    };
    assert!(
        r.x <= content.x && r.x + r.width >= content.x + content.width,
        "highlight {r:?} must span {content:?}"
    );
    assert_eq!(
        store.row::<Visual>(row).background(),
        nativeview_store::Rgba::from(
            nativeview_devtools::DevToolsPalette::from_theme(&nativeview_ui::Theme::DARK)
                .bg_selected
        )
    );
}

#[test]
fn arrow_navigation_reveals_rows_without_resetting_horizontal_scroll() {
    let (mut app, state, mut backend, list, x) = scrolled();
    let mut frame = 6;
    for (name, i) in (1..=10)
        .map(|i| ("ArrowDown", i))
        .chain([("ArrowRight", 11), ("ArrowLeft", 11), ("ArrowLeft", 10)])
        .chain((0..10).rev().map(|i| ("ArrowUp", i)))
    {
        key(&mut app, &mut backend, list, name, frame);
        assert_selected(&app, &state, &backend, list, x, i);
        frame += 2;
    }
    assert!(backend.scroll_offset(list).1 <= 4.);
}

#[test]
fn external_pick_reveals_a_deep_offscreen_row() {
    let (mut app, state, mut backend, list, x) = scrolled();
    app.surface().run_in_runtime(|| {
        let target = state.visible_tree_rows()[DEPTH].node_id.raw();
        state.on_external_pick(target);
    });
    draw(&mut app, &mut backend, 6);
    assert_selected(&app, &state, &backend, list, x, DEPTH);
}

#[test]
fn scrolled_selection_highlight_spans_the_viewport() {
    let (app, state, backend, list, x) = scrolled();
    assert_selected(&app, &state, &backend, list, x, 0);
}

#[test]
fn dragging_at_the_horizontal_tail_reorders_siblings() {
    use nativeview_abi::{InteractionEvent, PointerEventInput};
    use nativeview_engine::devtools::{SourceChange, SourcePlacement};
    let edits = Rc::default();
    let (mut app, state) = configured_panel(
        Rc::default(),
        Rc::new(std::cell::Cell::new(true)),
        Rc::clone(&edits),
    );
    app.surface().run_in_runtime(|| {
        let mut tree = state.tree.get().unwrap();
        let root = tree.nodes[0].node_id;
        tree.nodes[0].child_count = DEPTH as u32;
        for node in &mut tree.nodes[1..] {
            node.parent_id = root;
            node.depth = 1;
            node.child_count = 0;
            node.place = Some(SourcePlace {
                file: FILE.into(),
                line: node.node_id.raw(),
                col: 1,
                ..Default::default()
            });
        }
        state.tree.set(Some(tree));
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(PANEL, viewport(420., 760.));
    draw(&mut app, &mut backend, 1);
    draw(&mut app, &mut backend, 3);
    let list = app
        .surface()
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    let view = rect(&backend, list);
    let x = scroll(&mut app, &mut backend, list, 2000., 0.);
    assert!(x > 0.);
    for (frame, event, id, at, buttons) in [
        (6, InteractionEvent::PointerDown, 2, 0.5, 1),
        (8, InteractionEvent::PointerMove, 4, 0.9, 1),
        (10, InteractionEvent::PointerUp, 4, 0.9, 0),
    ] {
        let store = app.surface().store();
        let row = store.get_by_test_id(&format!("nv-dt-row-{id}")).unwrap();
        let r = backend.scene().visual_rect_of(store, row).unwrap();
        let (px, py) = (view.x + view.width * 0.75, r.y + r.height * at);
        let hit = backend.scene().hit_test_painted(store, px, py).unwrap();
        assert!(nativeview_engine::is_within_subtree(store, hit, row));
        let mut events = EventBatchBuf::new();
        let mut input = PointerEventInput::at(PANEL, hit, TimestampUs(frame), event, px, py);
        input.buttons = buttons;
        events.push_pointer(input);
        app.surface_mut().dispatch_events(events.as_validated());
        draw(&mut app, &mut backend, frame);
    }
    let log = edits.borrow();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].place.line, 2);
    assert!(
        matches!(&log[0].change,SourceChange::Move{target,placement:SourcePlacement::After} if target.line==4)
    );
}

#[test]
fn selected_row_clears_the_horizontal_scrollbar() {
    let (mut app, _, mut backend, list, _) = scrolled();
    for i in 1..=10 {
        key(&mut app, &mut backend, list, "ArrowDown", 6 + i * 2);
    }
    let store = app.surface().store();
    let row = store.get_by_test_id("nv-dt-row-11").unwrap();
    let r = backend.scene().visual_rect_of(store, row).unwrap();
    let view = rect(&backend, list);
    assert!(
        r.y + r.height <= view.y + view.height - 8.,
        "{r:?} under the bottom scrollbar in {view:?}"
    );
}

#[test]
fn external_pick_reveals_a_previously_collapsed_row_when_returning_from_warnings() {
    let (mut app, state, mut backend, _, _) = scrolled();
    app.surface().run_in_runtime(|| {
        state.toggle_collapse(2);
        state.active_tab.set(DevToolsTab::Warnings);
    });
    draw(&mut app, &mut backend, 6);
    app.surface().run_in_runtime(|| state.on_external_pick(20));
    draw(&mut app, &mut backend, 8);
    draw(&mut app, &mut backend, 10);
    let list = app
        .surface()
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    assert_selected(
        &app,
        &state,
        &backend,
        list,
        backend.scroll_offset(list).0,
        19,
    );
}

#[test]
fn tree_selection_preserves_the_users_overlay_choice() {
    let (mut app, state, mut backend, list, _) = scrolled();
    for (frame, flags) in [(6, 0), (8, OVERLAY_BOX_MODEL), (10, 0)] {
        if frame != 6 {
            app.surface()
                .run_in_runtime(|| state.toggle_overlay_flag(OVERLAY_BOX_MODEL));
        }
        key(&mut app, &mut backend, list, "ArrowDown", frame);
        app.surface()
            .run_in_runtime(|| assert_eq!(state.overlay_flags.get(), flags));
    }
}
