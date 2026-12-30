//! Skia desktop routing and viewport budgets with native text metrics.
use super::*;
use nativeview_backend_skia_desktop::{
    DesktopSession, RuntimeAppDesktopBridge, write_pixel_buffer_png,
};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn desktop(width: f32, height: f32, mode: DevToolsDockMode) -> (Session, DevToolsState) {
    let (app, state) = panel(Rc::default());
    toolbar::with_plugins(&app, &state, mode);
    if mode == DevToolsDockMode::Bottom {
        source::long_id(&app, &state);
    }
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        PANEL,
        viewport(width, height),
        ColorRgba::WHITE,
        false,
    );
    settle(&mut session);
    (session, state)
}

fn settle(session: &mut Session) {
    for _ in 0..3 {
        session.render_and_rasterize().unwrap();
    }
}

fn bounds(session: &Session, name: &str) -> LayoutRect {
    let id = session.store().get_by_test_id(name).unwrap();
    session
        .backend()
        .visual_rect_of(session.store(), id)
        .unwrap()
}

fn capture(session: &Session, width: f32, height: f32) {
    if let Some(dir) = std::env::var_os("NV_DEVTOOLS_TREE_SHOTS") {
        let dir = std::path::PathBuf::from(dir);
        let stem = format!("{width}x{height}");
        write_pixel_buffer_png(session.pixel_buffer(), &dir.join(format!("{stem}.png"))).unwrap();
        let mut web = nativeview_backend_web::WebBackend::new();
        web.set_viewport(PANEL, viewport(width, height));
        let ssr = web.render_ssr(session.store());
        std::fs::write(dir.join(format!("{stem}.html")), format!(
            r#"<!doctype html><meta charset="utf-8"><style>html,body{{margin:0;height:100%}}{}{}</style>{}"#,
            ssr.base_css, ssr.style_css, ssr.html
        )).unwrap();
    }
}

#[test]
fn right_docks_reserve_a_usable_tree_and_inspector() {
    for (width, height) in [
        (420., 760.),
        (420., 440.),
        (420., 480.),
        (280., 480.),
        (240., 480.),
    ] {
        let (session, _) = desktop(width, height, DevToolsDockMode::Right);
        capture(&session, width, height);
        let tree = bounds(&session, "nv-devtools-tree-list");
        let inspector = bounds(&session, "nv-devtools-inspector-pane");
        assert!(tree.height >= 120., "{width}×{height} tree: {tree:?}");
        assert!(
            inspector.height >= 110.,
            "{width}×{height} inspector: {inspector:?}"
        );
    }
}

#[test]
fn bottom_docks_gain_tree_space_continuously_as_they_grow() {
    let (mut session, _) = desktop(320., 260., DevToolsDockMode::Bottom);
    let mut previous = 0.;
    for height in [260, 280, 299, 300, 301, 302, 320, 340, 360] {
        session.resize(320, height, 1.).unwrap();
        settle(&mut session);
        capture(&session, 320., height as f32);
        let tree = bounds(&session, "nv-devtools-tree-list");
        assert!(
            tree.height >= 100. && tree.height >= previous,
            "320×{height}: {tree:?} after {previous}"
        );
        previous = tree.height;
    }
    for width in [280, 240] {
        session.resize(width, 260, 1.).unwrap();
        settle(&mut session);
        capture(&session, width as f32, 260.);
        assert!(bounds(&session, "nv-devtools-tree-list").height >= 100.);
    }
}

#[test]
fn narrow_inspector_keeps_reset_clear_of_the_selected_node_title() {
    for width in [240., 280., 320.] {
        let (session, _) = desktop(width, 260., DevToolsDockMode::Bottom);
        let reset = bounds(&session, "nv-dt-reset-all");
        let store = session.store();
        let button = store.get_by_test_id("nv-dt-reset-all").unwrap();
        let group = store.parent(button).unwrap();
        let header = store.parent(group).unwrap();
        let title = session
            .backend()
            .visual_rect_of(store, store.children(header)[0])
            .unwrap();
        let area = session.backend().visual_rect_of(store, header).unwrap();
        assert_eq!(
            intersect_rects(title, reset),
            None,
            "{width}px: {reset:?} overlaps {title:?}"
        );
        assert_eq!(intersect_rects(area, reset), Some(reset));
        assert!(
            reset.height <= bounds(&session, "nv-dt-pick").height,
            "{width}px: {reset:?} wraps"
        );
    }
}

#[test]
fn home_end_and_page_keys_move_and_reveal_one_viewport_at_a_time() {
    let (mut session, state) = desktop(420., 760., DevToolsDockMode::Right);
    let list = session
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    session.focus_node(Some(list)).unwrap();
    let view = bounds(&session, "nv-devtools-tree-list");
    let page = (1..=DEPTH + 1)
        .take_while(|id| {
            let row = bounds(&session, &format!("nv-dt-row-{id}"));
            row.y + row.height <= view.y + view.height - 8.
        })
        .count();
    assert!((2..DEPTH).contains(&page));
    for (name, expected) in [
        ("End", DEPTH + 1),
        ("PageUp", DEPTH + 1 - page),
        ("PageDown", DEPTH + 1),
        ("Home", 1),
        ("PageDown", 1 + page),
        ("PageUp", 1),
    ] {
        session
            .handle_keydown(name, false, false, false, false)
            .unwrap();
        settle(&mut session);
        session.app().app().surface().run_in_runtime(|| {
            assert_eq!(state.selected_id.get(), Some(expected as u32), "{name}");
        });
        let row = bounds(&session, &format!("nv-dt-row-{expected}"));
        assert!(
            row.y >= view.y && row.y + row.height <= view.y + view.height,
            "{name}: {row:?} outside {view:?}"
        );
    }
}

#[test]
fn desktop_wheel_offset_survives_disclosure_resize_and_refresh() {
    let (app, state, truncate) = reveal::branching();
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        PANEL,
        viewport(420., 760.),
        ColorRgba::WHITE,
        false,
    );
    settle(&mut session);
    let list = session
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    let view = bounds(&session, "nv-devtools-tree-list");
    let group = session.app().app().surface().run_in_runtime(|| {
        state.on_external_pick(reveal::id(&state, "leaf-3-9"));
        reveal::id(&state, "group-6")
    });
    settle(&mut session);
    let toggle = format!("nv-dt-toggle-{group}");
    let target = bounds(&session, &toggle);
    session
        .handle_scroll_logical(
            view.x + view.width / 2.,
            view.y + view.height / 2.,
            0.,
            target.y - view.y - view.height / 2.,
        )
        .unwrap();
    settle(&mut session);
    let before = session.backend().scroll_offset(list);
    assert!(before.1 > 0.);
    let target = bounds(&session, &toggle);
    let (x, y) = (target.x + target.width / 2., target.y + target.height / 2.);
    assert_eq!(intersect_rects(view, target), Some(target));
    session
        .handle_pointer_down_logical(x, y, 0, Default::default())
        .unwrap();
    session
        .handle_pointer_up_logical_ex(x, y, 0, Default::default())
        .unwrap();
    settle(&mut session);
    session
        .app()
        .app()
        .surface()
        .run_in_runtime(|| assert!(state.collapsed.get().contains(&group)));
    assert_eq!(session.backend().scroll_offset(list), before);
    session.resize(424, 760, 1.).unwrap();
    settle(&mut session);
    assert_eq!(session.backend().scroll_offset(list), before);
    truncate.set(true);
    session
        .app()
        .app()
        .surface()
        .run_in_runtime(|| state.refresh());
    settle(&mut session);
    assert_eq!(session.backend().scroll_offset(list), before);
}
