//! Semantic sortable & filterable `nativeview_ui::Table` for all live benchmark metrics in
//! `benchmarks/baseline.json`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::use_docs_state;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, Input, Table, TableAlign, TableBody, TableCell, TableHead,
    TableHeaderCell, TableRow, TableSortDirection,
};
use nativeview_view::{component, AnyView, Match, Node, Text, View};

use super::data::{
    BaselineEntry, BenchCategory, BenchmarksDataset, benchmarks_dataset, classify_metric,
    format_ns, format_ops,
};
use crate::site::contains_ascii_ci;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Median,
    Ops,
}

fn apply_sort(
    sort_col: LocalSignal<SortCol>,
    sort_dir: LocalSignal<TableSortDirection>,
    col: SortCol,
) {
    if sort_col.get() == col {
        let next = if sort_dir.get() == TableSortDirection::Ascending {
            TableSortDirection::Descending
        } else {
            TableSortDirection::Ascending
        };
        sort_dir.set(next);
    } else {
        sort_col.set(col);
        let default_dir = match col {
            SortCol::Ops => TableSortDirection::Descending,
            SortCol::Name | SortCol::Median => TableSortDirection::Ascending,
        };
        sort_dir.set(default_dir);
    }
}

fn filtered_sorted_rows<'a>(
    ds: &'a BenchmarksDataset,
    category: BenchCategory,
    q: &str,
    cur_col: SortCol,
    cur_dir: TableSortDirection,
) -> Vec<&'a BaselineEntry> {
    let mut rows: Vec<&'a BaselineEntry> = ds
        .baseline
        .iter()
        .filter(|e| category == BenchCategory::All || classify_metric(e) == category)
        .filter(|e| {
            if q.is_empty() {
                return true;
            }
            contains_ascii_ci(&e.key, q)
                || contains_ascii_ci(&e.name, q)
                || contains_ascii_ci(&e.suite, q)
                || contains_ascii_ci(&e.group, q)
        })
        .collect();

    rows.sort_by(|a, b| {
        let ord = match cur_col {
            SortCol::Name => a.name.cmp(&b.name),
            SortCol::Median => a.median_ns.total_cmp(&b.median_ns),
            SortCol::Ops => a
                .ops_per_sec
                .unwrap_or(0.0)
                .total_cmp(&b.ops_per_sec.unwrap_or(0.0)),
        };
        if cur_dir == TableSortDirection::Descending {
            ord.reverse()
        } else {
            ord
        }
    });
    rows
}

