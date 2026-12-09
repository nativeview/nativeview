//! Live Metrics view (`ActiveView::Metrics`) built on shared `nativeview-ui` components
//! (`Card`, `Button`, `Separator`) with a 2x2 KPI grid, `SkiaCanvas` `NV_DRAW1`
//! telemetry sparkline, and interactive stress row controls.
//!
//! Subscribes to the `metrics` and `inspector` domains.

use nativeview_reactive::untrack;
use nativeview_style::{cn, tw, SemanticColor, StyleSpec};
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator};
use nativeview_view::{
    AriaProps, For, Prop, TextProp, View, component, table_effect, use_token, view,
};

use crate::assets::build_metrics_sparkline;
use crate::ui::store::use_studio;
use crate::ui::style::{scroll_mod, studio_control_class, use_studio_style};

#[component]
fn KpiCard(label: &'static str, value: TextProp, value_class: StyleSpec) -> impl View {
    view! {
        Card(
            variant: CardVariant::Elevated,
            class: "flex-1 p-2.5 gap-1 bg-card rounded-lg border border-border",
            nv_style: move || use_studio_style().xray_card(),
        ) {
            Text(label, class: "text-[10px] text-muted-foreground uppercase")
            Text(value, class: value_class)
        }
    }
}

#[component]
pub(crate) fn MetricsView() -> impl View {
    let store = use_studio();

    let sparkline_prop = Prop::Derived(Box::new(move || {
        let accent_text = use_token(SemanticColor::AccentForeground);
        let history_len = store.inspector.with(|i| i.history_len);
        store.metrics.with(|m| {
            build_metrics_sparkline(&m.telemetry_samples_us, history_len, accent_text)
        })
    }));
    let sparkline_mod = table_effect(sparkline_prop, |tx, node, sparkline| {
        tx.edit::<nativeview_canvas::Canvas>(node)
            .draw_list_ephemeral(sparkline);
    });

    let active_btn_class = cn((
        tw!("flex-1 h-[28px] min-h-[28px] px-0.5"),
        studio_control_class(true, false),
    ));
    let reset_btn_class = cn((
        tw!("flex-1 h-[28px] min-h-[28px] px-0.5"),
        studio_control_class(false, false),
    ));

    (
        view! {
            Node(class: "w-full shrink-0 flex-col gap-2") {
                Node(class: "w-full shrink-0 flex-row gap-2") {
                    KpiCard(
                        label: "FRAMES",
                        value: move || store.inspector.with(|i| i.frame_count.to_string()),
                        value_class: tw!("text-[18px] text-accent-foreground"),
                    )
                    KpiCard(
                        label: "SNAPSHOTS",
                        value: move || {
                            store
                                .inspector
                                .with(|i| format!("{}/{}", i.snapshot_index, i.history_len))
                        },
                        value_class: tw!("text-[18px] text-info-text"),
                    )
                }
                Node(class: "w-full shrink-0 flex-row gap-2") {
                    KpiCard(
                        label: "ACTIVE TASKS",
                        value: move || store.metrics.with(|m| m.active_tasks.to_string()),
                        value_class: tw!("text-[18px] text-success-text"),
                    )
                    KpiCard(
                        label: "MESSAGES",
                        value: move || store.metrics.with(|m| m.total_messages.to_string()),
                        value_class: tw!("text-[18px] text-warning-text"),
                    )
                }
            }
        },
        view! {
            Card(
                variant: CardVariant::Outlined,
                class: "w-full shrink-0 p-2 gap-1 bg-surface rounded-lg border border-border",
                nv_style: move || use_studio_style().xray_card(),
            ) {
                Node(class: "w-full flex-row justify-between items-center") {
                    Text("SKIA SPARKLINE (NV_DRAW1)", class: "text-[10px] text-muted-foreground uppercase")
                    Text(
                        move || {
                            store
                                .metrics
                                .with(|m| format!("{} pts", m.telemetry_samples_us.len()))
                        },
                        class: "text-[10px] text-accent-foreground",
                    )
                }
                LeafNode(
                    test_id: "metrics-sparkline-canvas",
                    with: sparkline_mod,
                    aria: AriaProps::new()
                        .label("Live telemetry frame timing sparkline")
                        .role(AriaRole::Image),
                    class: "w-full h-[72px] shrink-0 bg-sunken rounded-md border border-border",
                )
            }
        },
        view! { Separator() },
        view! {
            Node(
                class: "w-full shrink-0 flex-row gap-1.5",
                style: move || use_studio_style().xray_row(),
            ) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "stress-add-8",
                    class: active_btn_class.clone(),
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.add_stress_rows(8)),
                ) {
                    "+8 Rows"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "stress-add-24",
                    class: active_btn_class,
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.add_stress_rows(24)),
                ) {
                    "+24 Rows"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "stress-reset",
                    class: reset_btn_class,
                    nv_style: move || use_studio_style().xray_control(),
                    on_press: move |()| store.update(|st| st.reset_stress_rows()),
                ) {
                    "Reset"
                }
            }
        },
        view! {
            Node(
                with: scroll_mod(),
                class: "w-full flex-1 flex-col gap-[5px]",
                style: move || use_studio_style().xray_row(),
            ) {
                {For::new(
                    move || (1..=store.metrics.with(|m| m.stress_rows)).collect::<Vec<_>>(),
                    |row_idx| *row_idx,
                    |row| {
                        let row_idx = untrack(|| row.get());
                        let row_class = cn((
                            tw!("w-full shrink-0 flex-row justify-between items-center h-[28px] px-2.5 rounded-full border border-border-subtle"),
                            if row_idx.is_multiple_of(2) { tw!("bg-card") } else { tw!("bg-sunken") },
                        ));
                        view! {
                            Node(
                                class: row_class,
                                style: move || use_studio_style().xray_row(),
                            ) {
                                Text(
                                    format!("Node Batch #{row_idx:02}"),
                                    class: "text-[11px] text-muted-foreground",
                                )
                                Text(
                                    format!("{}us | OK", 180 + ((row_idx * 17) % 140)),
                                    class: "text-[11px] text-success-text",
                                )
                            }
                        }
                    },
                )}
            }
        },
    )
}
