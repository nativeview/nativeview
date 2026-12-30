//! Docked toolbar visibility, keyboard access and focus clearance.
use super::*;
use nativeview_engine::devtools::{DevToolsPluginMeta, WarningEntry};
use nativeview_layout::{FocusMove, FocusTraverseFlags};
use nativeview_tables::tables::{Scroll, Scrollbars};

const PLUGINS: [&str; 3] = ["Network", "Storage", "Rendering"];

pub(super) fn with_plugins(
    app: &ReactiveRuntimeApp,
    state: &DevToolsState,
    mode: DevToolsDockMode,
) {
    app.surface().run_in_runtime(|| {
        state.set_dock_mode(mode);
        state.plugins.set(
            PLUGINS
                .into_iter()
                .map(|name| DevToolsPluginMeta {
                    id: name.into(),
                    title: name.into(),
                    category: "tools".into(),
                    has_ui: true,
                    has_node_inspector: false,
                    actions: vec![],
                })
                .collect(),
        );
        state.warnings.set(
            (1..=22)
                .map(|id| WarningEntry {
                    node_id: NodeId::from_raw_or_null(id),
                    primary_table: "Node".into(),
                    component: None,
                    test_id: None,
                    place: None,
                    warnings: 1,
                    rect: None,
                })
                .collect(),
        );
    });
}

fn toolbar(mode: DevToolsDockMode) -> (ReactiveRuntimeApp, DevToolsState, HeadlessBackend) {
    let (mut app, state) = panel(Rc::default());
    with_plugins(&app, &state, mode);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        PANEL,
        if mode == DevToolsDockMode::Right {
            viewport(420., 760.)
        } else {
            viewport(320., 260.)
        },
    );
    draw(&mut app, &mut backend, 1);
    draw(&mut app, &mut backend, 3);
    (app, state, backend)
}

fn tabs() -> impl Iterator<Item = (String, DevToolsTab)> {
    [
        ("elements", DevToolsTab::Elements),
        ("reactivity", DevToolsTab::Reactivity),
        ("a11y", DevToolsTab::A11y),
        ("timeline", DevToolsTab::Timeline),
        ("warnings", DevToolsTab::Warnings),
    ]
    .into_iter()
    .map(|(key, tab)| (format!("nv-dt-tab-{key}"), tab))
    .chain(PLUGINS.into_iter().map(|name| {
        (
            format!("nv-dt-tab-plugin-{name}"),
            DevToolsTab::Plugin(name.into()),
        )
    }))
}

fn visible(app: &ReactiveRuntimeApp, backend: &HeadlessBackend, name: &str) {
    let store = app.surface().store();
    let node = store.get_by_test_id(name).unwrap();
    let r = backend.scene().visual_rect_of(store, node).unwrap();
    assert!(r.is_finite_non_empty());
    let mut parent = store.parent(node);
    while let Some(id) = parent {
        let clip = backend.scene().visual_rect_of(store, id).unwrap();
        assert_eq!(
            intersect_rects(clip, r),
            Some(r),
            "{name} {r:?} clipped by {clip:?}"
        );
        if id == store.get_by_test_id("nv-devtools-toolbar").unwrap() {
            break;
        }
        parent = store.parent(id).filter(|p| *p != id);
    }
}

#[test]
fn right_dock_shows_every_tab_and_warning_count_without_scrolling() {
    let (app, _, backend) = toolbar(DevToolsDockMode::Right);
    assert_eq!(
        test_id_text(
            app.surface().store(),
            "nv-dt-tab-warnings",
            TextScope::Visible
        ),
        "Warnings (22)"
    );
    for (name, _) in tabs() {
        visible(&app, &backend, &name);
    }
}

#[test]
fn tab_order_and_both_activation_keys_reach_builtin_and_plugin_tabs() {
    let (mut app, state, mut backend) = toolbar(DevToolsDockMode::Right);
    let mut frame = 5;
    for activation in ["Enter", " "] {
        let mut prev = app.surface().store().find_by_test_id("nv-dt-pick");
        for (name, tab) in tabs() {
            let store = app.surface().store();
            let id = store.get_by_test_id(&name).unwrap();
            let next = backend.scene_mut().traverse_focus(
                store,
                prev,
                FocusMove::Next,
                FocusTraverseFlags::NO_WRAP,
            );
            assert_eq!(next.target, Some(id), "tab order at {name}");
            key(&mut app, &mut backend, id, activation, frame);
            app.surface()
                .run_in_runtime(|| assert_eq!(state.active_tab.get(), tab));
            prev = Some(id);
            frame += 2;
        }
    }
}

