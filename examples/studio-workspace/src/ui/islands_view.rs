//! `ActiveView::Islands` view built on shared `nativeview-ui` components (`Card`, `Button`,
//! `Badge`), separated from `islands.rs` runtime logic. Subscribes to the `islands` domain.

use nativeview_reactive::untrack;
use nativeview_style::{cn, tw, TypedStyle};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
};
use nativeview_view::{For, View, component, view};

use crate::theme::badge_min_w;
use crate::ui::store::use_studio;
use crate::ui::style::{scroll_mod, studio_control_class, use_studio_style};

#[component]
pub(crate) fn IslandsView() -> impl View {
    let store = use_studio();
    let bus_btn_class = cn((
        tw!("flex-1 h-[26px] min-h-[26px] px-1"),
        studio_control_class(true, false),
    ));

    (
        view! {
            Card(
                variant: CardVariant::Outlined,
                test_id: "islands-summary",
                class: "w-full shrink-0 p-2 gap-[3px] bg-surface rounded-md border border-border",
                nv_style: move || use_studio_style().xray_card(),
            ) {
                Text(
                    move || {
                        store.islands.with(|i| {
                            let snap = &i.snapshot;
                            format!(
                                "Surfaces: {} | Bus: {} tx ({} deliv)",
                                snap.active_surface_count,
                                snap.bus_broadcast_count,
                                snap.bus_total_deliveries,
                            )
                        })
                    },
                    class: "text-[10px] text-accent-foreground",
                )
                Text(
                    move || store.islands.with(|i| i.snapshot.last_bus_summary.clone()),
                    class: "text-[10px] text-muted-foreground",
                )
            }
        },
        view! {
            Node(
                class: "w-full shrink-0 flex-row gap-1.5",
                style: move || use_studio_style().xray_row(),
            ) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "island-bus-theme",
                    class: bus_btn_class.clone(),
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.broadcast_island_theme()),
                ) {
                    "Bus: Theme"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "island-bus-sync",
                    class: bus_btn_class,
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.broadcast_island_sync()),
                ) {
                    "Bus: Sync Bin"
                }
            }
        },
        view! {
            Node(
                test_id: "islands-list",
                with: scroll_mod(),
                class: "w-full flex-1 flex-col gap-2",
                style: move || use_studio_style().xray_row(),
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
                                class: "w-full shrink-0 bg-card rounded-lg border border-border",
                                nv_style: move || use_studio_style().xray_card(),
                            ) {
                                Node(class: "w-full shrink-0 flex-row justify-between items-center") {
                                    Node(class: "flex-row items-center gap-1.5") {
                                        Badge(
                                            label: move || row.with(|c| c.host.label()),
                                            variant: BadgeVariant::Neutral,
                                            class: "min-h-5 shrink-0 px-1 rounded-full",
                                            nv_style: move || {
                                                let lbl = row.with(|c| c.host.label());
                                                TypedStyle::new()
                                                    .min_width_px(badge_min_w(lbl) as f32)
                                            },
                                        )
                                        Text(
                                            move || row.with(|c| c.component_name.clone()),
                                            class: "text-[11px] text-foreground",
                                        )
                                    }
                                    Button(
                                        variant: ButtonVariant::Secondary,
                                        size: ButtonSize::Sm,
                                        test_id: format!("island-toggle-{slug}"),
                                        class: move || {
                                            let is_resumed =
                                                row.with(|c| c.lifecycle == "Resumed");
                                            if is_resumed {
                                                tw!("w-[64px] h-[22px] min-h-[22px] shrink-0 px-0.5 rounded-full bg-success-subtle border border-success-border")
                                            } else {
                                                cn((
                                                    tw!("w-[64px] h-[22px] min-h-[22px] shrink-0 px-0.5"),
                                                    studio_control_class(false, true),
                                                ))
                                            }
                                        },
                                        nv_style: move || use_studio_style().xray_control(),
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
                                    class: "text-[10px] text-muted-foreground",
                                )
                            }
                        }
                    },
                )}
            }
        },
    )
}
