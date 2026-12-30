//! Source jump availability and readable location suffixes.
use super::*;

fn assert_visible_tail(store: &NodeStore, b: &HeadlessBackend, container: NodeId, tail: &str) {
    let label = store
        .live_nodes()
        .find(|&node| {
            store
                .try_row::<TextContent>(node)
                .is_some_and(|t| t.text().ends_with(tail))
                && nativeview_engine::is_within_subtree(store, node, container)
        })
        .unwrap_or_else(|| panic!("missing {tail}"));
    let text = store.row::<TextContent>(label);
    let style = b.layout_engine().resolved_text(label).in_store(store);
    let (width, _) = b.scene().text_measurer().measure(text.text(), &style, None);
    let mut bounds = rect(b, label);
    bounds.width = width.floor();
    let mut current = label;
    while current != container {
        current = store.parent(current).unwrap();
        let clip = rect(b, current);
        assert_eq!(
            intersect_rects(clip, bounds),
            Some(bounds),
            "{tail} in {bounds:?} clipped by {clip:?}"
        );
    }
}

#[test]
fn breadcrumbs_preserve_the_node_and_source_line_at_narrow_and_wide_widths() {
    for width in [320., 900.] {
        let (mut app, _) = panel(Rc::default());
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(PANEL, viewport(width, 500.));
        draw(&mut app, &mut backend, 1);
        let store = app.surface().store();
        let crumbs = store.get_by_test_id("nv-dt-breadcrumbs").unwrap();
        assert_separated(store, &backend, crumbs, 2);
        assert_visible_tail(store, &backend, crumbs, "#1");
        assert_visible_tail(store, &backend, crumbs, ":123");
        if width == 900. {
            let jump = store.get_by_test_id("nv-dt-source-jump").unwrap();
            let text = subtree_text(store, jump, TextScope::Visible);
            assert_eq!(text, "notification_settings_card.rs:123");
        }
    }
}

#[test]
fn source_jump_only_enters_tab_order_when_connected() {
    let opened = Rc::default();
    let connected = Rc::new(std::cell::Cell::new(false));
    let (mut app, state) =
        configured_panel(Rc::clone(&opened), Rc::clone(&connected), Rc::default());
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(PANEL, viewport(420., 760.));
    draw(&mut app, &mut backend, 1);
    app.surface()
        .run_in_runtime(|| assert!(state.status_error.get().is_none()));
    let jump = app
        .surface()
        .store()
        .get_by_test_id("nv-dt-source-jump")
        .unwrap();
    assert!(!nativeview_engine::is_tabbable_self(
        app.surface().store(),
        jump
    ));
    key(&mut app, &mut backend, jump, "Enter", 3);
    click(&mut app, &mut backend, jump, 5);
    app.surface()
        .run_in_runtime(|| assert!(state.status_error.get().is_none()));
    connected.set(true);
    app.surface().run_in_runtime(|| state.refresh());
    draw(&mut app, &mut backend, 7);
    let jump = app
        .surface()
        .store()
        .get_by_test_id("nv-dt-source-jump")
        .unwrap();
    assert!(nativeview_engine::is_tabbable_self(
        app.surface().store(),
        jump
    ));
    key(&mut app, &mut backend, jump, "Enter", 9);
    assert_eq!(opened.borrow().len(), 1);
    assert_eq!(opened.borrow()[0].file, FILE);
}

#[test]
fn long_source_expression_keeps_the_place_row_on_one_line() {
    for width in [320., 900.] {
        let (mut app, state) = panel(Rc::default());
        app.surface().run_in_runtime(|| {
            let mut d = state.detail.get().unwrap();
            d.place.as_mut().unwrap().code =
                Some("Node(view_options_and_event_handlers)".repeat(12));
            state.detail.set(Some(d));
        });
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(PANEL, viewport(width, 500.));
        draw(&mut app, &mut backend, 1);
        let store = app.surface().store();
        let id = store.get_by_test_id("nv-dt-place-element").unwrap();
        assert_separated(store, &backend, id, 3);
        assert_visible_tail(store, &backend, id, ":123");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn missing_runtime_returns_503_without_dispatching_a_source_edit() {
    use std::sync::mpsc;
    let (sent, rx) = mpsc::channel();
    let ask = nativeview_devtools::async_source_callback(move |request| {
        let _ = sent.send(request);
        DevToolsResponse::Source(SourceAnswer::default())
    });
    let reply = Rc::new(RefCell::new(None));
    let out = Rc::clone(&reply);
    ask(
        SourceRequest::Undo,
        Box::new(move |response| *out.borrow_mut() = Some(response)),
    );
    assert!(
        matches!(&*reply.borrow(),Some(DevToolsResponse::Error{code:503,message}) if message.contains("runtime"))
    );
    drop(ask);
    assert!(rx.recv().is_err(), "an undeliverable edit must not run");
}

#[test]
fn narrow_crumb_keeps_a_generational_id_and_the_moved_line() {
    let (mut app, state) = panel(Rc::default());
    long_id(&app, &state);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(PANEL, viewport(320., 260.));
    draw(&mut app, &mut backend, 1);
    let store = app.surface().store();
    let crumbs = store.get_by_test_id("nv-dt-breadcrumbs").unwrap();
    assert_separated(store, &backend, crumbs, 2);
    assert_visible_tail(store, &backend, crumbs, "#16801234");
    assert_visible_tail(store, &backend, crumbs, ":734");
}

#[test]
fn the_line_number_survives_a_long_id_in_the_narrowest_docks() {
    for width in [280., 240.] {
        let (mut app, state) = panel(Rc::default());
        long_id(&app, &state);
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(PANEL, viewport(width, 260.));
        draw(&mut app, &mut backend, 1);
        let store = app.surface().store();
        let crumbs = store.get_by_test_id("nv-dt-breadcrumbs").unwrap();
        assert_visible_tail(store, &backend, crumbs, ":734");
    }
}

pub(super) fn long_id(app: &ReactiveRuntimeApp, state: &DevToolsState) {
    app.surface().run_in_runtime(|| {
        let mut detail = state.detail.get().unwrap();
        detail.node_id = NodeId::from_raw_or_null(16801234);
        detail.place.as_mut().unwrap().now = Some((734, 8));
        state.detail.set(Some(detail));
    });
}
