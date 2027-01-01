//! Exercise the real Elements split (only part of the dock width belongs to the tree).
use super::*;
use nativeview_abi::{EventBatchBuf, NodeId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_devtools::DevToolsState;
use nativeview_engine::LayoutRect;
use nativeview_engine::devtools::ComponentUse;
use nativeview_layout::{intersect_rects, resolve_inherited_text};
use nativeview_tables::tables::Overflow;
use nativeview_test_support::text::subtree_text;
use nativeview_view::Node;

const PANEL: SurfaceId = SurfaceId::ROOT;
const DEPTH: usize = 20;
const FILE: &str = "src/components/administration/preferences/notification_settings_card.rs";

fn panel(opened: Rc<RefCell<Vec<SourcePlace>>>) -> (ReactiveRuntimeApp, DevToolsState) {
    configured_panel(opened, Rc::new(std::cell::Cell::new(true)), Rc::default())
}

fn configured_panel(
    opened: Rc<RefCell<Vec<SourcePlace>>>,
    connected: Rc<std::cell::Cell<bool>>,
    edits: Rc<RefCell<Vec<nativeview_engine::devtools::SourceEdit>>>,
) -> (ReactiveRuntimeApp, DevToolsState) {
    let mut fixture = InspectedFixture::with_view(|| {
        (0..DEPTH - 1).fold(Node::new(), |child, _| Node::new().child(child))
    });
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        if let DevToolsRequest::Source(request) = req {
            if !connected.get() {
                return DevToolsResponse::Error {
                    code: 503,
                    message: "Source unavailable".into(),
                };
            }
            if let SourceRequest::Edit(edit) = request {
                edits.borrow_mut().push((**edit).clone());
            }
            if let SourceRequest::Open(place) = request {
                opened.borrow_mut().push(place.clone());
            }
            return DevToolsResponse::Source(SourceAnswer::default());
        }
        let mut response = fixture.handle(req);
        match &mut response {
            DevToolsResponse::Tree(tree) => {
                tree.selected_node = Some(tree.nodes[0].node_id.raw());
                for node in &mut tree.nodes {
                    node.component = Some(format!(
                        "NotificationPreferencesEditorSection{}",
                        node.depth
                    ));
                    node.test_id =
                        Some("notification-preferences-card-primary-action-button".into());
                    node.text_preview =
                        Some("Configure notifications for all workspace members".into());
                    node.warnings = 1;
                    node.has_overrides = true;
                    node.rect = Some(LayoutRect {
                        width: 1280.0,
                        height: 768.0,
                        ..Default::default()
                    });
                }
            }
            DevToolsResponse::NodeDetail(detail) => {
                detail.place = Some(SourcePlace {
                    file: FILE.into(),
                    line: 123,
                    col: 8,
                    ..Default::default()
                });
                detail.components = [
                    "App",
                    "Shell",
                    "Page",
                    "Card",
                    "NotificationPreferencesEditorSection",
                ]
                .into_iter()
                .map(|name| ComponentUse {
                    name: name.into(),
                    used: None,
                    defined: None,
                    inputs: vec![],
                })
                .collect();
            }
            _ => {}
        }
        response
    })));
    build_devtools_app(
        PANEL,
        transport,
        DevToolsDockMode::Bottom,
        DevToolsCallbacks {
            on_close: Some(Rc::new(|| {})),
            ..DevToolsCallbacks::default()
        },
    )
}

fn rect(backend: &HeadlessBackend, id: NodeId) -> LayoutRect {
    let r = backend.layout_of(id).expect("laid out");
    assert!(r.is_finite_non_empty(), "collapsed {id:?}: {r:?}");
    r
}

fn assert_separated(store: &NodeStore, backend: &HeadlessBackend, id: NodeId, count: usize) {
    let mut labels = Vec::new();
    let parent = rect(backend, id);
    for &child in store.children(id) {
        let text = subtree_text(store, child, TextScope::Visible);
        if text.is_empty() {
            continue;
        }
        let mut r = rect(backend, child);
        // A flex box can shrink while its unbreakable text still paints over the next box.
        let style = resolve_inherited_text(store, child, Default::default()).in_store(store);
        let (width, height) = backend.scene().text_measurer().measure(&text, &style, None);
        if store
            .try_row::<Visual>(child)
            .is_none_or(|v| v.overflow_x() == Overflow::Visible)
        {
            r.width = r.width.max(width.floor());
        }
        for (prev, other) in &labels {
            assert_eq!(
                intersect_rects(*prev, r),
                None,
                "{}px: {other} {prev:?} overlaps {text} {r:?}",
                backend.viewport().width
            );
        }
        let content = backend
            .layout_engine()
            .box_edges_of(child)
            .unwrap_or_else(|| nativeview_layout::resolve_fallback_box_edges(store, child, r))
            .content_box(r);
        assert!(
            content.height <= height.ceil() + 1.,
            "{text} wraps: {content:?}, single line {height}"
        );
        assert_eq!(
            intersect_rects(parent, r),
            Some(r),
            "{text} outside {parent:?}"
        );
        labels.push((r, text));
    }
    assert_eq!(labels.len(), count, "{labels:?}");
}