/// Full semantic sortable/filterable benchmark table (`nativeview_ui::Table`).
#[component]
pub fn BenchmarkMetricsTable(
    category: BenchCategory,
    #[prop(default = false)] show_search: bool,
    #[prop(default = "bench-latest-table")] test_id: &'static str,
) -> impl View {
    let state = use_docs_state();

    let query = Signal::new(String::new());
    let sort_col = LocalSignal::new(SortCol::Median);
    let sort_dir = LocalSignal::new(TableSortDirection::Ascending);

    let search_bar = show_search.then(move || {
        Node::new()
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(10.0),
            )
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .min_width_px(220.0)
                            .max_width_px(360.0)
                            .flex_grow(1.0),
                    )
                    .child(
                        Input::new()
                            .test_id("bench-table-search")
                            .value(move || query.get())
                            .placeholder("Filter by metric key, suite, or group...")
                            .on_change(move |v: String| {
                                let _ = query.set_str(&v);
                            }),
                    ),
            )
            .child(
                Text(move || {
                    let ds = benchmarks_dataset();
                    let count = query.with_view(|qv| {
                        filtered_sorted_rows(&ds, category, qv.trim(), sort_col.get(), sort_dir.get())
                            .len()
                    });
                    format!(
                        "Showing {count} / {} metrics (click headers to sort)",
                        ds.baseline.len()
                    )
                })
                .style(move || {
                    TypedStyle::new()
                        .font_size(12.0)
                        .color(state.theme().text.secondary)
                }),
            )
    });

    let body_rows = Match::new(
        move || (query.get(), sort_col.get(), sort_dir.get()),
        move |(qv, cur_col, cur_dir): &(String, SortCol, TableSortDirection)| {
            let ds = benchmarks_dataset();
            let rows = filtered_sorted_rows(&ds, category, qv.trim(), *cur_col, *cur_dir);
            let row_views: Vec<AnyView> = rows
                .into_iter()
                .map(|entry| {
                    let is_cxx = entry.key.starts_with("cxx::");
                    let badge_var = if is_cxx {
                        BadgeVariant::Accent
                    } else {
                        BadgeVariant::Neutral
                    };
                    let tol_str = format!("±{:.0}%", entry.tolerance_pct);
                    AnyView::new(
                        TableRow::new()
                            .test_id(format!("bench-row-{}", entry.key))
                            .children((
                                TableCell::new().children(Text(entry.name.clone()).style(move || {
                                    let theme = state.theme();
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_family(theme.typography.code.family.css())
                                        .color(theme.text.primary)
                                })),
                                TableCell::new().children(
                                    Badge::new(if is_cxx {
                                        "cxx".to_owned()
                                    } else {
                                        entry.suite.clone()
                                    })
                                    .variant(badge_var),
                                ),
                                TableCell::new()
                                    .align(TableAlign::Right)
                                    .numeric(true)
                                    .children(Text(format_ns(entry.median_ns)).style(move || {
                                        let theme = state.theme();
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .font_family(theme.typography.code.family.css())
                                            .font_weight(700)
                                            .color(theme.text.link)
                                    })),
                                TableCell::new()
                                    .align(TableAlign::Right)
                                    .numeric(true)
                                    .children(Text(format_ops(entry.ops_per_sec)).style(
                                        move || {
                                            let theme = state.theme();
                                            TypedStyle::new()
                                                .font_size(12.0)
                                                .font_family(theme.typography.code.family.css())
                                                .color(theme.text.secondary)
                                        },
                                    )),
                                TableCell::new()
                                    .align(TableAlign::Right)
                                    .numeric(true)
                                    .children(Text(tol_str).style(move || {
                                        let theme = state.theme();
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .font_family(theme.typography.code.family.css())
                                            .color(theme.text.secondary)
                                    })),
                            )),
                    )
                })
                .collect();
            row_views
        },
    );

    Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
        .child(search_bar)
        .child(
            Table::new()
                .test_id(test_id)
                .dense(true)
                .striped(true)
                .aria_label("Verified NV benchmark latencies from benchmarks/baseline.json")
                .children((
                    TableHead::new().children(TableRow::new().children((
                        TableHeaderCell::new()
                            .test_id("bench-sort-name")
                            .sort(move || (sort_col.get() == SortCol::Name).then(|| sort_dir.get()))
                            .on_sort(move |_| apply_sort(sort_col, sort_dir, SortCol::Name))
                            .children(Text("Benchmark")),
                        TableHeaderCell::new().children(Text("Layer / Suite")),
                        TableHeaderCell::new()
                            .test_id("bench-sort-median")
                            .align(TableAlign::Right)
                            .sort(move || {
                                (sort_col.get() == SortCol::Median).then(|| sort_dir.get())
                            })
                            .on_sort(move |_| apply_sort(sort_col, sort_dir, SortCol::Median))
                            .children(Text("Median")),
                        TableHeaderCell::new()
                            .test_id("bench-sort-ops")
                            .align(TableAlign::Right)
                            .sort(move || (sort_col.get() == SortCol::Ops).then(|| sort_dir.get()))
                            .on_sort(move |_| apply_sort(sort_col, sort_dir, SortCol::Ops))
                            .children(Text("Ops/s")),
                        TableHeaderCell::new()
                            .align(TableAlign::Right)
                            .children(Text("Tol.")),
                    ))),
                    TableBody::new().children(body_rows),
                )),
        )
}
