//! Docked / drawer **NV Studio** live self-editing meta-workbench panel.
//!
//! Built with shared `nativeview-ui` primitives (`Card`, `Button`, `Badge`, `Separator`), exposing
//! Accent swatches, Corner Radius, Density, Live Taffy <-> Yoga Layout Engine switcher,
//! X-Ray HUD, Live Sync & multi-peer binary `NvCrdtDelta` CRDT telemetry (with Sync Now and
//! Partition/Heal controls), and deterministic Time-Travel Scrubber.
//!
//! [`StudioPanel`] subscribes to the `style` domain; [`SyncCard`] to `sync` and
//! [`TimeTravelCard`] to `inspector`, so telemetry ticks and history scrubs update only their card.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_app::{DirectHostHandle, use_direct_host};
use nativeview_style::TypedStyle;
use nativeview_sync::RoomStatus;
use nativeview_sync_view::{use_presence_reader, use_room_status};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator,
};
use nativeview_view::{AnyView, AriaProps, Node, Text, TraitScope, View, component, view};

use crate::collab::{StudioPeerMeta, SyncConnectionAction, try_use_studio_sync};
use crate::direct_host;
use crate::state::{AccentTheme, CornerRadiusMode, DensityMode, LayoutEngineMode, WorkspaceState};
use crate::theme::badge_min_w;
use crate::traits::{StudioTraitPreviewChip, studio_compact_override};
use crate::ui::native_views::{KeychainSyncRow, OptionalMediaCards};
use crate::ui::store::{StudioStore, use_studio};
use crate::ui::style::{
    StudioStyle, StudioStyleExt, badge_dims, data_attrs_effect, flex_dims, min_w_dims,
    pressable_mod, row_between, text_style, use_studio_style,
};

fn section_style(s: &StudioStyle) -> TypedStyle {
    s.card_surface(5, 3, s.t.surface.sunken, s.m.button_radius)
}

fn segment_style(s: &StudioStyle, selected: bool) -> TypedStyle {
    s.compact_control(flex_dims(20.0), 2, s.m.pill_radius, Some(selected))
}

/// One flex row of mutually exclusive Studio toggle buttons (`role="button"` + `aria-pressed`,
/// pointer press + keyboard `Enter`/`Space` activation + selection haptic).
fn option_row_buttons<T: Copy + PartialEq + 'static>(
    choices: &'static [(T, &'static str, &'static str)],
    current: impl Fn() -> T + Copy + 'static,
    store: StudioStore,
    host: DirectHostHandle,
    set: fn(&mut WorkspaceState, T),
) -> impl View {
    let mut row = Node::new().style(TypedStyle::new().width_pct(100.0).flex_row().gap(4.0));

    for &(value, tid, label) in choices {
        let h_press = host.clone();
        let h_key = host.clone();
        row = row.child(
            Node::new()
                .test_id(tid)
                .with(pressable_mod())
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .pressed(move || {
                            if current() == value {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            }
                        }),
                )
                .style(move || segment_style(&use_studio_style(), current() == value))
                .on_press(move |_| {
                    store.update(|st| set(st, value));
                    let services = store.services();
                    direct_host::haptic_selection(Some(&h_press), Some(services.slots()));
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if matches!(cx.event().key(), "Enter" | " " | "Space") {
                        cx.stop_propagation();
                        store.update(|st| set(st, value));
                        let services = store.services();
                        direct_host::haptic_selection(Some(&h_key), Some(services.slots()));
                    }
                })
                .child(Text(label).style(move || {
                    let s = use_studio_style();
                    text_style(s.control_fg(current() == value), 11.0)
                })),
        );
    }

    row
}

/// One labeled `role="group"` of mutually exclusive Studio toggle buttons.
fn option_group<T: Copy + PartialEq + 'static>(
    group_label: &'static str,
    choices: &'static [(T, &'static str, &'static str)],
    current: impl Fn() -> T + Copy + 'static,
    store: StudioStore,
    host: DirectHostHandle,
    set: fn(&mut WorkspaceState, T),
) -> impl View {
    Node::new()
        .aria(AriaProps::new().role(AriaRole::Group).label(group_label))
        .style(TypedStyle::new().width_pct(100.0).flex_col())
        .child(option_row_buttons(choices, current, store, host, set))
}

