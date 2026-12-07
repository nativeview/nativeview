//! Live `nativeview-sync-view` multiplayer UI components for Aether Studio:
//! - [`OnlineRoster`]: reads ONLY `presence_meta_signal` (`online_count` / `peers_meta`) + `use_room_status`.
//! - [`LiveCollabBar`]: live collaborative title & shared notes bound to `use_synced_state`,
//!   `use_synced_list`, `use_synced_counter`, [`LiveSlot`], and [`LiveInputSlot`].
//! - [`RemoteCursorsOverlay`]: dedicated leaf component reading ONLY `presence_cursor_signal`
//!   (`use_presence_reader`), so 30 Hz remote cursor moves never mutate the main Studio shell.

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_sync::RoomStatus;
use nativeview_sync_view::{
    LiveInputSlot, LiveSlot, use_presence_reader, use_room_status, use_synced_counter,
    use_synced_list, use_synced_state,
};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Input,
};
use nativeview_view::{For, Prop, Show, View, component, view};

use crate::collab::{
    DEFAULT_WORKSPACE_TITLE, SHARED_NOTES_KEY, SYNC_EDITS_COUNTER_KEY, StudioPeerMeta,
    WORKSPACE_TITLE_KEY, peer_tone,
};
use crate::theme::badge_min_w;
use crate::ui::style::{
    badge_dims, data_attrs_effect, min_w_dims, row_between, row_center, text_style,
    use_studio_style,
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
/// **0 mutations on 30 Hz remote cursor moves**.
#[component]
pub(crate) fn OnlineRoster(compact: Prop<bool>) -> impl View {
    let compact = compact.into_copy();
    let status = use_room_status();
    let presence = use_presence_reader::<StudioPeerMeta>();

    let roster_attrs = data_attrs_effect(move || {
        let (_, status_slug, _) = status_display(status.get());
        let online_count = presence.online_count();
        [
            ("room-status", status_slug.to_owned()),
            ("online-count", online_count.to_string()),
        ]
    });

    view! {
        Node(
            test_id: "collab-online-roster",
            with: roster_attrs,
            style: row_center(4.0).flex_wrap(FlexWrap::Wrap).min_width_px(0.0),
        ) {
            Badge(
                test_id: "collab-room-status",
                label: move || status_display(status.get()).0,
                variant: move || status_display(status.get()).2,
                nv_style: move || {
                    let s = use_studio_style();
                    let status_text = status_display(status.get()).0;
                    s.compact_control(
                        badge_dims(badge_min_w(status_text) as f32, 20.0),
                        4,
                        s.m.pill_radius,
                        None,
                    )
                },
            )

            Badge(
                test_id: "collab-online-count",
                label: move || format!("{} online", presence.online_count()),
                variant: BadgeVariant::Neutral,
                nv_style: move || {
                    let s = use_studio_style();
                    let online_label = format!("{} online", presence.online_count());
                    s.compact_control(
                        badge_dims(badge_min_w(&online_label) as f32, 20.0),
                        4,
                        s.m.pill_radius,
                        None,
                    )
                },
            );

            {Show::new(
                move || !compact.get() && !presence.peers_meta().is_empty(),
                move || {
                    view! {
                        Node(
                            test_id: "collab-peer-roster",
                            style: row_center(3.0).flex_shrink(0.0),
                        ) {
                            {For::new(
                                move || {
                                    presence
                                        .peers_meta()
                                        .iter()
                                        .take(4)
                                        .map(|peer| {
                                            let raw_pid = peer.peer_id.0;
                                            let (name, color_idx) = match &peer.meta {
                                                Some(m) if !m.name.is_empty() => {
                                                    (m.name.clone(), m.color_idx)
                                                }
                                                _ => (format!("P{raw_pid}"), (raw_pid % 5) as u8),
                                            };
                                            let chip_label = if peer.is_self {
                                                format!("{name} (you)")
                                            } else {
                                                name
                                            };
                                            (raw_pid, chip_label, color_idx)
                                        })
                                        .collect::<Vec<_>>()
                                },
                                |(raw_pid, _, _)| *raw_pid,
                                |row| {
                                    let raw_pid = untrack(|| row.with(|(pid, _, _)| *pid));
                                    view! {
                                        Node(
                                            test_id: format!("collab-peer-{raw_pid}"),
                                            style: move || {
                                                let s = use_studio_style();
                                                row.with(|(_, chip_label, color_idx)| {
                                                    let tone = peer_tone(&s.t, *color_idx);
                                                    TypedStyle::new()
                                                        .min_width_px(badge_min_w(chip_label) as f32)
                                                        .height_px(20.0)
                                                        .flex_shrink(0.0)
                                                        .flex_row()
                                                        .align_items(FlexAlign::Center)
                                                        .justify_content(FlexJustify::Center)
                                                        .padding_xy(6.0, 0.0)
                                                        .bg(tone.solid)
                                                        .border(1.0, tone.border)
                                                        .radius(s.m.pill_radius as f32)
                                                })
                                            },
                                        ) {
                                            Text(
                                                move || row.with(|(_, label, _)| label.clone()),
                                                style: move || {
                                                    let s = use_studio_style();
                                                    let color_idx = row.with(|(_, _, idx)| *idx);
                                                    let tone = peer_tone(&s.t, color_idx);
                                                    text_style(tone.on_solid, 10.0)
                                                },
                                            )
                                        }
                                    }
                                },
                            )}

                            {Show::new(
                                move || presence.peers_meta().len() > 4,
                                move || {
                                    view! {
                                        Badge(
                                            label: move || {
                                                let extra = presence.peers_meta().len().saturating_sub(4);
                                                format!("+{extra}")
                                            },
                                            variant: BadgeVariant::Neutral,
                                            nv_style: move || {
                                                let s = use_studio_style();
                                                let extra = presence.peers_meta().len().saturating_sub(4);
                                                let more = format!("+{extra}");
                                                s.compact_control(
                                                    badge_dims(badge_min_w(&more) as f32, 20.0),
                                                    3,
                                                    s.m.pill_radius,
                                                    None,
                                                )
                                            },
                                        )
                                    }
                                },
                            )}
                        }
                    }
                },
            )}
        }
    }
}

/// Collaborative synced room headline & shared notes bar powered directly by `nativeview-sync-view`
/// (`use_synced_state`, `use_synced_list`, `use_synced_counter`, [`LiveSlot`], [`LiveInputSlot`]).
///
/// Subscribes ONLY to its own CRDT slots — never updates on Studio local drafts or 30 Hz cursors.
#[component]
pub(crate) fn LiveCollabBar(compact: Prop<bool>) -> impl View {
    let compact = compact.into_copy();
    let title = use_synced_state(WORKSPACE_TITLE_KEY, || DEFAULT_WORKSPACE_TITLE.to_owned());
    let notes = use_synced_list::<String>(SHARED_NOTES_KEY);
    let edits = use_synced_counter(SYNC_EDITS_COUNTER_KEY);

    let title_draft = LocalSignal::new(String::new());
    let note_draft = LocalSignal::new(String::new());

    let commit_title = move || {
        let next = title_draft.with_untracked(|d| d.trim().to_owned());
        if !next.is_empty() {
            title.set(next);
            edits.increment(1);
            title_draft.set(String::new());
        }
    };
    let commit_note = move || {
        let next = note_draft.with_untracked(|d| d.trim().to_owned());
        if !next.is_empty() {
            let _ = notes.push(next);
            edits.increment(1);
            note_draft.set(String::new());
        }
    };

    let output_slot = LiveSlot::new("studio-collab-output")
        .test_id("collab-live-output")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(4.0),
        )
        .child(view! {
            Node(style: row_between().flex_wrap(FlexWrap::Wrap).min_width_px(0.0).gap(6.0)) {
                Node(style: row_center(6.0).flex_1().min_width_px(0.0)) {
                    Badge(
                        label: "SYNC ROOM",
                        variant: BadgeVariant::Accent,
                        nv_style: move || {
                            let s = use_studio_style();
                            s.compact_control(
                                badge_dims(badge_min_w("SYNC ROOM") as f32, 18.0),
                                4,
                                s.m.pill_radius,
                                None,
                            )
                        },
                    )
                    Text(
                        move || (*title.get()).clone(),
                        test_id: "collab-title-value",
                        style: move || {
                            let s = use_studio_style();
                            text_style(s.t.text.primary, 11.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                        },
                    )
                }
                Badge(
                    test_id: "collab-edits-count",
                    label: move || format!("{} edits", edits.value()),
                    variant: BadgeVariant::Neutral,
                    nv_style: move || {
                        let s = use_studio_style();
                        let edits_label = format!("{} edits", edits.value());
                        s.compact_control(
                            badge_dims(badge_min_w(&edits_label) as f32, 18.0),
                            4,
                            s.m.pill_radius,
                            None,
                        )
                    },
                )
            }
        })
        .child(view! {
            Node(
                test_id: "collab-notes-list",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(4.0),
            ) {
                {Show::new(
                    move || notes.items().is_empty(),
                    || {
                        view! {
                            Text(
                                "Shared notes sync live across Browser WASM, Native QUIC, and 0-JS HTTP/2 DSD",
                                style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
                            )
                        }
                    },
                )
                .fallback(move || {
                    For::new(
                        move || {
                            notes
                                .items()
                                .iter()
                                .enumerate()
                                .map(|(idx, item)| (item.id, idx, item.value.clone()))
                                .collect::<Vec<_>>()
                        },
                        |(item_id, _, _)| *item_id,
                        move |row| {
                            let item_id = untrack(|| row.with(|(id, _, _)| *id));
                            view! {
                                Node(
                                    test_id: move || format!("collab-note-{}", row.with(|(_, idx, _)| *idx)),
                                    style: move || {
                                        let s = use_studio_style();
                                        TypedStyle::new()
                                            .flex_row()
                                            .align_items(FlexAlign::Center)
                                            .gap(4.0)
                                            .padding_xy(6.0, 2.0)
                                            .bg(s.t.surface.subtle)
                                            .border(1.0, s.t.border.default)
                                            .radius(s.m.pill_radius as f32)
                                    },
                                ) {
                                    Text(
                                        move || row.with(|(_, _, val)| val.clone()),
                                        style: move || text_style(use_studio_style().t.text.primary, 10.0),
                                    )
                                    Button(
                                        variant: ButtonVariant::Ghost,
                                        size: ButtonSize::Sm,
                                        test_id: move || {
                                            format!("collab-note-del-{}", row.with(|(_, idx, _)| *idx))
                                        },
                                        accessibility_label: "Remove shared note",
                                        nv_style: move || {
                                            let s = use_studio_style();
                                            s.compact_control(
                                                badge_dims(16.0, 16.0),
                                                0,
                                                s.m.pill_radius,
                                                None,
                                            )
                                        },
                                        on_press: move |()| {
                                            notes.remove(item_id);
                                            edits.increment(1);
                                        },
                                    ) {
                                        "x"
                                    }
                                }
                            }
                        },
                    )
                })}
            }
        });

    let input_row_style = move || {
        let base = row_center(4.0).min_width_px(0.0);
        if compact.get() {
            base.width_pct(100.0)
        } else {
            base.flex_1()
        }
    };

    let input_slot = LiveInputSlot::new("studio-collab-input")
        .test_id("collab-live-input")
        .style(move || {
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_direction(if compact.get() {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                })
                .gap(6.0)
        })
        .child(view! {
            Node(style: input_row_style) {
                Node(style: TypedStyle::new().flex_1().min_width_px(0.0)) {
                    Input(
                        test_id: "collab-title-input",
                        placeholder: "Update synced room title...",
                        value: move || title_draft.get(),
                        accessibility_label: "Synced room title input",
                        on_change: move |v: String| title_draft.set(v),
                        on_submit: move |_: String| commit_title(),
                    )
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "collab-title-save",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(
                            min_w_dims(badge_min_w("Set Title") as f32, 32.0),
                            6,
                            s.m.button_radius,
                            Some(true),
                        )
                    },
                    on_press: move |()| commit_title(),
                ) {
                    "Set Title"
                }
            }
        })
        .child(view! {
            Node(style: input_row_style) {
                Node(style: TypedStyle::new().flex_1().min_width_px(0.0)) {
                    Input(
                        test_id: "collab-note-input",
                        placeholder: "Add synced collaborative note...",
                        value: move || note_draft.get(),
                        accessibility_label: "Synced collaborative note input",
                        on_change: move |v: String| note_draft.set(v),
                        on_submit: move |_: String| commit_note(),
                    )
                }
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "collab-note-add",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(
                            min_w_dims(badge_min_w("+ Note") as f32, 32.0),
                            6,
                            s.m.button_radius,
                            None,
                        )
                    },
                    on_press: move |()| commit_note(),
                ) {
                    "+ Note"
                }
            }
        });

    view! {
        Card(
            variant: CardVariant::Outlined,
            test_id: "collab-live-bar",
            padding: 6.0,
            gap: 5.0,
            nv_style: move || {
                let s = use_studio_style();
                s.card_surface(6, 5, s.t.surface.base, s.m.button_radius)
            },
        ) {
            {output_slot}
            {input_slot}
        }
    }
}