#[test]
fn tree_labels_stay_separate_in_bottom_dock() {
    for (width, height) in [
        (320., 260.),
        (280., 260.),
        (480., 300.),
        (900., 500.),
        (800., 500.),
        (1200., 500.),
    ] {
        let (mut app, state) = panel(Rc::default());
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            PANEL,
            Viewport {
                width,
                height,
                scale_factor: 1.0,
            },
        );
        draw(&mut app, &mut backend, 1);
        let store = app.surface().store();
        let list = rect(
            &backend,
            store.get_by_test_id("nv-devtools-tree-list").unwrap(),
        );
        let bar = store.get_by_test_id("nv-dt-structure-bar").unwrap();
        let actions = store.children(bar)[0];
        assert_separated(store, &backend, actions, 7);
        let bar_rect = rect(&backend, bar);
        let delete = store.get_by_test_id("nv-dt-act-delete").unwrap();
        let action_width = rect(&backend, actions).width;
        backend
            .scene_mut()
            .set_scroll_offset_clamped(store, bar, action_width, 0.);
        let button = backend.scene().visual_rect_of(store, delete).unwrap();
        assert_eq!(
            intersect_rects(bar_rect, button),
            Some(button),
            "Delete must be reachable"
        );
        let rows = app.surface().run_in_runtime(|| state.visible_tree_rows());
        assert_eq!(rows.len(), DEPTH + 1);
        let mut bottom = 0.0;
        for row in rows {
            let id = store
                .find_by_test_id(&format!("nv-dt-row-{}", row.node_id.raw()))
                .unwrap();
            let r = rect(&backend, id);
            assert!(
                r.y >= bottom,
                "adjacent rows intersect at {width}px: {r:?} after {bottom}"
            );
            assert!(
                list.height >= r.height,
                "tree has no room for one row at {width}px: {list:?}, {r:?}"
            );
            let toggle = rect(
                &backend,
                store
                    .get_by_test_id(&format!("nv-dt-toggle-{}", row.node_id.raw()))
                    .unwrap(),
            );
            assert!(
                toggle.x + toggle.width <= list.x + list.width,
                "unreachable disclosure {toggle:?} in {list:?}"
            );
            bottom = r.y + r.height;
            assert_separated(store, &backend, id, 9);
        }
        let path = store.get_by_test_id("nv-dt-components").unwrap();
        assert_separated(store, &backend, path, 5);
        let source = store.get_by_test_id("nv-dt-place-element").unwrap();
        assert_separated(store, &backend, source, 2);
        let crumbs = store.find_by_test_id("nv-dt-breadcrumbs").unwrap();
        assert_separated(store, &backend, crumbs, 2);
        let footer = rect(&backend, crumbs);
        assert!(
            footer.y >= list.y + list.height && footer.y + footer.height <= height,
            "{footer:?} below {list:?}"
        );
    }
}

fn draw(app: &mut ReactiveRuntimeApp, backend: &mut HeadlessBackend, frame: u64) {
    let surface = app.surface_mut();
    surface.commit_to(FrameId(frame), backend).unwrap();
    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(frame + 1), backend).unwrap();
}

fn click(app: &mut ReactiveRuntimeApp, backend: &mut HeadlessBackend, target: NodeId, frame: u64) {
    let store = app.surface().store();
    let scene = backend.scene();
    let r = scene.visual_rect_of(store, target).unwrap();
    let (x, y) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let hit = scene.hit_test_painted(store, x, y).expect("hit target");
    let mut batch = EventBatchBuf::new();
    batch.push_press(PANEL, hit, TimestampUs(frame), x, y);
    app.surface_mut().dispatch_events(batch.as_validated());
    draw(app, backend, frame);
}

#[test]
fn tree_selection_disclosure_and_source_jump_survive_scrolling() {
    let opened = Rc::default();
    let (mut app, state) = panel(Rc::clone(&opened));
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        PANEL,
        Viewport {
            width: 320.,
            height: 260.,
            scale_factor: 1.,
        },
    );
    draw(&mut app, &mut backend, 1);
    let rows = app.surface().run_in_runtime(|| state.visible_tree_rows());
    let selected = rows[12].node_id.raw();
    let store = app.surface().store();
    let list = store.get_by_test_id("nv-devtools-tree-list").unwrap();
    let toggle = store
        .get_by_test_id(&format!("nv-dt-toggle-{selected}"))
        .unwrap();
    let row = store
        .get_by_test_id(&format!("nv-dt-row-{selected}"))
        .unwrap();
    let r = rect(&backend, row);
    let view = rect(&backend, list);
    let y = r.y - view.y;
    let last = *store.children(row).last().unwrap();
    let scene = backend.scene_mut();
    let (x, _, _) = scene.set_scroll_offset_clamped(store, list, r.width, y);
    assert!(x > 0.0, "tree metadata must be reachable");
    let size = scene.visual_rect_of(store, last).unwrap();
    assert!(
        size.x >= view.x && size.x + size.width <= view.x + view.width,
        "{size:?} outside {view:?}"
    );
    click(&mut app, &mut backend, last, 3);
    app.surface()
        .run_in_runtime(|| assert_eq!(state.selected_id.get(), Some(selected)));

    let jump = app
        .surface()
        .store()
        .get_by_test_id("nv-dt-source-jump")
        .unwrap();
    click(&mut app, &mut backend, jump, 5);
    assert_eq!(opened.borrow().len(), 1);
    assert_eq!(opened.borrow()[0].file, FILE);
    assert_eq!(opened.borrow()[0].line, 123);

    backend
        .scene_mut()
        .set_scroll_offset_clamped(app.surface().store(), list, 0., y);
    for (frame, length) in [(7, 13), (9, DEPTH + 1)] {
        click(&mut app, &mut backend, toggle, frame);
        app.surface().run_in_runtime(|| {
            assert_eq!(state.visible_tree_rows().len(), length);
            assert_eq!(state.selected_id.get(), Some(selected));
        });
    }
}