const ACCENTS: &[(AccentTheme, &str, &str)] = &[
    (AccentTheme::Cyan, "accent-cyan", "Cyan"),
    (AccentTheme::Violet, "accent-violet", "Violet"),
    (AccentTheme::Green, "accent-green", "Green"),
    (AccentTheme::Amber, "accent-amber", "Amber"),
];
const RADII: &[(CornerRadiusMode, &str, &str)] = &[
    (CornerRadiusMode::Sharp, "radius-sharp", "Sharp"),
    (CornerRadiusMode::Soft, "radius-soft", "Soft"),
    (CornerRadiusMode::Pill, "radius-pill", "Pill"),
];
const DENSITIES: &[(DensityMode, &str, &str)] = &[
    (DensityMode::Normal, "density-normal", "Normal"),
    (DensityMode::Compact, "density-compact", "Compact"),
];
const ENGINES: &[(LayoutEngineMode, &str, &str)] = &[
    (LayoutEngineMode::Taffy, "layout-taffy", "Taffy"),
    (LayoutEngineMode::Yoga, "layout-yoga", "Yoga"),
];

#[component]
pub(crate) fn StudioPanel(mobile: bool) -> impl View {
    let store = use_studio();
    let host = use_direct_host();

    let engine_attrs = data_attrs_effect(move || {
        let engine = store.style.with(|s| s.config.layout_engine.as_str());
        [("layout-engine", engine.to_owned())]
    });
    let readout_attrs = data_attrs_effect(move || {
        let engine = store.style.with(|s| s.config.layout_engine.as_str());
        [("layout-engine", engine.to_owned())]
    });

    let scoped_chip = if mobile {
        AnyView::new(())
    } else {
        AnyView::new(TraitScope::new(
            studio_compact_override(true),
            view! { StudioTraitPreviewChip(test_id: "studio-trait-scoped") },
        ))
    };

    let h_acc1 = host.clone();
    let h_acc2 = host.clone();
    let h_rad = host.clone();
    let h_den = host.clone();
    let h_eng = host.clone();
    let h_xray = host;

    view! {
        Node(
            test_id: "studio-panel",
            with: engine_attrs,
            style: move || {
                let s = use_studio_style();
                let panel_base = if mobile {
                    TypedStyle::new().width_pct(100.0)
                } else {
                    TypedStyle::new().width_px(210.0).height_pct(100.0)
                };
                panel_base
                    .flex_shrink(0.0)
                    .flex_col()
                    .padding(7.0)
                    .gap(5.0)
                    .bg(s.t.surface.base)
                    .framed(s.panel())
            },
        ) {
            Node(style: move || row_between().framed(use_studio_style().row())) {
                Text(
                    "NV STUDIO",
                    style: move || text_style(use_studio_style().t.text.primary, 12.0),
                )
                Badge(
                    label: "LIVE SELF-EDIT",
                    variant: BadgeVariant::Accent,
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(
                            badge_dims(badge_min_w("LIVE SELF-EDIT") as f32, 17.0),
                            4,
                            s.m.pill_radius,
                            None,
                        )
                    },
                )
            }

            // Live environment readout (inherits the root TraitProvider; the compact preview uses TraitScope).
            StudioTraitPreviewChip(test_id: "studio-trait-live");
            {scoped_chip}

            Card(
                variant: CardVariant::Subtle,
                padding: 5.0,
                gap: 3.0,
                nv_style: move || section_style(&use_studio_style()),
            ) {
                Text(
                    "ACCENT",
                    style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
                );
                Node(
                    test_id: "studio-accent-group",
                    aria: AriaProps::new().role(AriaRole::Group).label("Accent color"),
                    style: TypedStyle::new().width_pct(100.0).flex_col().gap(3.0),
                ) {
                    {option_row_buttons(
                        &ACCENTS[..2],
                        move || store.style.with(|s| s.config.accent),
                        store,
                        h_acc1,
                        WorkspaceState::set_accent,
                    )}
                    {option_row_buttons(
                        &ACCENTS[2..],
                        move || store.style.with(|s| s.config.accent),
                        store,
                        h_acc2,
                        WorkspaceState::set_accent,
                    )}
                }
            }

            Card(
                variant: CardVariant::Subtle,
                padding: 5.0,
                gap: 3.0,
                nv_style: move || section_style(&use_studio_style()),
            ) {
                Text(
                    "RADIUS (0 / 12 / 18)",
                    style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
                );
                {option_group(
                    "Corner radius",
                    RADII,
                    move || store.style.with(|s| s.config.radius),
                    store,
                    h_rad,
                    WorkspaceState::set_radius,
                )}
                Text(
                    "DENSITY",
                    style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
                );
                {option_group(
                    "Density",
                    DENSITIES,
                    move || store.style.with(|s| s.config.density),
                    store,
                    h_den,
                    WorkspaceState::set_density,
                )}
            }

            Card(
                variant: CardVariant::Subtle,
                padding: 5.0,
                gap: 3.0,
                nv_style: move || section_style(&use_studio_style()),
            ) {
                Text(
                    "LAYOUT ENGINE",
                    style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
                );
                {option_group(
                    "Layout engine",
                    ENGINES,
                    move || store.style.with(|s| s.config.layout_engine),
                    store,
                    h_eng,
                    WorkspaceState::set_layout_engine,
                )}
                Node(
                    test_id: "layout-engine-readout",
                    with: readout_attrs,
                    style: TypedStyle::new().width_pct(100.0).flex_shrink(0.0),
                ) {
                    Text(
                        move || store.style.with(|s| s.config.layout_engine.readout_label()),
                        style: move || text_style(use_studio_style().t.text.link, 9.0),
                    )
                }
            }

            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "toggle-xray",
                nv_style: move || {
                    let s = use_studio_style();
                    let xray = store.style.with(|st| st.config.xray);
                    s.compact_control(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(24.0)
                            .min_height_px(24.0)
                            .flex_shrink(0.0),
                        4,
                        s.m.button_radius,
                        Some(xray),
                    )
                },
                on_press: move |()| {
                    store.update(|st| st.toggle_xray());
                    let services = store.services();
                    direct_host::haptic_selection(Some(&h_xray), Some(services.slots()));
                },
            ) {
                Text(move || {
                    if store.style.with(|st| st.config.xray) {
                        "X-Ray HUD: ON"
                    } else {
                        "X-Ray HUD: OFF"
                    }
                })
            }

            SyncCard()
            TimeTravelCard()
        }
    }
}

