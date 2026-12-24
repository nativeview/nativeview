//! Live `nativeview-sync-view` multiplayer UI components for Aether Studio:
//! - [`OnlineRoster`]: reads ONLY `presence_meta_signal` (`online_count` / `peers_meta`) + `use_room_status`.
//! - [`LiveCollabBar`]: live collaborative title & shared notes bound to `use_synced_state`,
//!   `use_synced_list`, `use_synced_counter`, [`LiveSlot`], and [`LiveInputSlot`].
//! - [`RemoteCursorsOverlay`]: dedicated leaf component reading ONLY `presence_cursor_signal`
//!   (`use_presence_reader`), so 30 Hz remote cursor moves never mutate the main Studio shell.

use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::{cn, tw, TypedStyle};
use nativeview_sync::RoomStatus;
use nativeview_sync_view::{
    LiveInputSlot, LiveSlot, use_presence_reader, use_room_status, use_synced_counter,
    use_synced_list, use_synced_state,
};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Input,
};
use nativeview_view::{For, Prop, Show, View, component, view};

use crate::collab::{
    DEFAULT_WORKSPACE_TITLE, SHARED_NOTES_KEY, SYNC_EDITS_COUNTER_KEY, StudioPeerMeta,
    WORKSPACE_TITLE_KEY, peer_tone,
};
use crate::theme::badge_min_w;
use crate::ui::style::{data_attrs_effect, studio_control_class, use_studio_style};

