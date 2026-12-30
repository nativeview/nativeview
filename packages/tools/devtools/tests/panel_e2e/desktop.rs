//! Skia desktop routing and viewport budgets with native text metrics.
mod scales;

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

fn sweep(mode: DevToolsDockMode, width: u32, heights: std::ops::RangeInclusive<u32>) {
    let (mut session, _) = desktop(width as f32, *heights.start() as f32, mode);
    let mut previous = 0.;
    let mut previous_inspector = 0.;
    for height in heights {
        session.resize(width, height, 1.).unwrap();
        settle(&mut session);
        let tree = bounds(&session, "nv-devtools-tree-list");
        let close = bounds(&session, "nv-dt-close");
        let dock = bounds(&session, "nv-devtools-root");
        assert!(
            tree.height >= 120. && tree.height >= previous,
            "{width}×{height}: {tree:?} after {previous}"
        );
        assert!(close.is_finite_non_empty());
        assert_eq!(
            intersect_rects(dock, close),
            Some(close),
            "{width}×{height}"
        );
        let inspector = bounds(&session, "nv-devtools-inspector-pane");
        assert!(
            inspector.height >= 110. && inspector.height >= previous_inspector,
            "{width}×{height}: inspector {inspector:?} after {previous_inspector}"
        );
        previous_inspector = inspector.height;
        previous = tree.height;
    }
}

#[test]
fn bottom_docks_gain_tree_space_continuously_as_they_grow() {
    for width in [320, 240] {
        sweep(DevToolsDockMode::Bottom, width, 260..=500);
    }
    sweep(DevToolsDockMode::Bottom, 800, 300..=300);
}

#[test]
fn right_docks_gain_tree_space_continuously_as_they_grow() {
    sweep(DevToolsDockMode::Right, 420, 440..=760);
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

fn branching_session(app: ReactiveRuntimeApp) -> Session {
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        PANEL,
        viewport(420., 760.),
        ColorRgba::WHITE,
        false,
    );
    settle(&mut session);
    session
}

#[test]
fn desktop_picks_track_expansion_creation_deletion_insertion_and_reorder() {
    use reveal::{Snapshot, id};
    let (app, state, snapshot) = reveal::branching();
    let mut session = branching_session(app);
    let update = |session: &mut Session, action: &dyn Fn()| {
        session.app().app().surface().run_in_runtime(action);
        settle(session);
    };
    let pick = |session: &mut Session, target: u32| {
        update(session, &|| state.on_external_pick(target));
        let view = bounds(session, "nv-devtools-tree-list");
        let row = bounds(session, &format!("nv-dt-row-{target}"));
        assert_eq!(
            intersect_rects(view, row),
            Some(row),
            "pick {target} in {view:?}"
        );
    };
    let [parent, leaf, last, first] = session.app().app().surface().run_in_runtime(|| {
        ["group-3", "leaf-3-9", "leaf-7-9", "leaf-0-3"].map(|name| id(&state, name))
    });
    update(&mut session, &|| state.toggle_collapse(parent));
    pick(&mut session, leaf);
    snapshot.set(Snapshot::TrimLast);
    update(&mut session, &|| state.refresh());
    snapshot.set(Snapshot::Full);
    pick(&mut session, last);
    for count in [1, 12] {
        snapshot.set(Snapshot::RemoveAbove(count));
        pick(&mut session, leaf);
        update(&mut session, &|| state.jump_to_node(parent));
        snapshot.set(Snapshot::Full);
        pick(&mut session, leaf);
        pick(&mut session, last);
    }
    pick(&mut session, first);
    snapshot.set(Snapshot::Reorder);
    pick(&mut session, first);
}

#[test]
fn desktop_wheel_offset_survives_disclosure_resize_and_refresh() {
    let (app, state, snapshot) = reveal::branching();
    let mut session = branching_session(app);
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
    snapshot.set(reveal::Snapshot::TrimLast);
    session
        .app()
        .app()
        .surface()
        .run_in_runtime(|| state.refresh());
    settle(&mut session);
    assert_eq!(session.backend().scroll_offset(list), before);
}