/// Live `nativeview-sync` multiplayer room status, online count, `SyncDigest` anti-entropy trigger,
/// and offline/reconnect control (reads ONLY `status_signal` and `presence_meta_signal` — 0
/// mutations on 30 Hz remote cursor moves).
#[component]
fn SyncCard() -> impl View {
    let store = use_studio();
    let room_status = use_room_status();
    let presence = use_presence_reader::<StudioPeerMeta>();
    let sync_ctrl = try_use_studio_sync();

    let conn_tuple = move || {
        let st = room_status.get();
        let action = sync_ctrl.map_or(SyncConnectionAction::Unavailable, |c| {
            c.connection_action(st)
        });
        match action {
            SyncConnectionAction::GoOffline => ("Go Offline", ButtonVariant::Destructive, false),
            SyncConnectionAction::Reconnect => ("Reconnect", ButtonVariant::Primary, false),
            SyncConnectionAction::Connecting => ("Connecting…", ButtonVariant::Secondary, true),
            SyncConnectionAction::Unavailable => ("Sync Error", ButtonVariant::Secondary, true),
        }
    };

    let status_badge = move || match room_status.get() {
        RoomStatus::Connected => ("LIVE", BadgeVariant::Success),
        RoomStatus::Syncing => ("SYNCING", BadgeVariant::Accent),
        RoomStatus::Connecting => ("CONN", BadgeVariant::Warning),
        RoomStatus::Offline => ("OFFLINE", BadgeVariant::Danger),
    };

    let transport_attrs = data_attrs_effect(move || {
        let slug = store.sync.with(|s| s.telemetry.transport.as_str());
        [("sync-transport", slug.to_owned())]
    });

    let between = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .justify_content(FlexJustify::SpaceBetween)
        .align_items(FlexAlign::Center);

    view! {
        Card(
            variant: CardVariant::Subtle,
            test_id: "studio-sync-telemetry",
            padding: 5.0,
            gap: 3.0,
            nv_style: move || section_style(&use_studio_style()),
        ) {
            Node(with: transport_attrs, style: between.clone()) {
                Text(
                    "LIVE SYNC",
                    style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
                )
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "sync-transport-cycle",
                    accessibility_label: "Cycle live sync transport mode",
                    nv_style: move || {
                        let s = use_studio_style();
                        let transport = store.sync.with(|sy| sy.telemetry.transport.label());
                        s.compact_control(
                            min_w_dims(badge_min_w(transport) as f32, 17.0),
                            4,
                            s.m.pill_radius,
                            Some(true),
                        )
                    },
                    on_press: move |()| store.update(|st| st.cycle_sync_transport()),
                ) {
                    Text(move || store.sync.with(|sy| sy.telemetry.transport.label()))
                }
            }
            Node(style: between.clone()) {
                Text(
                    move || store.sync.with(|sy| format!("{} peers", sy.telemetry.connected_peers)),
                    style: move || text_style(use_studio_style().t.text.primary, 9.0),
                )
                Text(
                    move || {
                        store.sync.with(|sy| {
                            format!(
                                "{} | {} | {}",
                                sy.telemetry.format_kbps(),
                                sy.telemetry.format_compression(),
                                sy.telemetry.format_rtt()
                            )
                        })
                    },
                    style: move || text_style(use_studio_style().t.text.secondary, 9.0),
                )
            }
            Separator()
            Node(test_id: "studio-sync-status", style: between) {
                Text(
                    move || {
                        let mode_lbl = sync_ctrl.map_or("Local Room", |c| c.mode_label());
                        let online_peers = presence.online_count();
                        format!("{mode_lbl} · {online_peers} online")
                    },
                    style: move || text_style(use_studio_style().t.text.link, 9.0),
                )
                Badge(
                    label: move || status_badge().0,
                    variant: move || status_badge().1,
                    nv_style: move || {
                        let s = use_studio_style();
                        let lbl = status_badge().0;
                        s.compact_control(
                            badge_dims(badge_min_w(lbl) as f32, 15.0),
                            3,
                            s.m.pill_radius,
                            None,
                        )
                    },
                )
            }
            Node(style: TypedStyle::new().width_pct(100.0).flex_row().gap(4.0)) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "sync-digest-now",
                    accessibility_label: "Run nativeview-sync SyncDigest catch-up now",
                    nv_style: move || segment_style(&use_studio_style(), true),
                    on_press: move |()| {
                        if let Some(ctrl) = sync_ctrl {
                            ctrl.sync_digest_now();
                        }
                    },
                ) {
                    "Sync Digest"
                }
                Button(
                    variant: move || conn_tuple().1,
                    size: ButtonSize::Sm,
                    disabled: move || conn_tuple().2,
                    test_id: "sync-toggle-offline",
                    accessibility_label: "Toggle offline mode or reconnect room",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(flex_dims(20.0), 2, s.m.pill_radius, None)
                    },
                    on_press: move |()| {
                        if let Some(ctrl) = sync_ctrl {
                            ctrl.perform_connection_action(room_status.get());
                        }
                    },
                ) {
                    Text(move || conn_tuple().0)
                }
            }
            Separator()
            KeychainSyncRow()
            OptionalMediaCards()
        }
    }
}

