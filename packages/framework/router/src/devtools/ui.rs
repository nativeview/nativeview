//! Interactive NativeView DevTools UI tab and Elements node-inspector section for `nv.router`
//! (`devtools` feature).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use crate::route::Routable;

use super::events::{RouterEventKind, RouterHistoryEvent};
use super::handle::RouterDevToolsHandle;
use super::inspect::{
    HistoryEntrySnapshot, ModalEntrySnapshot, RouterNodeMeta, RouterSnapshotData,
};

/// Test ID for the `Back` toolbar button.
pub const TEST_ID_BACK_BTN: &str = "nv-router-dt-back";
/// Test ID for the `Forward` toolbar button.
pub const TEST_ID_FORWARD_BTN: &str = "nv-router-dt-forward";
/// Test ID for the `Pop Modal` toolbar button.
pub const TEST_ID_POP_MODAL_BTN: &str = "nv-router-dt-pop-modal";
/// Test ID for the `Clear Log` toolbar button.
pub const TEST_ID_CLEAR_LOG_BTN: &str = "nv-router-dt-clear-log";
/// Test ID for the top-most modal dismiss button inside the Active Modals section.
pub const TEST_ID_MODAL_DISMISS_BTN: &str = "nv-router-dt-modal-dismiss";

/// Builds the full interactive NativeView tab view for the `"nv.router"` DevTools plugin.
pub(crate) fn router_tab_view<R: Routable>(
    handle: RouterDevToolsHandle<R>,
    ctx: PluginUiContext,
) -> AnyView {
    let pal = move || ctx.palette();
    let local_tick = LocalSignal::new(0u64);

    let snap_handle = handle.clone();
    let snap_memo = Memo::new(move || {
        let _ = ctx.refresh_tick.get();
        let _ = local_tick.get();
        (snap_handle.snapshot_data(), ctx.dark_mode.get())
    });

    let toolbar = controls_toolbar(handle.clone(), local_tick, pal);
    let body = Match::new(snap_memo, move |(snap, _dark)| {
        let h_body = handle.clone();
        Node::new()
            .test_id("nv-router-dt-body")
            .style(TypedStyle::new().flex_col().gap(8.0))
            .child(current_route_section(snap, pal))
            .child(history_stack_section(snap, h_body.clone(), local_tick, pal))
            .child(active_modals_section(snap, h_body, local_tick, pal))
            .child(event_log_section(snap, pal))
    })
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
}

fn bump(sig: LocalSignal<u64>) {
    let next = sig.with_untracked(|v| v.wrapping_add(1));
    sig.set(next);
}

fn controls_toolbar<R: Routable>(
    handle: RouterDevToolsHandle<R>,
    local_tick: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let h_back = handle.clone();
    let h_fwd = handle.clone();
    let h_modal = handle.clone();
    let h_clear = handle;

    dt_toolbar(
        pal,
        vec![
            dt_button(TEST_ID_BACK_BTN, "Back", pal, move || {
                let _ = h_back.go(-1);
                bump(local_tick);
            }),
            dt_button(TEST_ID_FORWARD_BTN, "Forward", pal, move || {
                let _ = h_fwd.go(1);
                bump(local_tick);
            }),
            dt_button(TEST_ID_POP_MODAL_BTN, "Pop Modal", pal, move || {
                let _ = h_modal.dismiss_modal();
                bump(local_tick);
            }),
            dt_button(TEST_ID_CLEAR_LOG_BTN, "Clear Log", pal, move || {
                h_clear.clear_event_log();
                bump(local_tick);
            }),
        ],
    )
    .into_any_view()
}

