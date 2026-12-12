//! NativeView `view!` tab implementation for [`super::sync_devtools_plugin`].

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
    DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::inspect::{
    CrdtEntrySnapshot, PeerSnapshot, RejectionSnapshot, SyncDevToolsLog, SyncDevToolsTarget,
    SyncLogEntry, SyncLogKind, SyncSnapshot,
};

#[derive(Clone, PartialEq, Eq)]
struct SyncUiFrame {
    kind_filter: Option<&'static str>,
    status_note: Option<String>,
    snapshot: SyncSnapshot,
}

pub(crate) fn build_sync_view(
    target: SyncDevToolsTarget,
    log: SyncDevToolsLog,
    ctx: PluginUiContext,
) -> AnyView {
    let pal = move || ctx.palette();
    let rev = LocalSignal::new(0u64);
    let kind_filter: LocalSignal<Option<&'static str>> = LocalSignal::new(None);
    let status_note: LocalSignal<Option<String>> = LocalSignal::new(None);

    let bump = move || {
        let next = untrack(|| rev.get()).wrapping_add(1);
        rev.set(next);
    };

    let t_flush = target.clone();
    let l_flush = log.clone();
    let t_clear = target.clone();
    let l_clear = log.clone();
    let toolbar = dt_toolbar(
        pal,
        vec![
            dt_button("nv-dt-sync-refresh", "Refresh", pal, move || {
                status_note.set(None);
                bump();
            }),
            dt_button("nv-dt-sync-flush", "Flush / Resync", pal, move || {
                let msg = t_flush.flush_or_resync(&l_flush);
                status_note.set(Some(msg));
                bump();
            }),
            dt_button("nv-dt-sync-clear-log", "Clear Log", pal, move || {
                let (logs, rejs) = t_clear.clear_logs(&l_clear);
                status_note.set(Some(format!("Cleared {logs} log entries, {rejs} rejections")));
                bump();
            }),
        ],
    )
    .into_any_view();

    let t_snap = target;
    let l_snap = log;
    let body = Match::new(
        move || {
            let _ = ctx.refresh_tick.get();
            let _ = rev.get();
            let kf = kind_filter.get();
            let note = status_note.get();
            let snapshot = t_snap.capture_snapshot(&l_snap);
            SyncUiFrame {
                kind_filter: kf,
                status_note: note,
                snapshot,
            }
        },
        move |frame: &SyncUiFrame| render_sync_body(frame.clone(), kind_filter, pal),
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
}

fn render_sync_body(
    frame: SyncUiFrame,
    kind_filter: LocalSignal<Option<&'static str>>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let snap = &frame.snapshot;

    let (status_fg, status_bg) = match snap.status {
        "Connected" => (p.success, p.success_bg),
        "Connecting" | "Syncing" => (p.warn, p.warn_bg),
        _ => (p.error, p.error_bg),
    };

    let status_badges = Node::new()
        .test_id("nv-dt-sync-badges")
        .style(
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(snap.status, status_fg, status_bg))
        .child(dt_badge(snap.authority_mode, p.tag, p.bg_elevated))
        .child(dt_badge(
            format!("Peers: {}", snap.peers.len()),
            p.success,
            p.success_bg,
        ))
        .child(dt_badge(
            format!("Dirty: {}", snap.dirty_slots),
            if snap.dirty_slots > 0 { p.warn } else { p.text_muted },
            if snap.dirty_slots > 0 { p.warn_bg } else { p.bg_elevated },
        ))
        .child(dt_badge(
            format!("Outbox: {}", snap.pending_outbox),
            if snap.pending_outbox > 0 { p.warn } else { p.text_muted },
            if snap.pending_outbox > 0 { p.warn_bg } else { p.bg_elevated },
        ))
        .into_any_view();

    let status_card = dt_section(
        "Room Status",
        pal,
        vec![
            status_badges,
            dt_kv("Room ID", snap.room_id.clone(), pal),
            dt_kv("Local Peer", format!("peer:{}", snap.local_peer_id), pal),
            dt_kv("Epoch", snap.room_epoch.to_string(), pal),
            dt_kv(
                "Pending Acks / Outbox",
                format!("{} acks / {} queued", snap.pending_acks, snap.pending_outbox),
                pal,
            ),
        ],
    )
    .into_any_view();

    let mut children: Vec<AnyView> = vec![status_card];

    if let Some(note) = &frame.status_note {
        let note_text = note.clone();
        children.push(
            Node::new()
                .test_id("nv-dt-sync-status")
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new()
                        .padding_xy(8.0, 4.0)
                        .border_radius(4.0)
                        .bg(pal_now.bg_elevated)
                        .text_color(pal_now.text_muted)
                        .font_size(10.5)
                })
                .child(Text(note_text))
                .into_any_view(),
        );
    }

    // Active Peers & Presence section
    let peer_rows: Vec<AnyView> = if snap.peers.is_empty() {
        vec![dt_empty("No active peers in presence table.", pal)]
    } else {
        snap.peers
            .iter()
            .enumerate()
            .map(|(idx, peer)| render_peer_row(idx, peer, pal))
            .collect()
    };
    children.push(
        dt_section(
            format!("Active Peers & Presence ({})", snap.peers.len()),
            pal,
            peer_rows,
        )
        .into_any_view(),
    );

    // CRDT kind filter bar + Document entries section
    let filter_bar = dt_toolbar(
        pal,
        vec![
            dt_chip(
                "nv-dt-sync-kind-all",
                "All",
                move || kind_filter.get().is_none(),
                pal,
                move || kind_filter.set(None),
            ),
            dt_chip(
                "nv-dt-sync-kind-lww",
                "LWW",
                move || kind_filter.get() == Some("lww"),
                pal,
                move || kind_filter.set(Some("lww")),
            ),
            dt_chip(
                "nv-dt-sync-kind-rga",
                "RGA List",
                move || kind_filter.get() == Some("rga_list"),
                pal,
                move || kind_filter.set(Some("rga_list")),
            ),
            dt_chip(
                "nv-dt-sync-kind-orset",
                "OR-Set",
                move || kind_filter.get() == Some("or_set"),
                pal,
                move || kind_filter.set(Some("or_set")),
            ),
            dt_chip(
                "nv-dt-sync-kind-pn",
                "PN-Counter",
                move || kind_filter.get() == Some("pn_counter"),
                pal,
                move || kind_filter.set(Some("pn_counter")),
            ),
            dt_chip(
                "nv-dt-sync-kind-g",
                "G-Counter",
                move || kind_filter.get() == Some("g_counter"),
                pal,
                move || kind_filter.set(Some("g_counter")),
            ),
        ],
    )
    .into_any_view();
    children.push(filter_bar);

    let filtered_entries: Vec<&CrdtEntrySnapshot> = snap
        .entries
        .iter()
        .filter(|e| frame.kind_filter.is_none_or(|k| e.kind == k))
        .collect();
    let entry_rows: Vec<AnyView> = if filtered_entries.is_empty() {
        vec![dt_empty("No CRDT entries match the active filter.", pal)]
    } else {
        filtered_entries
            .iter()
            .enumerate()
            .map(|(idx, entry)| render_entry_row(idx, entry, pal))
            .collect()
    };
    children.push(
        dt_section(
            format!("CRDT Document ({})", filtered_entries.len()),
            pal,
            entry_rows,
        )
        .into_any_view(),
    );

    // Op & Conflict log section
    let total_log_items = snap.rejections.len() + snap.log.len();
    let mut log_rows: Vec<AnyView> = Vec::new();
    for (idx, rej) in snap.rejections.iter().enumerate() {
        log_rows.push(render_rejection_row(idx, rej, pal));
    }
    for (idx, item) in snap.log.iter().take(64).enumerate() {
        log_rows.push(render_log_row(idx, item, pal));
    }
    if log_rows.is_empty() {
        log_rows.push(dt_empty("No recorded sync operations or conflicts.", pal));
    }
    children.push(
        dt_section(
            format!("Op & Conflict Log ({total_log_items})"),
            pal,
            log_rows,
        )
        .into_any_view(),
    );

    let mut container = Node::new().style(TypedStyle::new().flex_col().gap(8.0));
    for child in children {
        container = container.child(child);
    }
    container.into_any_view()
}