fn strip(store: &NodeStore, name: &str) -> NodeId {
    let button = store.get_by_test_id(name).unwrap();
    let mut node = store.parent(button).unwrap();
    while store
        .try_row::<Visual>(node)
        .is_none_or(|v| v.overflow_x() != Overflow::Auto)
    {
        node = store.parent(node).expect("horizontal viewport");
    }
    node
}

#[test]
fn bottom_dock_reserves_focus_rings_for_history_buttons() {
    let (app, _, backend) = toolbar(DevToolsDockMode::Bottom);
    let store = app.surface().store();
    for name in ["nv-dt-undo", "nv-dt-redo"] {
        let button = rect(&backend, store.get_by_test_id(name).unwrap());
        let clip = rect(&backend, strip(store, name));
        assert!(
            button.y >= clip.y + 4. && button.y + button.height + 4. <= clip.y + clip.height,
            "{name} {button:?} clipped in {clip:?}"
        );
    }
}

#[test]
fn bottom_dock_preserves_tree_space_with_classic_scrollbars() {
    let (app, _, backend) = toolbar(DevToolsDockMode::Bottom);
    let store = app.surface().store();
    let mut lost = 0.;
    for name in [
        "nv-dt-pick",
        "nv-dt-undo",
        "nv-dt-dock-right",
        "nv-dt-act-delete",
    ] {
        let id = strip(store, name);
        let style = store.try_row::<Scroll>(id);
        if style.is_none_or(|s| s.scrollbars() != Scrollbars::Never) {
            lost += 15.;
        }
    }
    let list = rect(
        &backend,
        store.get_by_test_id("nv-devtools-tree-list").unwrap(),
    );
    assert!(
        list.height - lost >= 40.,
        "only {}px for rows",
        list.height - lost
    );
    assert_eq!(lost, 0.);
}

#[test]
fn bottom_dock_cues_overflow_and_reveals_active_tab_in_both_directions() {
    let (mut app, state, mut backend) = toolbar(DevToolsDockMode::Bottom);
    let store = app.surface().store();
    let strip = strip(store, "nv-dt-pick");
    let y = rect(
        &backend,
        store.get_by_test_id("nv-dt-tab-elements").unwrap(),
    )
    .y;
    for (name, _) in tabs() {
        assert_eq!(rect(&backend, store.get_by_test_id(&name).unwrap()).y, y);
    }
    assert!(
        store
            .try_row::<Scroll>(strip)
            .is_some_and(|s| s.fading_edge_length() > 0.)
    );
    app.surface()
        .run_in_runtime(|| state.select_plugin_tab("Rendering"));
    draw(&mut app, &mut backend, 5);
    visible(&app, &backend, "nv-dt-tab-plugin-Rendering");
    assert!(backend.scroll_offset(strip).0 > 0.);
    app.surface()
        .run_in_runtime(|| state.active_tab.set(DevToolsTab::Elements));
    draw(&mut app, &mut backend, 7);
    visible(&app, &backend, "nv-dt-tab-elements");
}

#[test]
fn web_docks_export_accessible_tab_controls() {
    for mode in [DevToolsDockMode::Right, DevToolsDockMode::Bottom] {
        let (app, _, backend) = toolbar(mode);
        let mut web = nativeview_backend_web::WebBackend::new();
        web.set_viewport(PANEL, backend.viewport());
        let ssr = web.render_ssr(app.surface().store());
        if let Some(dir) = std::env::var_os("NV_DEVTOOLS_TREE_SHOTS") {
            let file = std::path::PathBuf::from(dir).join(format!("web-{}.html", mode.as_str()));
            std::fs::write(file,format!(r#"<!doctype html><meta charset="utf-8"><style>html,body{{margin:0;height:100%}}{}{}</style>{}"#,ssr.base_css,ssr.style_css,ssr.html)).unwrap();
        }
        assert_eq!(ssr.html.matches(r#"role="tab""#).count(), 8);
        assert!(ssr.html.contains(r#"aria-selected="true""#));
    }
}

#[test]
fn active_plugin_stays_visible_when_the_panel_changes_height() {
    let (mut app, state, mut backend) = toolbar(DevToolsDockMode::Right);
    app.surface()
        .run_in_runtime(|| state.select_plugin_tab("Rendering"));
    for (frame, height) in [(5, 760.), (9, 260.), (13, 760.), (17, 260.)] {
        backend.set_viewport(PANEL, viewport(420., height));
        draw(&mut app, &mut backend, frame);
        draw(&mut app, &mut backend, frame + 2);
        visible(&app, &backend, "nv-dt-tab-plugin-Rendering");
        if height > 300. {
            for (name, _) in tabs() {
                visible(&app, &backend, &name);
            }
        }
    }
}
