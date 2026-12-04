//! Live `nativeview-sync-dioxus` multiplayer UI components for Aether Studio:
//! - [`OnlineRoster`]: reads ONLY `presence_meta_signal` (`online_count` / `peers_meta`) + `use_room_status`.
//! - [`LiveCollabBar`]: live collaborative title & shared notes bound to `use_synced_state`,
//!   `use_synced_list`, `use_synced_counter`, `<LiveSlot>`, and `<LiveInputSlot>`.
//! - [`RemoteCursorsOverlay`]: dedicated leaf component reading ONLY `presence_cursor_signal`
//!   (`use_presence_reader`), so 30 Hz remote cursor moves never re-render the main Studio shell.

use dioxus_signals::{ReadableExt, WritableExt};
use nativeview_dioxus::prelude::*;
use nativeview_sync::RoomStatus;
use nativeview_sync_dioxus::{
    LiveInputSlot, LiveSlot, use_presence_reader, use_room_status, use_synced_counter,
    use_synced_list, use_synced_state,
};
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Input};

use crate::collab::{
    DEFAULT_WORKSPACE_TITLE, SHARED_NOTES_KEY, SYNC_EDITS_COUNTER_KEY, StudioPeerMeta,
    WORKSPACE_TITLE_KEY, peer_tone,
};
use crate::theme::badge_min_w;
use crate::ui::style::{
    badge_dims, data_attrs, min_w_dims, row_between, row_center, text_style, use_studio_style,
};

fn status_display(status: RoomStatus) -> (&'static str, &'static str, BadgeVariant) {
    match status {
        RoomStatus::Connected => ("Live", "connected", BadgeVariant::Success),
        RoomStatus::Syncing => ("Syncing", "syncing", BadgeVariant::Accent),
        RoomStatus::Connecting => ("Connecting", "connecting", BadgeVariant::Warning),
        RoomStatus::Offline => ("Offline", "offline", BadgeVariant::Danger),
    }
}

