//! `ActiveView::Islands` view built on shared `nativeview-ui` components (`Card`, `Button`, `Badge`,
//! `Separator`), separated from `islands.rs` runtime logic. Subscribes to the `islands` domain.

use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator,
};
use nativeview_view::{For, View, component, view};

use super::islands::GestureSimMode;
use crate::theme::badge_min_w;
use crate::ui::store::use_studio;
use crate::ui::style::{
    StudioStyleExt, badge_dims, fixed_dims, flex_dims, row_between, row_center, scroll_mod,
    text_style, use_studio_style,
};

#[component]
pub(crate) fn IslandsView() -> impl View {
    let store = use_studio();

    let gesture_btn = |mode: GestureSimMode, tid: &'static str, lbl: &'static str| {
        view! {
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: tid,
                nv_style: move || {
                    let s = use_studio_style();
                    let active = store
                        .islands
                        .with(|i| i.snapshot.last_gesture_disposition == mode.label());
                    s.compact_control(flex_dims(24.0), 2, s.m.pill_radius, Some(active))
                },
                on_press: move |()| store.update(|st| st.simulate_island_gesture(mode)),
            ) {
                {lbl}
            }
        }
    };

    (
        view! {
            Card(
                variant: CardVariant::Outlined,
                test_id: "islands-summary",
                padding: 8.0,
                gap: 3.0,
                nv_style: move || {
                    let s = use_studio_style();
                    s.card_surface(8, 3, s.t.surface.base, s.m.button_radius)
                },
            ) {
                Text(
                    move || {
                        store.islands.with(|i| {
                            let snap = &i.snapshot;
                            format!(
                                "Surfaces: {} | Bus: {} tx ({} deliv) | Gesture: {}",
                                snap.active_surface_count,
                                snap.bus_broadcast_count,
                                snap.bus_total_deliveries,
                                snap.last_gesture_disposition
                            )
                        })
                    },
                    style: move || text_style(use_studio_style().t.text.link, 10.0),
                )
                Text(
                    move || store.islands.with(|i| i.snapshot.last_bus_summary.clone()),
                    style: move || text_style(use_studio_style().t.text.secondary, 10.0),
                )
                Separator()
                Text(
                    move || {
                        store.islands.with(|i| {
                            let snap = &i.snapshot;
                            let winner = snap
                                .last_gesture_winner
                                .map_or_else(|| "None".to_owned(), |id| format!("Surface #{id}"));
                            format!(
                                "{} | winner: {winner} | cancelled: {} | {}",
                                snap.last_gesture_disposition,
                                snap.last_gesture_cancelled_count,
                                snap.last_gesture_reason
                            )
                        })
                    },
                    test_id: "islands-gesture-readout",
                    style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
                )
            }
        },
        view! {
            Node(
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_row()
                        .gap(6.0)
                        .outline(s.row())
                },
            ) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "island-bus-theme",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(flex_dims(26.0), 4, s.m.button_radius, Some(true))
                    },
                    on_press: move |()| store.update(|st| st.broadcast_island_theme()),
                ) {
                    "Bus: Theme"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "island-bus-sync",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(flex_dims(26.0), 4, s.m.button_radius, Some(true))
                    },
                    on_press: move |()| store.update(|st| st.broadcast_island_sync()),
                ) {
                    "Bus: Sync Bin"
                }
            }
        },
        view! {
            Node(
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_row()
                        .gap(5.0)
                        .outline(s.row())
                },
            ) {
                {gesture_btn(GestureSimMode::Claim, "island-gesture-claim", "Claim")}
                {gesture_btn(
                    GestureSimMode::PassThrough,
                    "island-gesture-passthrough",
                    "PassThrough",
                )}
                {gesture_btn(GestureSimMode::DeferToParent, "island-gesture-defer", "Defer")}
            }
        },
        view! {
            Node(
                test_id: "islands-list",
                with: scroll_mod(),
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_1()
                        .flex_col()
                        .gap(s.m.list_gap as f32)
                        .outline(s.row())
                },
            ) {
                {For::new(
                    move || store.islands.with(|i| i.snapshot.cards.clone()),
                    |card| card.slug.clone(),
                    move |row| {
                        let slug = untrack(|| row.with(|c| c.slug.clone()));
                        let press_slug = slug.clone();
                        view! {
                            Card(
                                variant: CardVariant::Elevated,
                                test_id: format!("island-card-{slug}"),
                                padding: move || use_studio_style().m.card_pad as f32,
                                gap: move || use_studio_style().m.card_gap as f32,
                                nv_style: move || {
                                    let s = use_studio_style();
                                    s.card_surface(
                                        s.m.card_pad,
                                        s.m.card_gap,
                                        s.t.surface.raised,
                                        s.m.card_radius,
                                    )
                                },
                            ) {
                                Node(style: row_between()) {
                                    Node(style: row_center(6.0)) {
                                        Badge(
                                            label: move || row.with(|c| c.host.label()),
                                            variant: BadgeVariant::Neutral,
                                            nv_style: move || {
                                                let s = use_studio_style();
                                                let lbl = row.with(|c| c.host.label());
                                                s.compact_control(
                                                    badge_dims(badge_min_w(lbl) as f32, 20.0),
                                                    4,
                                                    s.m.pill_radius,
                                                    None,
                                                )
                                            },
                                        )
                                        Text(
                                            move || row.with(|c| c.component_name.clone()),
                                            style: move || {
                                                text_style(use_studio_style().t.text.primary, 11.0)
                                            },
                                        )
                                    }
                                    Button(
                                        variant: ButtonVariant::Secondary,
                                        size: ButtonSize::Sm,
                                        test_id: format!("island-toggle-{slug}"),
                                        nv_style: move || {
                                            let s = use_studio_style();
                                            let is_resumed =
                                                row.with(|c| c.lifecycle == "Resumed");
                                            if is_resumed {
                                                s.compact_control(
                                                    fixed_dims(64.0, 22.0),
                                                    2,
                                                    s.m.pill_radius,
                                                    None,
                                                )
                                                .bg(s.t.status.success.subtle)
                                                .border(1.0, s.t.status.success.border)
                                            } else {
                                                s.compact_control(
                                                    fixed_dims(64.0, 22.0),
                                                    2,
                                                    s.m.pill_radius,
                                                    Some(false),
                                                )
                                            }
                                        },
                                        on_press: move |()| {
                                            store.update(|st| st.toggle_island_lifecycle(&press_slug));
                                        },
                                    ) {
                                        Text(move || {
                                            if row.with(|c| c.lifecycle == "Resumed") {
                                                "Pause"
                                            } else {
                                                "Resume"
                                            }
                                        })
                                    }
                                }
                                Text(
                                    move || {
                                        row.with(|c| {
                                            format!(
                                                "Surface #{} | {} | {} | Bus rx: {}",
                                                c.surface_id,
                                                c.mount_policy,
                                                c.lifecycle,
                                                c.received_messages
                                            )
                                        })
                                    },
                                    style: move || {
                                        text_style(use_studio_style().t.text.tertiary, 10.0)
                                    },
                                )
                            }
                        }
                    },
                )}
            }
        },
    )
}
