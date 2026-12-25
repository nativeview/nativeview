//! Starter block: KPI dashboard workspace (`dashboard-shell`).
//! Composes `sidebar-shell` with `nativeview_ui::{Card, Badge}`.

use nativeview_style::tw;
use nativeview_ui::{Badge, Card, CardContent, CardDescription, CardHeader, CardTitle};
use nativeview_view::{component, AnyView, For, Node, Prop, Text, View};

use super::sidebar_shell::SidebarShell;

/// One summary metric card rendered in the dashboard KPI row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardMetric {
    /// Human-readable metric title.
    pub label: String,
    /// Formatted headline metric value.
    pub value: String,
    /// Compact period-over-period delta string.
    pub delta: String,
}

/// KPI dashboard workspace composing a [`SidebarShell`] with a reactive metric card row.
#[component]
pub fn DashboardShell(
    title: String,
    metrics: Prop<Vec<DashboardMetric>>,
    sidebar: AnyView,
    body: AnyView,
) -> impl View {
    let metrics = metrics.into_copy();
    let kpi_row = Node::new()
        .data_slot("dashboard-kpis")
        .class(tw!("flex-row flex-wrap gap-4 w-full"))
        .child(For::new(
            move || metrics.get(),
            |m| m.label.clone(),
            move |metric_sig| {
                Card::builder()
                    .class(tw!("flex-1 min-w-0"))
                    .children(AnyView::new(
                        Node::new()
                            .class(tw!("flex-col gap-2"))
                            .child(
                                CardHeader::builder()
                                    .children(AnyView::new(
                                        Node::new()
                                            .class(tw!("flex-row items-center justify-between gap-2"))
                                            .child(
                                                CardDescription::builder()
                                                    .children(AnyView::new(Text(move || {
                                                        metric_sig.get().label
                                                    })))
                                                    .build(),
                                            )
                                            .child(
                                                Badge::builder()
                                                    .label(move || metric_sig.get().delta)
                                                    .build(),
                                            ),
                                    ))
                                    .build(),
                            )
                            .child(
                                CardContent::builder()
                                    .children(AnyView::new(
                                        CardTitle::builder()
                                            .children(AnyView::new(Text(move || {
                                                metric_sig.get().value
                                            })))
                                            .build(),
                                    ))
                                    .build(),
                            ),
                    ))
                    .build()
            },
        ));

    let main_content = AnyView::new(
        Node::new()
            .data_slot("dashboard-main")
            .class(tw!("flex-col gap-6 w-full"))
            .child(Text(title).class(tw!("text-2xl font-bold text-foreground")))
            .child(kpi_row)
            .child(body),
    );

    SidebarShell::builder()
        .sidebar(sidebar)
        .content(main_content)
        .build()
}