fn current_route_section(
    snap: &RouterSnapshotData,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let mut rows: Vec<AnyView> = Vec::new();

    rows.push(dt_kv("Path", &snap.route.full_path, pal));
    if let Some(title) = &snap.route.title {
        rows.push(dt_kv("Title", title, pal));
    }
    rows.push(dt_kv("Variant", &snap.route.variant, pal));
    if let Some(pat) = &snap.route.pattern {
        rows.push(dt_kv("Pattern", pat, pal));
    }
    if let Some(tab) = &snap.tab_info {
        rows.push(dt_kv(
            "Active Tab",
            format!("{} ({}/{})", tab.active_id, tab.active_index + 1, tab.tab_count),
            pal,
        ));
    }

    let back_badge = if snap.can_go_back {
        dt_badge("Back: Yes", p.success, p.success_bg)
    } else {
        dt_badge("Back: No", p.text_muted, p.bg_elevated)
    };
    let fwd_badge = if snap.can_go_forward {
        dt_badge("Forward: Yes", p.success, p.success_bg)
    } else {
        dt_badge("Forward: No", p.text_muted, p.bg_elevated)
    };
    let depth_badge = dt_badge(format!("Depth: {}", snap.depth), p.tag, p.bg_elevated);
    let modal_badge = if snap.modals.is_empty() {
        dt_badge("Modals: 0", p.text_muted, p.bg_elevated)
    } else {
        dt_badge(format!("Modals: {}", snap.modals.len()), p.warn, p.warn_bg)
    };

    rows.push(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(6.0)
                    .padding_xy(4.0, 4.0),
            )
            .child(back_badge)
            .child(fwd_badge)
            .child(depth_badge)
            .child(modal_badge)
            .into_any_view(),
    );

    if !snap.route.path_params.is_empty() {
        rows.push(subsection_label("Path Params", pal));
        for (k, v) in &snap.route.path_params {
            rows.push(dt_kv(format!(":{k}"), v, pal));
        }
    }

    if !snap.route.query_params.is_empty() {
        rows.push(subsection_label("Query Params", pal));
        for (k, v) in &snap.route.query_params {
            rows.push(dt_kv(format!("?{k}"), v, pal));
        }
    }

    if let Some(frag) = &snap.route.fragment {
        rows.push(dt_kv("#fragment", frag, pal));
    }

    dt_section("Current Route", pal, rows).into_any_view()
}

fn history_stack_section<R: Routable>(
    snap: &RouterSnapshotData,
    handle: RouterDevToolsHandle<R>,
    local_tick: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let cursor = snap.cursor;
    let rows: Vec<AnyView> = snap
        .history
        .iter()
        .map(|entry| history_row(entry, cursor, handle.clone(), local_tick, pal))
        .collect();
    dt_section(format!("History Stack ({})", snap.history.len()), pal, rows).into_any_view()
}

fn history_row<R: Routable>(
    entry: &HistoryEntrySnapshot,
    cursor: usize,
    handle: RouterDevToolsHandle<R>,
    local_tick: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let idx = entry.index;
    let is_active = entry.active;
    let delta = idx as isize - cursor as isize;
    let role_badge = if is_active {
        dt_badge("CURRENT", p.accent_fg, p.accent)
    } else if idx < cursor {
        dt_badge("BACK", p.text_muted, p.bg_elevated)
    } else {
        dt_badge("FWD", p.tag, p.bg_elevated)
    };

    let subtitle = match &entry.title {
        Some(t) => format!("{} ({t})", entry.path),
        None => entry.path.clone(),
    };

    Node::new()
        .test_id(format!("nv-router-dt-history-{idx}"))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if is_active { p.accent } else { p.border })
                .bg(if is_active { p.bg_selected } else { p.bg_elevated })
                .cursor(if is_active {
                    CursorKind::Default
                } else {
                    CursorKind::Pointer
                })
        })
        .on_press(move |_| {
            if delta != 0 {
                let _ = handle.go(delta);
                bump(local_tick);
            }
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                )
                .child(role_badge)
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .text_color(p.text)
                                .font_size(11.0)
                                .font_weight(if is_active { 600 } else { 400 })
                        })
                        .child(Text(subtitle)),
                ),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text_muted).font_size(10.0)
                })
                .child(Text(format!("#{}", entry.entry_id))),
        )
        .into_any_view()
}

fn active_modals_section<R: Routable>(
    snap: &RouterSnapshotData,
    handle: RouterDevToolsHandle<R>,
    local_tick: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let rows = if snap.modals.is_empty() {
        vec![dt_empty("No active modals.", pal)]
    } else {
        let top_idx = snap.modals.len() - 1;
        snap.modals
            .iter()
            .rev()
            .map(|m| modal_row(m, m.index == top_idx, handle.clone(), local_tick, pal))
            .collect()
    };
    dt_section(format!("Active Modals ({})", snap.modals.len()), pal, rows).into_any_view()
}