#[test]
fn narrow_plugin_toolbar_never_takes_back_inspector_space() {
    sweep(DevToolsDockMode::Right, 240, 440..=800);
}

#[test]
fn divided_plugin_toolbar_never_takes_back_inspector_space() {
    sweep(DevToolsDockMode::Right, 419, 440..=800);
}

#[test]
fn toolbar_focus_clears_the_fade_in_both_directions() {
    use nativeview_tables::tables::Scroll;
    let controls = [
        "nv-dt-pick",
        "nv-dt-tab-elements",
        "nv-dt-tab-reactivity",
        "nv-dt-tab-a11y",
        "nv-dt-tab-timeline",
        "nv-dt-tab-warnings",
        "nv-dt-tab-plugin-Network",
        "nv-dt-tab-plugin-Storage",
        "nv-dt-tab-plugin-Rendering",
        "nv-dt-flag-box",
        "nv-dt-flag-flash",
        "nv-dt-flag-stack",
        "nv-dt-flag-warn",
        "nv-dt-undo",
        "nv-dt-redo",
        "nv-dt-refresh",
        "nv-dt-dock-right",
        "nv-dt-dock-bottom",
        "nv-dt-dock-detached",
        "nv-dt-theme",
    ];
    for (w, h) in [(240., 480.), (280., 480.), (320., 480.), (419., 600.)] {
        let (mut host, _) = desktop(w, h, DevToolsDockMode::Right);
        for name in controls.into_iter().chain(controls.into_iter().rev()) {
            let id = host.store().get_by_test_id(name).unwrap();
            host.focus_node(Some(id)).unwrap();
            host.ingest_frame().unwrap();
            let button = bounds(&host, name);
            let store = host.store();
            let strip = toolbar::strip(store, name);
            let clip = host.backend().visual_rect_of(store, strip).unwrap();
            let fade = store
                .try_row::<Scroll>(strip)
                .map_or(0., |s| s.fading_edge_length());
            let scroll = host.backend().scroll_offset(strip).0;
            let content = host
                .backend()
                .layout_tree()
                .scene()
                .scroll_content_size(store, strip)
                .unwrap()
                .0;
            let left = clip.x + if scroll > 0. { fade } else { 0. };
            let right = clip.x + clip.width
                - if scroll + clip.width < content {
                    fade
                } else {
                    0.
                };
            assert!(
                button.x >= left && button.x + button.width <= right,
                "{w}×{h} {name} {button:?} clipped by {left}..{right}, scroll {scroll} / {content}"
            );
        }
    }
}

#[test]
fn excess_plugins_scroll_instead_of_displacing_the_inspector() {
    let (mut host, state) = desktop(419., 440., DevToolsDockMode::Right);
    host.app().app().surface().run_in_runtime(|| {
        let template = state.plugins.get().pop().unwrap();
        state.plugins.set(
            (0..18)
                .map(|i| {
                    let mut plugin = template.clone();
                    plugin.id = format!("extension-{i}");
                    plugin.title = format!("Extension {i}");
                    plugin
                })
                .collect(),
        );
    });
    settle(&mut host);
    let list = bounds(&host, "nv-devtools-tree-list");
    let inspector = bounds(&host, "nv-devtools-inspector-pane");
    assert!(
        list.height >= 120. && inspector.height >= 110.,
        "{list:?}, {inspector:?}"
    );
    let last = "nv-dt-tab-plugin-extension-17";
    let id = host.store().get_by_test_id(last).unwrap();
    host.focus_node(Some(id)).unwrap();
    settle(&mut host);
    let tab = bounds(&host, last);
    let close = bounds(&host, "nv-dt-close");
    assert!(tab.x > 0. && tab.x + tab.width <= close.x);
}