fn status_display(status: RoomStatus) -> (&'static str, &'static str, BadgeVariant) {
    match status {
        RoomStatus::Connected => ("Live", "connected", BadgeVariant::Success),
        RoomStatus::Syncing => ("Syncing", "syncing", BadgeVariant::Accent),
        RoomStatus::Connecting => ("Connecting", "connecting", BadgeVariant::Warning),
        RoomStatus::Offline => ("Offline", "offline", BadgeVariant::Danger),
        RoomStatus::Refused => ("Refused", "refused", BadgeVariant::Danger),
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
            class: "flex-row items-center gap-1 flex-wrap min-w-0",
        ) {
            Badge(
                test_id: "collab-room-status",
                label: move || status_display(status.get()).0,
                variant: move || status_display(status.get()).2,
                class: "min-h-5 shrink-0 px-1 py-0 rounded-full",
                nv_style: move || {
                    TypedStyle::new().min_width_px(badge_min_w(status_display(status.get()).0) as f32)
                },
            )

            Badge(
                test_id: "collab-online-count",
                label: move || format!("{} online", presence.online_count()),
                variant: BadgeVariant::Neutral,
                class: "min-h-5 shrink-0 px-1 py-0 rounded-full",
                nv_style: move || {
                    let online_label = format!("{} online", presence.online_count());
                    TypedStyle::new().min_width_px(badge_min_w(&online_label) as f32)
                },
            );

            {Show::new(
                move || !compact.get() && !presence.peers_meta().is_empty(),
                move || {
                    view! {
                        Node(
                            test_id: "collab-peer-roster",
                            class: "flex-row items-center gap-[3px] shrink-0",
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
                                            class: "h-5 shrink-0 flex-row items-center justify-center px-1.5 rounded-full",
                                            style: move || {
                                                let s = use_studio_style();
                                                row.with(|(_, chip_label, color_idx)| {
                                                    let tone = peer_tone(&s.t, *color_idx);
                                                    TypedStyle::new()
                                                        .min_width_px(badge_min_w(chip_label) as f32)
                                                        .bg(tone.solid)
                                                        .border(1.0, tone.border)
                                                })
                                            },
                                        ) {
                                            Text(
                                                move || row.with(|(_, label, _)| label.clone()),
                                                class: "text-[10px]",
                                                style: move || {
                                                    let s = use_studio_style();
                                                    let color_idx = row.with(|(_, _, idx)| *idx);
                                                    let tone = peer_tone(&s.t, color_idx);
                                                    TypedStyle::new().color(tone.on_solid)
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
                                            class: "min-h-5 shrink-0 px-[3px] py-0 rounded-full",
                                            nv_style: move || {
                                                let extra = presence.peers_meta().len().saturating_sub(4);
                                                let more = format!("+{extra}");
                                                TypedStyle::new().min_width_px(badge_min_w(&more) as f32)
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
            Node(class: "w-full shrink-0 flex-row flex-wrap justify-between items-center min-w-0 gap-1.5") {
                Node(class: "flex-row items-center gap-1.5 flex-1 min-w-0") {
                    Badge(
                        label: "SYNC ROOM",
                        variant: BadgeVariant::Accent,
                        class: "min-h-[18px] shrink-0 px-1 py-0 rounded-full",
                        nv_style: TypedStyle::new().min_width_px(badge_min_w("SYNC ROOM") as f32),
                    )
                    Text(
                        move || (*title.get()).clone(),
                        test_id: "collab-title-value",
                        class: "text-[11px] text-foreground shrink min-w-0",
                    )
                }
                Badge(
                    test_id: "collab-edits-count",
                    label: move || format!("{} edits", edits.value()),
                    variant: BadgeVariant::Neutral,
                    class: "min-h-[18px] shrink-0 px-1 rounded-full",
                    nv_style: move || {
                        let edits_label = format!("{} edits", edits.value());
                        TypedStyle::new().min_width_px(badge_min_w(&edits_label) as f32)
                    },
                )
            }
        })
        .child(view! {
            Node(
                test_id: "collab-notes-list",
                class: "w-full flex-row flex-wrap items-center gap-1",
            ) {
                {Show::new(
                    move || notes.items().is_empty(),
                    || {
                        view! {
                            Text(
                                "Shared notes sync live across Browser WASM, Native QUIC, and 0-JS HTTP/2 DSD",
                                class: "text-[10px] text-muted-foreground",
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
                                    class: "flex-row items-center gap-1 px-1.5 py-0.5 bg-subtle border border-border rounded-full",
                                ) {
                                    Text(
                                        move || row.with(|(_, _, val)| val.clone()),
                                        class: "text-[10px] text-foreground",
                                    )
                                    Button(
                                        variant: ButtonVariant::Ghost,
                                        size: ButtonSize::Sm,
                                        test_id: move || {
                                            format!("collab-note-del-{}", row.with(|(_, idx, _)| *idx))
                                        },
                                        accessibility_label: "Remove shared note",
                                        class: "min-w-4 min-h-4 shrink-0 px-0 rounded-full",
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

    let input_row_class = move || {
        cn((
            tw!("flex-row items-center gap-1 min-w-0"),
            if compact.get() {
                tw!("w-full")
            } else {
                tw!("flex-1")
            },
        ))
    };

    let input_slot = LiveInputSlot::new("studio-collab-input")
        .test_id("collab-live-input")
        .style(move || {
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_direction(if compact.get() {
                    nativeview_abi::FlexDirection::Column
                } else {
                    nativeview_abi::FlexDirection::Row
                })
                .gap(6.0)
        })
        .child(view! {
            Node(class: input_row_class) {
                Node(class: "flex-1 min-w-0") {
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
                    class: cn((tw!("min-h-8 shrink-0 px-1.5"), studio_control_class(true, false))),
                    nv_style: move || {
                        let mut st = TypedStyle::new().min_width_px(badge_min_w("Set Title") as f32);
                        st.merge(&use_studio_style().xray_control());
                        st
                    },
                    on_press: move |()| commit_title(),
                ) {
                    "Set Title"
                }
            }
        })
        .child(view! {
            Node(class: input_row_class) {
                Node(class: "flex-1 min-w-0") {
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
                    class: "min-h-8 shrink-0 px-1.5 py-0 rounded-md",
                    nv_style: TypedStyle::new().min_width_px(badge_min_w("+ Note") as f32),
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
            class: "w-full shrink-0 p-1.5 gap-[5px] bg-surface rounded-md border border-border",
            nv_style: move || use_studio_style().xray_card(),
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

    view! {
        Node(
            test_id: "remote-cursors-overlay",
            class: "fixed left-0 top-0 w-0 h-0 z-[500] pointer-events-none",
        ) {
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
                                .translate(*x, *y)
                                .bg(tone.solid)
                                .border(1.0, tone.border)
                        })
                    };
                    view! {
                        Node(
                            test_id: format!("remote-cursor-{raw_pid}"),
                            with: cursor_attrs,
                            class: "fixed left-0 top-0 z-[501] pointer-events-none flex-row items-center gap-[3px] px-1.5 py-0.5 rounded-full",
                            style: cursor_style,
                        ) {
                            Text(
                                move || row.with(|(_, label, _, _, _)| format!("> {label}")),
                                class: "text-[10px]",
                                style: move || {
                                    let s = use_studio_style();
                                    let color_idx = row.with(|(_, _, idx, _, _)| *idx);
                                    let tone = peer_tone(&s.t, color_idx);
                                    TypedStyle::new().color(tone.on_solid)
                                },
                            )
                        }
                    }
                },
            )}
        }
    }
}