/// Dedicated leaf overlay rendering remote collaborators' live multiplayer cursors.
///
/// Subscribes ONLY to `presence_cursor_signal` via [`use_presence_reader`], isolating 30 Hz cursor
/// updates completely from `StudioShell`, `WorkspaceHeader`, `OnlineRoster`, and all workspace views.
#[component]
pub(crate) fn RemoteCursorsOverlay() -> impl View {
    let presence = use_presence_reader::<StudioPeerMeta>();

    let overlay_style = TypedStyle::new()
        .position_fixed()
        .inset_left_px(0.0)
        .inset_top_px(0.0)
        .width_px(0.0)
        .height_px(0.0)
        .z_index(500)
        .pointer_events_none();

    view! {
        Node(test_id: "remote-cursors-overlay", style: overlay_style) {
            {For::new(
                move || {
                    presence
                        .others()
                        .iter()
                        .filter_map(|peer| {
                            let (cx, cy) = peer.cursor?;
                            let raw_pid = peer.peer_id.0;
                            let (label, color_idx) = match &peer.meta {
                                Some(m) if !m.name.is_empty() => (m.name.clone(), m.color_idx),
                                _ => (format!("Peer {raw_pid}"), (raw_pid % 5) as u8),
                            };
                            let x_clamped = if cx.is_finite() { cx.max(0.0) } else { 0.0 };
                            let y_clamped = if cy.is_finite() { cy.max(0.0) } else { 0.0 };
                            Some((raw_pid, label, color_idx, x_clamped, y_clamped))
                        })
                        .collect::<Vec<_>>()
                },
                |(raw_pid, _, _, _, _)| *raw_pid,
                |row| {
                    let raw_pid = untrack(|| row.with(|(pid, _, _, _, _)| *pid));
                    let cursor_attrs = data_attrs_effect(move || {
                        row.with(|(pid, label, _, x, y)| {
                            [
                                ("peer-id", pid.to_string()),
                                ("peer-name", label.clone()),
                                ("cursor-x", format!("{x:.1}")),
                                ("cursor-y", format!("{y:.1}")),
                            ]
                        })
                    });
                    // Anchor statically at (0, 0) and move via `translate(x, y)` so 30 Hz cursor
                    // updates stay on the inline compositor fast lane (0 new CSS rules per tick)
                    // and `pointer-events: none` ensures floating pills never steal clicks/hover.
                    let cursor_style = move || {
                        let s = use_studio_style();
                        row.with(|(_, _, color_idx, x, y)| {
                            let tone = peer_tone(&s.t, *color_idx);
                            TypedStyle::new()
                                .position_fixed()
                                .inset_left_px(0.0)
                                .inset_top_px(0.0)
                                .translate(*x, *y)
                                .z_index(501)
                                .pointer_events_none()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(3.0)
                                .padding_xy(6.0, 2.0)
                                .bg(tone.solid)
                                .border(1.0, tone.border)
                                .radius(s.m.pill_radius as f32)
                        })
                    };
                    view! {
                        Node(
                            test_id: format!("remote-cursor-{raw_pid}"),
                            with: cursor_attrs,
                            style: cursor_style,
                        ) {
                            Text(
                                move || row.with(|(_, label, _, _, _)| format!("> {label}")),
                                style: move || {
                                    let s = use_studio_style();
                                    let color_idx = row.with(|(_, _, idx, _, _)| *idx);
                                    let tone = peer_tone(&s.t, color_idx);
                                    text_style(tone.on_solid, 10.0)
                                },
                            )
                        }
                    }
                },
            )}
        }
    }
}