/// Live online peer roster & room status pill rendered in `WorkspaceHeader`.
///
/// Subscribes ONLY to `presence_meta_signal` (`online_count` + `peers_meta`) and `status_signal` —
/// **0 re-renders on 30 Hz remote cursor moves**.
#[component]
pub(crate) fn OnlineRoster(compact: bool) -> Element {
    nativeview_dioxus::render_probe::record_render("OnlineRoster");
    let s = use_studio_style();
    let status = use_room_status();
    let presence = use_presence_reader::<StudioPeerMeta>();
    let online_count = presence.online_count();
    let peers_meta = presence.peers_meta();

    let (status_text, status_slug, status_variant) = status_display(status);
    let online_label = format!("{online_count} online");
    let visible_limit = if compact { 0 } else { 4 };
    let extra_peers = peers_meta.len().saturating_sub(visible_limit);

    rsx! {
        view {
            test_id: "collab-online-roster",
            nv_table: data_attrs([
                ("room-status", status_slug.to_owned()),
                ("online-count", online_count.to_string()),
            ]),
            nv_style: row_center(4.0).flex_wrap(FlexWrap::Wrap).min_width_px(0.0),

            Badge {
                test_id: Some("collab-room-status".into()),
                label: status_text.to_owned(),
                variant: status_variant,
                nv_style: Some(s.compact_control(
                    badge_dims(badge_min_w(status_text) as f32, 20.0),
                    4,
                    s.m.pill_radius,
                    None,
                )),
            }

            Badge {
                test_id: Some("collab-online-count".into()),
                label: online_label.clone(),
                variant: BadgeVariant::Neutral,
                nv_style: Some(s.compact_control(
                    badge_dims(badge_min_w(&online_label) as f32, 20.0),
                    4,
                    s.m.pill_radius,
                    None,
                )),
            }

            if !compact && !peers_meta.is_empty() {
                view {
                    test_id: "collab-peer-roster",
                    nv_style: row_center(3.0).flex_shrink(0.0),
                    for peer in peers_meta.iter().take(visible_limit) {
                        {
                            let raw_pid = peer.peer_id.0;
                            let (name, color_idx) = match &peer.meta {
                                Some(m) if !m.name.is_empty() => (m.name.clone(), m.color_idx),
                                _ => (format!("P{raw_pid}"), (raw_pid % 5) as u8),
                            };
                            let chip_label = if peer.is_self {
                                format!("{name} (you)")
                            } else {
                                name
                            };
                            let tone = peer_tone(&s.t, color_idx);
                            let chip_style = TypedStyle::new()
                                .min_width_px(badge_min_w(&chip_label) as f32)
                                .height_px(20.0)
                                .flex_shrink(0.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .padding_xy(6.0, 0.0)
                                .bg(tone.solid)
                                .border(1.0, tone.border)
                                .radius(s.m.pill_radius as f32);
                            rsx! {
                                view {
                                    key: "roster-peer-{raw_pid}",
                                    test_id: "collab-peer-{raw_pid}",
                                    nv_style: chip_style,
                                    text {
                                        nv_style: text_style(tone.on_solid, 10.0),
                                        "{chip_label}"
                                    }
                                }
                            }
                        }
                    }
                    if extra_peers > 0 {
                        {
                            let more = format!("+{extra_peers}");
                            rsx! {
                                Badge {
                                    label: more.clone(),
                                    variant: BadgeVariant::Neutral,
                                    nv_style: Some(s.compact_control(
                                        badge_dims(badge_min_w(&more) as f32, 20.0),
                                        3,
                                        s.m.pill_radius,
                                        None,
                                    )),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Collaborative synced room headline & shared notes bar powered directly by `nativeview-sync-dioxus`
/// (`use_synced_state`, `use_synced_list`, `use_synced_counter`, `<LiveSlot>`, `<LiveInputSlot>`).
///
/// Subscribes ONLY to its own CRDT slots — never re-renders on Studio local drafts or 30 Hz cursors.
#[component]
pub(crate) fn LiveCollabBar(compact: bool) -> Element {
    nativeview_dioxus::render_probe::record_render("LiveCollabBar");
    let s = use_studio_style();
    let title = use_synced_state(WORKSPACE_TITLE_KEY, || DEFAULT_WORKSPACE_TITLE.to_owned());
    let notes = use_synced_list::<String>(SHARED_NOTES_KEY);
    let edits = use_synced_counter(SYNC_EDITS_COUNTER_KEY);

    let mut title_draft = use_signal(String::new);
    let mut note_draft = use_signal(String::new);

    let current_title = title.get();
    let note_items = notes.items();
    let edit_count = edits.value();
    let edits_label = format!("{edit_count} edits");
    let card_style = s.card_surface(6, 5, s.t.surface.base, s.m.button_radius);
    let inputs_dir = if compact {
        FlexDirection::Column
    } else {
        FlexDirection::Row
    };

    let commit_title = move || {
        let mut draft = title_draft;
        let next = draft.read().trim().to_owned();
        if !next.is_empty() {
            title.set(next);
            edits.increment(1);
            draft.set(String::new());
        }
    };
    let commit_note = move || {
        let mut draft = note_draft;
        let next = draft.read().trim().to_owned();
        if !next.is_empty() {
            let _ = notes.push(next);
            edits.increment(1);
            draft.set(String::new());
        }
    };

    let title_input_val = title_draft.read().clone();
    let note_input_val = note_draft.read().clone();
    let save_btn_style = s.compact_control(
        min_w_dims(badge_min_w("Set Title") as f32, 32.0),
        6,
        s.m.button_radius,
        Some(true),
    );
    let add_btn_style = s.compact_control(
        min_w_dims(badge_min_w("+ Note") as f32, 32.0),
        6,
        s.m.button_radius,
        None,
    );

    rsx! {
        Card {
            variant: CardVariant::Outlined,
            test_id: Some("collab-live-bar".into()),
            padding: Some(6.0),
            gap: Some(5.0),
            nv_style: Some(card_style),

            LiveSlot {
                id: "studio-collab-output".to_owned(),
                test_id: Some("collab-live-output".into()),
                nv_style: Some(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .gap(4.0),
                ),

                view {
                    nv_style: row_between().flex_wrap(FlexWrap::Wrap).min_width_px(0.0).gap(6.0),
                    view {
                        nv_style: row_center(6.0).flex_1().min_width_px(0.0),
                        Badge {
                            label: "SYNC ROOM".to_owned(),
                            variant: BadgeVariant::Accent,
                            nv_style: Some(s.compact_control(
                                badge_dims(badge_min_w("SYNC ROOM") as f32, 18.0),
                                4,
                                s.m.pill_radius,
                                None,
                            )),
                        }
                        text {
                            test_id: "collab-title-value",
                            nv_style: text_style(s.t.text.primary, 11.0).flex_shrink(1.0).min_width_px(0.0),
                            "{current_title}"
                        }
                    }
                    Badge {
                        test_id: Some("collab-edits-count".into()),
                        label: edits_label.clone(),
                        variant: BadgeVariant::Neutral,
                        nv_style: Some(s.compact_control(
                            badge_dims(badge_min_w(&edits_label) as f32, 18.0),
                            4,
                            s.m.pill_radius,
                            None,
                        )),
                    }
                }

                view {
                    test_id: "collab-notes-list",
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                    if note_items.is_empty() {
                        text {
                            nv_style: text_style(s.t.text.tertiary, 10.0),
                            "Shared notes sync live across Browser WASM, Native QUIC, and 0-JS HTTP/2 DSD"
                        }
                    } else {
                        for (idx, item) in note_items.iter().enumerate() {
                            {
                                let item_id = item.id;
                                let item_text = item.value.clone();
                                let chip_style = TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(4.0)
                                    .padding_xy(6.0, 2.0)
                                    .bg(s.t.surface.subtle)
                                    .border(1.0, s.t.border.default)
                                    .radius(s.m.pill_radius as f32);
                                rsx! {
                                    view {
                                        key: "collab-note-{item_id:?}",
                                        test_id: "collab-note-{idx}",
                                        nv_style: chip_style,
                                        text {
                                            nv_style: text_style(s.t.text.primary, 10.0),
                                            "{item_text}"
                                        }
                                        Button {
                                            variant: ButtonVariant::Ghost,
                                            size: ButtonSize::Sm,
                                            test_id: Some(format!("collab-note-del-{idx}")),
                                            accessibility_label: Some("Remove shared note".into()),
                                            nv_style: Some(s.compact_control(
                                                badge_dims(16.0, 16.0),
                                                0,
                                                s.m.pill_radius,
                                                None,
                                            )),
                                            on_press: move |_| {
                                                notes.remove(item_id);
                                                edits.increment(1);
                                            },
                                            "x"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            LiveInputSlot {
                id: "studio-collab-input".to_owned(),
                test_id: Some("collab-live-input".into()),
                nv_style: Some(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_direction(inputs_dir)
                        .gap(6.0),
                ),

                view {
                    nv_style: row_center(4.0).flex_1().min_width_px(0.0),
                    view {
                        nv_style: TypedStyle::new().flex_1().min_width_px(0.0),
                        Input {
                            test_id: Some("collab-title-input".into()),
                            placeholder: Some("Update synced room title...".into()),
                            value: title_input_val,
                            accessibility_label: Some("Synced room title input".into()),
                            on_change: move |v: String| title_draft.set(v),
                            on_submit: move |_| commit_title(),
                        }
                    }
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: Some("collab-title-save".into()),
                        nv_style: Some(save_btn_style),
                        on_press: move |_| commit_title(),
                        "Set Title"
                    }
                }

                view {
                    nv_style: row_center(4.0).flex_1().min_width_px(0.0),
                    view {
                        nv_style: TypedStyle::new().flex_1().min_width_px(0.0),
                        Input {
                            test_id: Some("collab-note-input".into()),
                            placeholder: Some("Add synced collaborative note...".into()),
                            value: note_input_val,
                            accessibility_label: Some("Synced collaborative note input".into()),
                            on_change: move |v: String| note_draft.set(v),
                            on_submit: move |_| commit_note(),
                        }
                    }
                    Button {
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        test_id: Some("collab-note-add".into()),
                        nv_style: Some(add_btn_style),
                        on_press: move |_| commit_note(),
                        "+ Note"
                    }
                }
            }
        }
    }
}

/// Dedicated leaf overlay rendering remote collaborators' live multiplayer cursors.
///
/// Subscribes ONLY to `presence_cursor_signal` via [`use_presence_reader`], isolating 30 Hz cursor
/// updates completely from `StudioShell`, `WorkspaceHeader`, `OnlineRoster`, and all workspace views.
#[component]
pub(crate) fn RemoteCursorsOverlay() -> Element {
    nativeview_dioxus::render_probe::record_render("RemoteCursorsOverlay");
    let s = use_studio_style();
    let presence = use_presence_reader::<StudioPeerMeta>();
    let others = presence.others();

    let overlay_style = TypedStyle::new()
        .position_fixed()
        .inset_left_px(0.0)
        .inset_top_px(0.0)
        .width_px(0.0)
        .height_px(0.0)
        .z_index(500)
        .pointer_events_none();

    rsx! {
        view {
            test_id: "remote-cursors-overlay",
            nv_style: overlay_style,
            for peer in others.iter() {
                if let Some((cx, cy)) = peer.cursor {
                    {
                        let raw_pid = peer.peer_id.0;
                        let (label, color_idx) = match &peer.meta {
                            Some(m) if !m.name.is_empty() => (m.name.clone(), m.color_idx),
                            _ => (format!("Peer {raw_pid}"), (raw_pid % 5) as u8),
                        };
                        let tone = peer_tone(&s.t, color_idx);
                        let x_clamped = if cx.is_finite() { cx.max(0.0) } else { 0.0 };
                        let y_clamped = if cy.is_finite() { cy.max(0.0) } else { 0.0 };
                        // Anchor statically at (0, 0) and move via `translate(x, y)` so 30 Hz cursor
                        // updates stay on the inline compositor fast lane (0 new CSS rules per tick)
                        // and `pointer-events: none` ensures floating pills never steal clicks/hover.
                        let cursor_box_style = TypedStyle::new()
                            .position_fixed()
                            .inset_left_px(0.0)
                            .inset_top_px(0.0)
                            .translate(x_clamped, y_clamped)
                            .z_index(501)
                            .pointer_events_none()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(3.0)
                            .padding_xy(6.0, 2.0)
                            .bg(tone.solid)
                            .border(1.0, tone.border)
                            .radius(s.m.pill_radius as f32);
                        let attrs = data_attrs([
                            ("peer-id", raw_pid.to_string()),
                            ("peer-name", label.clone()),
                            ("cursor-x", format!("{:.1}", x_clamped)),
                            ("cursor-y", format!("{:.1}", y_clamped)),
                        ]);
                        rsx! {
                            view {
                                key: "remote-cursor-{raw_pid}",
                                test_id: "remote-cursor-{raw_pid}",
                                nv_table: attrs,
                                nv_style: cursor_box_style,
                                text {
                                    nv_style: text_style(tone.on_solid, 10.0),
                                    "> {label}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