fn render_peer_row(
    idx: usize,
    peer: &PeerSnapshot,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let cursor_text = match peer.cursor_coords() {
        Some((x, y)) => format!("cursor ({x:.1}, {y:.1})"),
        None => "no cursor".to_owned(),
    };
    let meta_text = format!("meta ({} B): {}", peer.meta_bytes, peer.meta_preview);

    let mut header = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(format!("peer:{}", peer.peer_id), p.tag, p.bg_elevated));
    if peer.is_self {
        header = header.child(dt_badge("self", p.success, p.success_bg));
    }
    header = header.child(dt_badge(cursor_text, p.text_muted, p.bg_elevated));

    Node::new()
        .test_id(format!("nv-dt-sync-peer-{idx}"))
        .style(move || {
            let pal_now = pal();
            TypedStyle::new()
                .flex_col()
                .gap(2.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(pal_now.border)
                .bg(pal_now.bg)
        })
        .child(header)
        .child(
            Node::new()
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new()
                        .text_color(pal_now.text_muted)
                        .font_size(10.5)
                })
                .child(Text(meta_text)),
        )
        .into_any_view()
}

fn render_entry_row(
    idx: usize,
    entry: &CrdtEntrySnapshot,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let mut header = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                )
                .child(dt_badge(entry.kind, p.tag, p.bg_elevated))
                .child(
                    Node::new()
                        .style(move || {
                            let pal_now = pal();
                            TypedStyle::new()
                                .text_color(pal_now.text)
                                .font_size(11.0)
                                .font_weight(600)
                        })
                        .child(Text(entry.label.clone())),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                )
                .child(dt_badge(
                    format!("v{}", entry.data_version),
                    p.text_muted,
                    p.bg_elevated,
                )),
        );
    if entry.dirty {
        header = header.child(dt_badge("dirty", p.warn, p.warn_bg));
    }

    Node::new()
        .test_id(format!("nv-dt-sync-entry-{idx}"))
        .style(move || {
            let pal_now = pal();
            TypedStyle::new()
                .flex_col()
                .gap(2.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(pal_now.border)
                .bg(pal_now.bg)
        })
        .child(header)
        .child(
            Node::new()
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new()
                        .text_color(pal_now.text_muted)
                        .font_size(10.5)
                })
                .child(Text(entry.value_summary.clone())),
        )
        .into_any_view()
}