/// Deterministic time-travel scrubber.
#[component]
fn TimeTravelCard() -> impl View {
    let store = use_studio();
    let btn_row = TypedStyle::new().width_pct(100.0).flex_row().gap(4.0);

    let undo_style = move || {
        let s = use_studio_style();
        let enabled = store.inspector.with(|i| i.can_undo);
        let style = segment_style(&s, false);
        if enabled { style } else { style.opacity(0.4) }
    };
    let redo_style = move || {
        let s = use_studio_style();
        let enabled = store.inspector.with(|i| i.can_redo);
        let style = segment_style(&s, false);
        if enabled { style } else { style.opacity(0.4) }
    };

    view! {
        Card(
            variant: CardVariant::Subtle,
            padding: 5.0,
            gap: 3.0,
            nv_style: move || section_style(&use_studio_style()),
        ) {
            Text(
                "TIME TRAVEL",
                style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
            )
            Text(
                move || {
                    store
                        .inspector
                        .with(|i| format!("Snapshot {} / {}", i.snapshot_index, i.history_len))
                },
                style: move || text_style(use_studio_style().t.text.primary, 10.0),
            )
            Text(
                move || store.inspector.with(|i| i.action_label.clone()),
                style: move || text_style(use_studio_style().t.text.link, 9.0),
            )
            Node(style: btn_row.clone()) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-first",
                    nv_style: undo_style,
                    on_press: move |()| store.update(|st| st.scrub_first()),
                ) {
                    "<< #1"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-undo",
                    nv_style: undo_style,
                    on_press: move |()| store.update(|st| st.scrub_undo()),
                ) {
                    "< Undo"
                }
            }
            Node(style: btn_row) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-redo",
                    nv_style: redo_style,
                    on_press: move |()| store.update(|st| st.scrub_redo()),
                ) {
                    "Redo >"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-live",
                    nv_style: redo_style,
                    on_press: move |()| store.update(|st| st.scrub_live()),
                ) {
                    "Live >>"
                }
            }
        }
    }
}
