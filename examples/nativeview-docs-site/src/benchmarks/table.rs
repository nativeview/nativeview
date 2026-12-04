//! Semantic sortable & filterable `nativeview_ui::Table` for all live benchmark metrics in
//! `benchmarks/baseline.json`.

use nativeview_dioxus::prelude::*;
use nativeview_docs::use_docs_state;
use nativeview_ui::{
    Badge, BadgeVariant, Input, Table, TableAlign, TableBody, TableCell, TableHead,
    TableHeaderCell, TableRow, TableSortDirection,
};

use super::data::{
    BASELINE_BENCHMARKS, BenchCategory, EmbeddedBaselineEntry, classify_metric, format_ns,
    format_ops,
};
use crate::site::contains_ascii_ci;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Median,
    Ops,
}

fn apply_sort(
    mut sort_col: Signal<SortCol>,
    mut sort_dir: Signal<TableSortDirection>,
    col: SortCol,
) {
    if sort_col() == col {
        let next = if sort_dir() == TableSortDirection::Ascending {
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

/// Full semantic sortable/filterable benchmark table (`nativeview_ui::Table`).
#[component]
pub fn BenchmarkMetricsTable(
    category: BenchCategory,
    #[props(default = false)] show_search: bool,
    #[props(default = "bench-latest-table")] test_id: &'static str,
) -> Element {
    let state = use_docs_state();
    let theme = state.read().theme();

    let mut query = use_signal(String::new);
    let sort_col = use_signal(|| SortCol::Median);
    let sort_dir = use_signal(|| TableSortDirection::Ascending);

    let query_val = query();
    let q = query_val.trim();
    let cur_col = sort_col();
    let cur_dir = sort_dir();

    let mut rows: Vec<&'static EmbeddedBaselineEntry> = BASELINE_BENCHMARKS
        .iter()
        .filter(|e| category == BenchCategory::All || classify_metric(e) == category)
        .filter(|e| {
            if q.is_empty() {
                return true;
            }
            contains_ascii_ci(e.key, q)
                || contains_ascii_ci(e.name, q)
                || contains_ascii_ci(e.suite, q)
                || contains_ascii_ci(e.group, q)
        })
        .collect();

    rows.sort_by(|a, b| {
        let ord = match cur_col {
            SortCol::Name => a.name.cmp(b.name),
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

    let col_sort_state = |col: SortCol| (cur_col == col).then_some(cur_dir);

    rsx! {
        view {
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0),
            if show_search {
                view {
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0),
                    view {
                        nv_style: TypedStyle::new().min_width_px(220.0).max_width_px(360.0).flex_grow(1.0),
                        Input {
                            test_id: Some("bench-table-search".to_string()),
                            value: query(),
                            placeholder: Some("Filter by metric key, suite, or group...".to_string()),
                            on_change: move |v: String| query.set(v),
                        }
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                        "Showing {rows.len()} / {BASELINE_BENCHMARKS.len()} metrics (click headers to sort)"
                    }
                }
            }

            Table {
                test_id: Some(test_id.to_string()),
                dense: true,
                striped: true,
                aria_label: Some("Verified NV benchmark latencies from benchmarks/baseline.json".to_string()),
                TableHead {
                    TableRow {
                        TableHeaderCell {
                            test_id: Some("bench-sort-name".to_string()),
                            sort: col_sort_state(SortCol::Name),
                            on_sort: move |_| apply_sort(sort_col, sort_dir, SortCol::Name),
                            "Benchmark"
                        }
                        TableHeaderCell { "Layer / Suite" }
                        TableHeaderCell {
                            test_id: Some("bench-sort-median".to_string()),
                            align: TableAlign::Right,
                            sort: col_sort_state(SortCol::Median),
                            on_sort: move |_| apply_sort(sort_col, sort_dir, SortCol::Median),
                            "Median"
                        }
                        TableHeaderCell {
                            test_id: Some("bench-sort-ops".to_string()),
                            align: TableAlign::Right,
                            sort: col_sort_state(SortCol::Ops),
                            on_sort: move |_| apply_sort(sort_col, sort_dir, SortCol::Ops),
                            "Ops/s"
                        }
                        TableHeaderCell { align: TableAlign::Right, "Tol." }
                    }
                }
                TableBody {
                    for entry in rows {
                        {
                            let is_cxx = entry.key.starts_with("cxx::");
                            let badge_var = if is_cxx { BadgeVariant::Accent } else { BadgeVariant::Neutral };
                            let tol_str = format!("±{:.0}%", entry.tolerance_pct);
                            rsx! {
                                TableRow {
                                    key: "bench-row-{entry.key}",
                                    test_id: Some(format!("bench-row-{}", entry.key)),
                                    TableCell {
                                        text {
                                            nv_style: TypedStyle::new().font_size(12.0).font_family(theme.typography.code.family.css()).color(theme.text.primary),
                                            "{entry.name}"
                                        }
                                    }
                                    TableCell {
                                        Badge {
                                            label: if is_cxx { "cxx".to_string() } else { entry.suite.to_string() },
                                            variant: badge_var,
                                        }
                                    }
                                    TableCell {
                                        align: Some(TableAlign::Right),
                                        numeric: true,
                                        text {
                                            nv_style: TypedStyle::new().font_size(12.0).font_family(theme.typography.code.family.css()).font_weight(700).color(theme.text.link),
                                            "{format_ns(entry.median_ns)}"
                                        }
                                    }
                                    TableCell {
                                        align: Some(TableAlign::Right),
                                        numeric: true,
                                        text {
                                            nv_style: TypedStyle::new().font_size(12.0).font_family(theme.typography.code.family.css()).color(theme.text.secondary),
                                            "{format_ops(entry.ops_per_sec)}"
                                        }
                                    }
                                    TableCell {
                                        align: Some(TableAlign::Right),
                                        numeric: true,
                                        text {
                                            nv_style: TypedStyle::new().font_size(12.0).font_family(theme.typography.code.family.css()).color(theme.text.secondary),
                                            "{tol_str}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