fn render_rejection_row(
    idx: usize,
    rej: &RejectionSnapshot,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let msg = format!(
        "op {}:{} [{}] {}",
        rej.op_peer, rej.op_seq, rej.reason, rej.detail
    );
    Node::new()
        .test_id(format!("nv-dt-sync-reject-{idx}"))
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(4.0, 2.0),
        )
        .child(dt_badge("Reject", p.error, p.error_bg))
        .child(
            Node::new()
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new().text_color(pal_now.error).font_size(10.5)
                })
                .child(Text(msg)),
        )
        .into_any_view()
}

fn render_log_row(
    idx: usize,
    item: &SyncLogEntry,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let (fg, bg) = match item.kind {
        SyncLogKind::Op => (p.tag, p.bg_elevated),
        SyncLogKind::Conflict => (p.error, p.error_bg),
        SyncLogKind::Flush => (p.success, p.success_bg),
        SyncLogKind::Lifecycle => (p.warn, p.warn_bg),
    };
    let text = if item.detail.is_empty() {
        format!("#{} {}", item.seq, item.summary)
    } else {
        format!("#{} {} — {}", item.seq, item.summary, item.detail)
    };
    Node::new()
        .test_id(format!("nv-dt-sync-log-{idx}"))
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(4.0, 2.0),
        )
        .child(dt_badge(item.kind.as_str(), fg, bg))
        .child(
            Node::new()
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new().text_color(pal_now.text).font_size(10.5)
                })
                .child(Text(text)),
        )
        .into_any_view()
}
