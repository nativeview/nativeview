//! Interactive [`DataTable`] showcase demo inside `VirtualizationShowcase`.

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_data_table, use_theme, Badge, BadgeVariant, ColumnSpec, DataTable, DataTableCellContext,
    DataTableState, FacetDef, FacetFilterEngine,
};
use nativeview_view::{component, view, AnyView, View};

use crate::sections::{caption_muted_style, ui_bold_style};

const SERVICES: [&str; 6] = [
    "auth-edge",
    "billing-core",
    "media-transcode",
    "realtime-sync",
    "search-index",
    "telemetry-ingest",
];
const REGIONS: [&str; 4] = ["us-east", "eu-central", "ap-south", "us-west"];
const STATUSES: [&str; 3] = ["Healthy", "Degraded", "Deploying"];

fn build_columns() -> Vec<ColumnSpec> {
    vec![
        ColumnSpec::new("service", "Service").width(156).priority(0),
        ColumnSpec::new("region", "Region").width(116).priority(1),
        ColumnSpec::new("status", "Status").width(112).priority(1),
        ColumnSpec::new("latency", "p99 Latency").width(112).priority(2),
    ]
}

#[component]
pub(super) fn DataTableDemo() -> impl View {
    let table = use_data_table(DataTableState::new(build_columns()));
    table.set_facets(FacetFilterEngine::new(
        240,
        vec![
            FacetDef::new("region", "Region", REGIONS),
            FacetDef::new("status", "Status", STATUSES),
        ],
        |row, facet| match facet {
            0 => Some(row % REGIONS.len()),
            1 => Some(row % STATUSES.len()),
            _ => None,
        },
    ));
    let last_action = LocalSignal::new(String::from(
        "Click headers to multi-sort, toggle columns, or filter facets",
    ));

    view! {
        Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0)) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .gap(8.0),
            ) {
                Text("Production DataTable (240 services)", style: ui_bold_style)
                Badge(
                    label: move || {
                        let _ = table.rows_rev_signal().get();
                        format!("{} visible", table.displayed_len())
                    },
                    variant: BadgeVariant::Accent,
                )
            }
            Text(move || last_action.get(), style: caption_muted_style)
            Node(style: TypedStyle::new().width_pct(100.0).height_px(280.0)) {
                DataTable(
                    table: table,
                    row_count: 240usize,
                    show_column_controls: true,
                    show_facet_bar: true,
                    show_top_scrollbar: true,
                    test_id: "ks-data-table",
                    accessibility_label: "Service fleet status data table",
                    nv_style: move || {
                        let theme = use_theme();
                        Some(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .radius(theme.radius.md)
                                .border(1.0, theme.border.default),
                        )
                    },
                    on_action: move |act| {
                        last_action.set(format!("Last action: {act:?}"));
                    },
                    render_cell: move |ctx: DataTableCellContext| {
                        let Some(row) = ctx.data_row else {
                            return AnyView::empty();
                        };
                        let text = match ctx.col_id.as_str() {
                            "service" => format!("{}-{:03}", SERVICES[row % SERVICES.len()], row),
                            "region" => REGIONS[row % REGIONS.len()].to_owned(),
                            "status" => STATUSES[row % STATUSES.len()].to_owned(),
                            "latency" => format!("{} ms", 12 + (row * 7) % 140),
                            _ => String::new(),
                        };
                        AnyView::new(view! { Text(text) })
                    },
                )
            }
        }
    }
}
