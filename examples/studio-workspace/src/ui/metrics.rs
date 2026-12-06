//! Live Metrics view (`ActiveView::Metrics`) built on shared `nativeview-ui` components
//! (`Card`, `Button`, `Separator`) with a 2x2 KPI grid, `SkiaCanvas` `NV_DRAW1`
//! telemetry sparkline, and interactive stress row controls.
//!
//! Subscribes to the `metrics` and `inspector` domains.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator};
use nativeview_view::{
    AriaProps, For, Prop, TextProp, View, component, table_effect, view,
};

use crate::assets::build_metrics_sparkline;
use crate::ui::store::use_studio;
use crate::ui::style::{
    StudioStyleExt, flex_dims, row_between, scroll_mod, text_style, use_studio_style,
};

#[component]
fn KpiCard(label: &'static str, value: TextProp, color: Prop<ColorRgba>) -> impl View {
    let color = color.into_copy();
    view! {
        Card(
            variant: CardVariant::Elevated,
            padding: 10.0,
            gap: 4.0,
            nv_style: move || {
                let s = use_studio_style();
                TypedStyle::new()
                    .flex_1()
                    .padding(10.0)
                    .gap(4.0)
                    .bg(s.t.surface.raised)
                    .radius(s.m.card_radius as f32)
                    .outline(s.card())
            },
        ) {
            Text(
                label,
                style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
            )
            Text(
                value,
                style: move || text_style(color.get(), 18.0),
            )
        }
    }
}

#[component]
pub(crate) fn MetricsView() -> impl View {
    let store = use_studio();

    let sparkline_prop = Prop::Derived(Box::new(move || {
        let accent_text = use_studio_style().t.status.accent.text;
        let history_len = store.inspector.with(|i| i.history_len);
        store.metrics.with(|m| {
            build_metrics_sparkline(&m.telemetry_samples_us, history_len, accent_text)
        })
    }));
    let sparkline_mod = table_effect(sparkline_prop, |tx, node, sparkline| {
        tx.edit::<nativeview_canvas::Canvas>(node)
            .draw_list_ephemeral(sparkline);
    });

    (
        view! {
            Node(style: TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_col().gap(8.0)) {
                Node(style: TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_row().gap(8.0)) {
                    KpiCard(
                        label: "FRAMES",
                        value: move || store.inspector.with(|i| i.frame_count.to_string()),
                        color: move || use_studio_style().t.status.accent.text,
                    )
                    KpiCard(
                        label: "SNAPSHOTS",
                        value: move || {
                            store
                                .inspector
                                .with(|i| format!("{}/{}", i.snapshot_index, i.history_len))
                        },
                        color: move || use_studio_style().t.status.info.text,
                    )
                }
                Node(style: TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_row().gap(8.0)) {
                    KpiCard(
                        label: "ACTIVE TASKS",
                        value: move || store.metrics.with(|m| m.active_tasks.to_string()),
                        color: move || use_studio_style().t.status.success.text,
                    )
                    KpiCard(
                        label: "MESSAGES",
                        value: move || store.metrics.with(|m| m.total_messages.to_string()),
                        color: move || use_studio_style().t.status.warning.text,
                    )
                }
            }
        },
        view! {
            Card(
                variant: CardVariant::Outlined,
                padding: 8.0,
                gap: 4.0,
                nv_style: move || {
                    let s = use_studio_style();
                    s.card_surface(8, 4, s.t.surface.base, s.m.card_radius)
                },
            ) {
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center),
                ) {
                    Text(
                        "SKIA SPARKLINE (NV_DRAW1)",
                        style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
                    )
                    Text(
                        move || {
                            store
                                .metrics
                                .with(|m| format!("{} pts", m.telemetry_samples_us.len()))
                        },
                        style: move || text_style(use_studio_style().t.text.link, 10.0),
                    )
                }
                LeafNode(
                    test_id: "metrics-sparkline-canvas",
                    with: sparkline_mod,
                    aria: AriaProps::new()
                        .label("Live telemetry frame timing sparkline")
                        .role(AriaRole::Image),
                    style: move || {
                        let s = use_studio_style();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(72.0)
                            .flex_shrink(0.0)
                            .bg(s.t.surface.sunken)
                            .radius(s.m.button_radius as f32)
                            .border(1.0, s.t.border.default)
                    },
                )
            }
        },
        view! { Separator() },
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
                    test_id: "stress-add-8",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(flex_dims(28.0), 2, s.m.button_radius, Some(true))
                    },
                    on_press: move |()| store.update(|st| st.add_stress_rows(8)),
                ) {
                    "+8 Rows"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "stress-add-24",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(flex_dims(28.0), 2, s.m.button_radius, Some(true))
                    },
                    on_press: move |()| store.update(|st| st.add_stress_rows(24)),
                ) {
                    "+24 Rows"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "stress-reset",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(flex_dims(28.0), 2, s.m.button_radius, Some(false))
                    },
                    on_press: move |()| store.update(|st| st.reset_stress_rows()),
                ) {
                    "Reset"
                }
            }
        },
        view! {
            Node(
                with: scroll_mod(),
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_1()
                        .flex_col()
                        .gap(5.0)
                        .outline(s.row())
                },
            ) {
                {For::new(
                    move || (1..=store.metrics.with(|m| m.stress_rows)).collect::<Vec<_>>(),
                    |row_idx| *row_idx,
                    |row| {
                        let row_idx = untrack(|| row.get());
                        view! {
                            Node(
                                style: move || {
                                    let s = use_studio_style();
                                    row_between()
                                        .height_px(28.0)
                                        .padding_x(10.0)
                                        .bg(s.stripe(row_idx))
                                        .radius(s.m.pill_radius as f32)
                                        .border(1.0, s.list_row_border())
                                },
                            ) {
                                Text(
                                    format!("Node Batch #{row_idx:02}"),
                                    style: move || {
                                        text_style(use_studio_style().t.text.secondary, 11.0)
                                    },
                                )
                                Text(
                                    format!("{}us | OK", 180 + ((row_idx * 17) % 140)),
                                    style: move || {
                                        text_style(use_studio_style().t.status.success.text, 11.0)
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
