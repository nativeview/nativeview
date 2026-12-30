//! Pointer and keyboard focus share a scroll strip. A pointer must finish
//! the press on the original control before a reveal can move the strip.
use super::*;
use nativeview_backend_skia::FocusModality;
use nativeview_devtools::{OVERLAY_PAINT_FLASHES, OVERLAY_STACKING, OVERLAY_WARNINGS};
use nativeview_tables::tables::Scroll;

fn strip_bounds(host: &Session, name: &str) -> (NodeId, LayoutRect) {
    let store = host.store();
    let strip = toolbar::strip(store, name);
    (strip, host.backend().visual_rect_of(store, strip).unwrap())
}

fn focused_and_clear(host: &Session, name: &str) -> bool {
    let (strip, clip) = strip_bounds(host, name);
    let button = bounds(host, name);
    let store = host.store();
    let fade = store
        .try_row::<Scroll>(strip)
        .map_or(0., |s| s.fading_edge_length());
    let scroll = host.backend().scroll_offset(strip).0;
    let content = host.backend().scroll_content_size(store, strip).unwrap().0;
    let left = clip.x + if scroll > 0. { fade } else { 0. };
    let right = clip.x + clip.width
        - if scroll + clip.width < content {
            fade
        } else {
            0.
        };
    let focused = host.focused_node() == store.find_by_test_id(name);
    let visible = button.x >= left && button.x + button.width <= right;
    if !focused || !visible {
        eprintln!(
            "{name} focused={focused}, {button:?}, visible edges {left}..{right}, scroll {scroll}/{content}"
        );
    }
    focused && visible
}

pub(super) fn focus(host: &mut Session, name: &str) {
    let id = host.store().get_by_test_id(name).unwrap();
    host.focus_node_with_modality(Some(id), FocusModality::Keyboard)
        .unwrap();
    host.ingest_frame().unwrap();
    assert!(focused_and_clear(host, name), "before changing the dock");
}

fn click_partial(host: &mut Session, name: &str) -> bool {
    let (strip, clip) = strip_bounds(host, name);
    let button = bounds(host, name);
    let edge = clip.x + clip.width;
    let delta = button.x + 16. - edge;
    host.handle_scroll_logical(clip.x + 50., button.y + 8., delta, 0.)
        .unwrap();
    settle(host);
    let button = bounds(host, name);
    let slice = intersect_rects(clip, button).unwrap();
    assert!((10. ..=20.).contains(&slice.width), "{name}: {slice:?}");
    let x = slice.x + slice.width / 2.;
    let y = slice.y + slice.height / 2.;
    let before = host.backend().scroll_offset(strip);
    host.handle_pointer_down_logical(x, y, 0, Default::default())
        .unwrap();
    settle(host);
    let held = host.backend().scroll_offset(strip);
    host.handle_pointer_up_logical_ex(x, y, 0, Default::default())
        .unwrap();
    settle(host);
    before == held
}

#[test]
fn partial_flag_clicks_activate_on_the_first_release() {
    let (mut host, state) = desktop(240., 480., DevToolsDockMode::Bottom);
    let mut failures = Vec::new();
    for (name, bit) in [
        ("nv-dt-flag-box", OVERLAY_BOX_MODEL),
        ("nv-dt-flag-flash", OVERLAY_PAINT_FLASHES),
        ("nv-dt-flag-stack", OVERLAY_STACKING),
        ("nv-dt-flag-warn", OVERLAY_WARNINGS),
    ] {
        let flags = |host: &Session| {
            host.app()
                .app()
                .surface()
                .run_in_runtime(|| state.overlay_flags.get())
        };
        let before = flags(&host);
        let stationary = click_partial(&mut host, name);
        if !stationary || flags(&host) != before ^ bit {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "moved or missed {failures:?}");
}

#[test]
fn partial_tab_clicks_activate_on_the_first_release() {
    let (mut host, state) = desktop(240., 480., DevToolsDockMode::Bottom);
    let mut failures = Vec::new();
    for (name, tab) in [
        ("nv-dt-tab-a11y", DevToolsTab::A11y),
        ("nv-dt-tab-timeline", DevToolsTab::Timeline),
        ("nv-dt-tab-warnings", DevToolsTab::Warnings),
        (
            "nv-dt-tab-plugin-Rendering",
            DevToolsTab::Plugin("Rendering".into()),
        ),
    ] {
        let stationary = click_partial(&mut host, name);
        let selected = host
            .app()
            .app()
            .surface()
            .run_in_runtime(|| state.active_tab.get());
        if !stationary || selected != tab {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "moved or missed {failures:?}");
}

#[test]
fn dock_switch_keeps_the_activated_control_in_view() {
    let (mut host, state) = desktop(419., 600., DevToolsDockMode::Right);
    let mut failures = Vec::new();
    for (name, mode) in [
        ("nv-dt-dock-bottom", DevToolsDockMode::Bottom),
        ("nv-dt-dock-right", DevToolsDockMode::Right),
    ] {
        focus(&mut host, name);
        host.handle_keydown("Enter", false, false, false, false)
            .unwrap();
        settle(&mut host);
        host.app()
            .app()
            .surface()
            .run_in_runtime(|| assert_eq!(state.dock_mode.get(), mode));
        if !focused_and_clear(&host, name) {
            failures.push(name);
        }
    }
    assert!(
        failures.is_empty(),
        "lost focus or visibility: {failures:?}"
    );
}

#[test]
fn resize_keeps_the_focused_control_in_view() {
    let mut failures = Vec::new();
    for name in [
        "nv-dt-dock-detached",
        "nv-dt-theme",
        "nv-dt-flag-warn",
        "nv-dt-tab-warnings",
    ] {
        let (mut host, _) = desktop(320., 480., DevToolsDockMode::Right);
        focus(&mut host, name);
        for width in [240, 419, 280] {
            host.resize(width, 480, 1.).unwrap();
            settle(&mut host);
            if !focused_and_clear(&host, name) {
                failures.push((name, width));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "lost focus or visibility: {failures:?}"
    );
}

#[test]
fn blurring_the_toolbar_restores_active_tab_priority_on_resize() {
    let (mut host, _) = desktop(320., 480., DevToolsDockMode::Bottom);
    focus(&mut host, "nv-dt-theme");
    let list = host
        .store()
        .get_by_test_id("nv-devtools-tree-list")
        .unwrap();
    host.focus_node(Some(list)).unwrap();
    host.resize(240, 480, 1.).unwrap();
    settle(&mut host);
    let (_, clip) = strip_bounds(&host, "nv-dt-tab-elements");
    let active = bounds(&host, "nv-dt-tab-elements");
    assert_eq!(intersect_rects(clip, active), Some(active));
}
