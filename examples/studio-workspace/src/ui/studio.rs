//! Docked / drawer **NV Studio** live self-editing meta-workbench panel.
//!
//! Built with shared `nativeview-ui` primitives (`Card`, `Button`, `Badge`, `Separator`), exposing
//! Accent swatches, Corner Radius, Density, Live Taffy <-> Yoga Layout Engine switcher,
//! X-Ray HUD, Live Sync & multi-peer binary `NvCrdtDelta` CRDT telemetry (with Sync Now and
//! Partition/Heal controls), and deterministic Time-Travel Scrubber.
//!
//! [`StudioPanel`] subscribes to the `style` domain; [`SyncCard`] to `sync` and
//! [`TimeTravelCard`] to `inspector`, so telemetry ticks and history scrubs update only their card.

use nativeview_abi::InteractionEvent;
use nativeview_app::{DirectHostHandle, use_direct_host};
use nativeview_style::{cn, tw, StyleSpec, TypedStyle};
use nativeview_sync::RoomStatus;
use nativeview_sync_view::{use_presence_reader, use_room_status};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator,
};
use nativeview_view::{AnyView, AriaProps, Node, Text, TraitScope, View, component, view};

use crate::collab::{StudioPeerMeta, SyncConnectionAction, try_use_studio_sync};
use crate::direct_host;
use crate::state::{AccentTheme, StudioCornerRadius, DensityMode, LayoutEngineMode, WorkspaceState};
use crate::theme::badge_min_w;
use crate::traits::{StudioTraitPreviewChip, studio_compact_override};
use crate::ui::native_views::{KeychainSyncRow, OptionalMediaCards};
use crate::ui::store::{StudioStore, use_studio};
use crate::ui::style::{
    data_attrs_effect, pressable_mod, studio_control_class, studio_control_label_class,
    use_studio_style,
};

fn section_class() -> StyleSpec {
    tw!("w-full shrink-0 p-[5px] gap-[3px] bg-sunken rounded-md border border-border")
}

fn segment_class(selected: bool) -> StyleSpec {
    cn((
        tw!("flex-1 h-5 min-h-5 px-0.5"),
        studio_control_class(selected, true),
    ))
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
    let mut row = Node::new().class(tw!("w-full flex-row gap-1"));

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
                .class(move || segment_class(current() == value))
                .style(move || use_studio_style().xray_control())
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
                .child(Text(label).class(move || studio_control_label_class(current() == value))),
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
        .class(tw!("w-full flex-col"))
        .child(option_row_buttons(choices, current, store, host, set))
}