/// Check the same dock with platform font metrics and the desktop pointer router.
#[cfg(feature = "skia")]
#[test]
fn desktop_docks_reveal_keyboard_selection_and_route_disclosure_clicks() {
    use nativeview_backend_skia_desktop::{
        DesktopSession, RuntimeAppDesktopBridge, write_pixel_buffer_png,
    };

    for (width, height, mode) in [
        (320., 260., DevToolsDockMode::Bottom),
        (420., 760., DevToolsDockMode::Right),
        (900., 500., DevToolsDockMode::Bottom),
    ] {
        let (app, state) = panel(Rc::default());
        toolbar::with_plugins(&app, &state, mode);
        app.surface()
            .run_in_runtime(|| state.dark_mode.set(width != 900.));
        let mut session = DesktopSession::new(
            RuntimeAppDesktopBridge::new(app),
            PANEL,
            Viewport {
                width,
                height,
                scale_factor: 1.0,
            },
            ColorRgba::WHITE,
            false,
        );
        session.render_and_rasterize().unwrap();
        session.render_and_rasterize().unwrap();
        session.render_and_rasterize().unwrap();
        if let Some(dir) = std::env::var_os("NV_DEVTOOLS_TREE_SHOTS") {
            let file = std::path::PathBuf::from(dir).join(format!("tree-{width}.png"));
            write_pixel_buffer_png(session.pixel_buffer(), &file).unwrap();
        }
        let root = session.store().get_by_test_id("nv-dt-toggle-1").unwrap();
        let r = session.layout_of(root).unwrap();
        let (x, y) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
        for count in [1, DEPTH + 1] {
            session
                .handle_pointer_down_logical(x, y, 0, Default::default())
                .unwrap();
            session
                .handle_pointer_up_logical_ex(x, y, 0, Default::default())
                .unwrap();
            session.render_and_rasterize().unwrap();
            session.app().app().surface().run_in_runtime(|| {
                assert_eq!(state.visible_tree_rows().len(), count);
            });
        }
        let list = session
            .store()
            .get_by_test_id("nv-devtools-tree-list")
            .unwrap();
        let view = session.layout_of(list).unwrap();
        session.focus_node(Some(list)).unwrap();
        session
            .handle_scroll_logical(view.x + view.width / 2., view.y + view.height / 2., 75., 0.)
            .unwrap();
        session.render_and_rasterize().unwrap();
        let x = session.backend().scroll_offset(list).0;
        assert!(x > 0.);
        for _ in 0..10 {
            session
                .handle_keydown("ArrowDown", false, false, false, false)
                .unwrap();
            session.render_and_rasterize().unwrap();
        }
        session
            .app()
            .app()
            .surface()
            .run_in_runtime(|| assert_eq!(state.selected_id.get(), Some(11)));
        let row = session.store().get_by_test_id("nv-dt-row-11").unwrap();
        let r = session
            .backend()
            .visual_rect_of(session.store(), row)
            .unwrap();
        assert!(
            r.y >= view.y && r.y + r.height <= view.y + view.height,
            "{r:?} outside {view:?}"
        );
        assert_eq!(session.backend().scroll_offset(list).0, x);
        if let Some(dir) = std::env::var_os("NV_DEVTOOLS_TREE_SHOTS") {
            let file = std::path::PathBuf::from(dir).join(format!("selected-{width}.png"));
            write_pixel_buffer_png(session.pixel_buffer(), &file).unwrap();
        }
    }
}

#[cfg(feature = "skia")]
mod desktop;
mod navigation;
mod reveal;
mod rows;
mod source;
mod toolbar;

fn viewport(width: f32, height: f32) -> Viewport {
    Viewport {
        width,
        height,
        scale_factor: 1.,
    }
}

fn key(
    app: &mut ReactiveRuntimeApp,
    backend: &mut HeadlessBackend,
    id: NodeId,
    key: &str,
    frame: u64,
) {
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput::new(
        PANEL,
        id,
        TimestampUs(frame),
        key,
    ));
    app.surface_mut().dispatch_events(batch.as_validated());
    draw(app, backend, frame);
}