fn modal_row<R: Routable>(
    modal: &ModalEntrySnapshot,
    is_top: bool,
    handle: RouterDevToolsHandle<R>,
    local_tick: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let label = match &modal.title {
        Some(t) => format!("{} ({t})", modal.path),
        None => modal.path.clone(),
    };
    let mut row = Node::new()
        .test_id(format!("nv-router-dt-modal-{}", modal.index))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if is_top { p.warn } else { p.border })
                .bg(p.bg_elevated)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                )
                .child(dt_badge(
                    if is_top { "TOP MODAL" } else { "MODAL" },
                    p.warn,
                    p.warn_bg,
                ))
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new().text_color(p.text).font_size(11.0)
                        })
                        .child(Text(label)),
                ),
        );

    if is_top {
        row = row.child(dt_button(TEST_ID_MODAL_DISMISS_BTN, "Dismiss", pal, move || {
            let _ = handle.dismiss_modal();
            bump(local_tick);
        }));
    }
    row.into_any_view()
}

fn event_log_section(
    snap: &RouterSnapshotData,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let rows = if snap.events.is_empty() {
        vec![dt_empty("No navigation events recorded yet.", pal)]
    } else {
        snap.events
            .iter()
            .rev()
            .take(50)
            .map(|ev| event_row(ev, pal))
            .collect()
    };
    dt_section(
        format!("Navigation & Guard Log ({})", snap.events.len()),
        pal,
        rows,
    )
    .into_any_view()
}

fn event_badge_colors(kind: RouterEventKind, p: DtPalette) -> (ColorRgba, ColorRgba) {
    match kind {
        RouterEventKind::Push | RouterEventKind::Forward => (p.accent_fg, p.accent),
        RouterEventKind::DeepLink | RouterEventKind::ModalPush => (p.success, p.success_bg),
        RouterEventKind::Replace => (p.tag, p.bg_elevated),
        RouterEventKind::Pop | RouterEventKind::Back | RouterEventKind::ModalPop => {
            (p.text_muted, p.bg_elevated)
        }
        RouterEventKind::GuardRedirect => (p.warn, p.warn_bg),
        RouterEventKind::GuardReject => (p.error, p.error_bg),
    }
}

fn event_row(
    ev: &RouterHistoryEvent,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let (fg, bg) = event_badge_colors(ev.kind, p);
    let route_line = if ev.detail.is_empty() {
        format!("{} -> {}", ev.from_path, ev.to_path)
    } else {
        format!("{} -> {} ({})", ev.from_path, ev.to_path, ev.detail)
    };
    Node::new()
        .test_id(format!("nv-router-dt-event-{}", ev.seq))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(6.0, 3.0)
                .border_radius(4.0)
                .bg(p.bg_elevated)
        })
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text_muted).font_size(10.0)
                })
                .child(Text(format!("#{}", ev.seq))),
        )
        .child(dt_badge(ev.kind.as_str(), fg, bg))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.text).font_size(11.0)
                })
                .child(Text(route_line)),
        )
        .into_any_view()
}

fn subsection_label(
    label: &'static str,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .padding_xy(4.0, 2.0)
                .text_color(p.text_muted)
                .font_size(10.0)
                .font_weight(600)
        })
        .child(Text(label))
        .into_any_view()
}

/// Builds the node-attached `Elements` inspector section for a selected router node.
pub(crate) fn node_inspector_section(
    meta: &RouterNodeMeta,
    snap: &RouterSnapshotData,
    ctx: PluginUiContext,
) -> AnyView {
    let pal = move || ctx.palette();
    let mut rows = vec![
        dt_kv("Role", meta.kind.as_str(), pal),
        dt_kv("Matched Route", &snap.route.full_path, pal),
        dt_kv("Stack Depth", snap.depth.to_string(), pal),
    ];
    if let Some(title) = &snap.route.title {
        rows.push(dt_kv("Route Title", title, pal));
    }
    if let Some(target) = &meta.target_path {
        rows.push(dt_kv("Target Path", target, pal));
    }
    if !snap.modals.is_empty() {
        rows.push(dt_kv("Modal Depth", snap.modals.len().to_string(), pal));
    }
    dt_section("Router", pal, rows).into_any_view()
}