const ACCENTS: &[(AccentTheme, &str, &str)] = &[
    (AccentTheme::Cyan, "accent-cyan", "Cyan"),
    (AccentTheme::Violet, "accent-violet", "Violet"),
    (AccentTheme::Green, "accent-green", "Green"),
    (AccentTheme::Amber, "accent-amber", "Amber"),
];
const RADII: &[(StudioCornerRadius, &str, &str)] = &[
    (StudioCornerRadius::Sharp, "radius-sharp", "Sharp"),
    (StudioCornerRadius::Soft, "radius-soft", "Soft"),
    (StudioCornerRadius::Pill, "radius-pill", "Pill"),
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

    let panel_class = cn((
        tw!("shrink-0 flex-col p-[7px] gap-[5px] bg-surface border border-border-subtle"),
        if mobile {
            tw!("w-full")
        } else {
            tw!("w-[210px] h-full")
        },
    ));

    view! {
        Node(
            test_id: "studio-panel",
            with: engine_attrs,
            class: panel_class,
            style: move || use_studio_style().xray_panel(),
        ) {
            Node(
                class: "w-full shrink-0 flex-row justify-between items-center",
                style: move || use_studio_style().xray_row(),
            ) {
                Text("NV STUDIO", class: "text-[12px] text-foreground")
                Badge(
                    label: "LIVE SELF-EDIT",
                    variant: BadgeVariant::Accent,
                    class: "min-h-[17px] shrink-0 px-1 py-0 rounded-full",
                    nv_style: TypedStyle::new().min_width_px(badge_min_w("LIVE SELF-EDIT") as f32),
                )
            }

            // Live environment readout (inherits the root TraitProvider; the compact preview uses TraitScope).
            StudioTraitPreviewChip(test_id: "studio-trait-live");
            {scoped_chip}

            Card(
                variant: CardVariant::Subtle,
                class: section_class(),
                nv_style: move || use_studio_style().xray_card(),
            ) {
                Text("ACCENT", class: "text-[9px] text-muted-foreground uppercase");
                Node(
                    test_id: "studio-accent-group",
                    aria: AriaProps::new().role(AriaRole::Group).label("Accent color"),
                    class: "w-full flex-col gap-[3px]",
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
                class: section_class(),
                nv_style: move || use_studio_style().xray_card(),
            ) {
                Text("RADIUS (0 / 12 / 18)", class: "text-[9px] text-muted-foreground uppercase");
                {option_group(
                    "Corner radius",
                    RADII,
                    move || store.style.with(|s| s.config.radius),
                    store,
                    h_rad,
                    WorkspaceState::set_radius,
                )}
                Text("DENSITY", class: "text-[9px] text-muted-foreground uppercase");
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
                class: section_class(),
                nv_style: move || use_studio_style().xray_card(),
            ) {
                Text("LAYOUT ENGINE", class: "text-[9px] text-muted-foreground uppercase");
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
                    class: "w-full shrink-0",
                ) {
                    Text(
                        move || store.style.with(|s| s.config.layout_engine.readout_label()),
                        class: "text-[9px] text-accent-foreground",
                    )
                }
            }

            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "toggle-xray",
                class: move || {
                    let xray = store.style.with(|st| st.config.xray);
                    cn((
                        tw!("w-full h-6 min-h-6 shrink-0 px-1"),
                        studio_control_class(xray, false),
                    ))
                },
                nv_style: move || use_studio_style().xray_control(),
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

fn sync_error_detail(error: Option<String>) -> impl View {
    error.map(|reason| {
        Text(reason)
            .test_id("studio-sync-error")
            .class(tw!("w-full min-w-0 break-words text-[11px] text-foreground"))
    })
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
        RoomStatus::Refused => ("REFUSED", BadgeVariant::Danger),
    };

    let transport_attrs = data_attrs_effect(move || {
        let slug = store.sync.with(|s| s.telemetry.transport.as_str());
        [("sync-transport", slug.to_owned())]
    });

    view! {
        Card(
            variant: CardVariant::Subtle,
            test_id: "studio-sync-telemetry",
            class: section_class(),
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Node(with: transport_attrs, class: "w-full flex-row justify-between items-center") {
                Text("LIVE SYNC", class: "text-[9px] text-muted-foreground uppercase")
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "sync-transport-cycle",
                    accessibility_label: "Cycle live sync transport mode",
                    class: cn((tw!("min-h-[17px] shrink-0 px-1"), studio_control_class(true, true))),
                    nv_style: move || {
                        let transport = store.sync.with(|sy| sy.telemetry.transport.label());
                        let mut st = TypedStyle::new().min_width_px(badge_min_w(transport) as f32);
                        st.merge(&use_studio_style().xray_control());
                        st
                    },
                    on_press: move |()| store.update(|st| st.cycle_sync_transport()),
                ) {
                    Text(move || store.sync.with(|sy| sy.telemetry.transport.label()))
                }
            }
            Node(class: "w-full flex-row justify-between items-center") {
                Text(
                    move || store.sync.with(|sy| format!("{} peers", sy.telemetry.connected_peers)),
                    class: "text-[9px] text-foreground",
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
                    class: "text-[9px] text-muted-foreground",
                )
            }
            Separator()
            Node(test_id: "studio-sync-status", class: "w-full flex-row justify-between items-center") {
                Text(
                    move || {
                        let mode_lbl = sync_ctrl.map_or("Local Room", |c| c.mode_label());
                        let online_peers = presence.online_count();
                        format!("{mode_lbl} · {online_peers} online")
                    },
                    class: "text-[9px] text-accent-foreground",
                )
                Badge(
                    label: move || status_badge().0,
                    variant: move || status_badge().1,
                    class: "min-h-[15px] shrink-0 px-[3px] py-0 rounded-full",
                    nv_style: move || {
                        TypedStyle::new().min_width_px(badge_min_w(status_badge().0) as f32)
                    },
                )
            }
            {sync_error_detail(sync_ctrl.and_then(|ctrl| ctrl.connect_error()))}
            Node(class: "w-full flex-row gap-1") {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "sync-digest-now",
                    accessibility_label: "Run nativeview-sync SyncDigest catch-up now",
                    class: segment_class(true),
                    nv_style: move || use_studio_style().xray_control(),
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
                    class: "flex-1 h-5 min-h-5 px-0.5 py-0 rounded-full",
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

    let tt_btn_class = move |enabled: bool| {
        cn((
            segment_class(false),
            if enabled {
                tw!("opacity-100")
            } else {
                tw!("opacity-40")
            },
        ))
    };

    view! {
        Card(
            variant: CardVariant::Subtle,
            class: section_class(),
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Text("TIME TRAVEL", class: "text-[9px] text-muted-foreground uppercase")
            Text(
                move || {
                    store
                        .inspector
                        .with(|i| format!("Snapshot {} / {}", i.snapshot_index, i.history_len))
                },
                class: "text-[10px] text-foreground",
            )
            Text(
                move || store.inspector.with(|i| i.action_label.clone()),
                class: "text-[9px] text-accent-foreground",
            )
            Node(class: "w-full flex-row gap-1") {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-first",
                    class: move || tt_btn_class(store.inspector.with(|i| i.can_undo)),
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.scrub_first()),
                ) {
                    "<< #1"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-undo",
                    class: move || tt_btn_class(store.inspector.with(|i| i.can_undo)),
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.scrub_undo()),
                ) {
                    "< Undo"
                }
            }
            Node(class: "w-full flex-row gap-1") {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-redo",
                    class: move || tt_btn_class(store.inspector.with(|i| i.can_redo)),
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.scrub_redo()),
                ) {
                    "Redo >"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "tt-live",
                    class: move || tt_btn_class(store.inspector.with(|i| i.can_redo)),
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.scrub_live()),
                ) {
                    "Live >>"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_sync::SyncError;
    use nativeview_tables::TestIdExt;

    #[test]
    fn sync_error_detail_displays_the_connection_failure_only_when_present() {
        let reason = SyncError::NoRandom.to_string();
        for error in [None, Some(reason)] {
            let input = error.clone();
            let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
                super::sync_error_detail(input)
            });
            app.surface_mut()
                .commit_to(FrameId(1), &mut HeadlessBackend::new())
                .expect("render connection status");
            assert_eq!(
                app.surface().store().text_by_test_id("studio-sync-error"),
                error.as_deref()
            );
        }
    }
}
