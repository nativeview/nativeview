//! Build-time embedded `docs/progress.json` & `docs/progress-history.jsonl` tables plus
//! shared `nativeview-charts` `ChartSpec` builders for `/progress` and landing teasers.

use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartPoint, ChartReferenceLine, ChartSelection,
    ChartSeries, ChartSpec, ChartTreemapGroup, ChartTreemapItem, TreemapWeighting,
};

include!(concat!(env!("OUT_DIR"), "/embedded_progress.generated.rs"));

/// Ordered workspace areas displayed in the treemap and filter bar.
pub const PROGRESS_AREAS: &[(&str, &str)] = &[
    ("core", "Core"),
    ("modules", "Capability Modules"),
    ("framework", "Framework"),
    ("hosts", "Hosts"),
    ("backends", "Backends"),
    ("tools", "Tools"),
    ("examples", "Examples"),
];

/// Platform leaf columns rendered in the full 30-module matrix table.
pub const MATRIX_LEAF_COLUMNS: &[(&str, &[&str])] = &[
    ("Web", &["web"]),
    ("Skia", &["skia"]),
    ("Apple", &["apple"]),
    ("Android", &["android"]),
    ("Win", &["windows"]),
    ("Linux", &["linux"]),
    ("GTK", &["gtk"]),
    ("Qt", &["qt"]),
    ("Dart/Flut", &["dart", "flutter"]),
];

/// Distinct non-amber category hue per workspace area (`Series2` amber is strictly reserved for
/// hatched `L1 Prototype` tiles).
pub const fn area_color_slot(area: &str) -> ChartColorSlot {
    match area.as_bytes() {
        b"core" => ChartColorSlot::Series4,      // rose
        b"modules" => ChartColorSlot::Series1,   // emerald
        b"framework" => ChartColorSlot::Series0, // sky / teal
        b"hosts" => ChartColorSlot::Series3,     // violet
        b"backends" => ChartColorSlot::Series5,  // slate / indigo
        b"tools" => ChartColorSlot::Series0,     // sky
        b"examples" => ChartColorSlot::Series3,  // violet
        _ => ChartColorSlot::Series5,
    }
}

/// Human-readable area title.
pub const fn area_label(area: &str) -> &'static str {
    match area.as_bytes() {
        b"core" => "Core",
        b"modules" => "Capability Modules",
        b"framework" => "Framework",
        b"hosts" => "Hosts",
        b"backends" => "Backends",
        b"tools" => "Tools",
        b"examples" => "Examples",
        _ => "Other",
    }
}

/// Human-readable module category title.
pub const fn module_category_label(cat: &str) -> &'static str {
    match cat.as_bytes() {
        b"os-service" => "OS Service",
        b"media" => "Media",
        b"graphics" => "Graphics",
        b"input" => "Input",
        b"layout" => "Layout",
        b"ui-primitive" => "UI Primitive",
        b"web-interop" => "Web Interop",
        b"devtools" => "DevTools",
        b"storage" => "Storage",
        b"system" => "System",
        _ => "Other",
    }
}

/// Returns `(l0_pct, l1_pct, l2_plus_pct)` rounded cleanly for KPI display.
pub fn readiness_percentages() -> (f64, f64, f64) {
    let total = PROGRESS_TRACKED_DIRS.max(1) as f64;
    let l0 = PROGRESS_LEVEL_COUNTS[0] as f64 / total * 100.0;
    let l1 = PROGRESS_LEVEL_COUNTS[1] as f64 / total * 100.0;
    let l2_plus = (PROGRESS_LEVEL_COUNTS[2] + PROGRESS_LEVEL_COUNTS[3] + PROGRESS_LEVEL_COUNTS[4])
        as f64
        / total
        * 100.0;
    (l0, l1, l2_plus)
}

/// Formats a line count concisely (`1.0M LOC`, `12.4k LOC`, `840 LOC`).
pub fn format_loc_u64(loc: u64) -> String {
    if loc >= 1_000_000 {
        format!("{:.2}M LOC", loc as f64 / 1_000_000.0)
    } else if loc >= 10_000 {
        format!("{:.1}k LOC", loc as f64 / 1000.0)
    } else if loc >= 1_000 {
        format!("{:.2}k LOC", loc as f64 / 1000.0)
    } else {
        format!("{loc} LOC")
    }
}

/// Formats a `u32` line count concisely (`12.4k LOC`, `840 LOC`).
pub fn format_loc(loc: u32) -> String {
    format_loc_u64(u64::from(loc))
}

/// Builds the horizontal segmented L0–L4 readiness `StackedBar` `ChartSpec`.
pub fn build_readiness_stacked_spec() -> ChartSpec {
    let total = PROGRESS_TRACKED_DIRS.max(1) as f32;
    let l2_pct = (PROGRESS_LEVEL_COUNTS[2] as f32 / total) * 100.0;
    let l1_pct = (PROGRESS_LEVEL_COUNTS[1] as f32 / total) * 100.0;
    let l0_pct = (PROGRESS_LEVEL_COUNTS[0] as f32 / total) * 100.0;
    let l3_l4_pct =
        ((PROGRESS_LEVEL_COUNTS[3] + PROGRESS_LEVEL_COUNTS[4]) as f32 / total) * 100.0;

    ChartSpec::stacked_bar()
        .horizontal(true)
        .show_axes(true)
        .show_grid(false)
        .show_legend(true)
        .y_format(AxisFormat::Percent)
        .y_bounds(Some(0.0), Some(100.0))
        .x_labels(["Maturity"])
        .series(ChartSeries::from_ys(
            format!("L2 Working ({})", PROGRESS_LEVEL_COUNTS[2]),
            ChartColorSlot::Series1,
            [l2_pct],
        ))
        .series(ChartSeries::from_ys(
            format!("L1 Prototype ({})", PROGRESS_LEVEL_COUNTS[1]),
            ChartColorSlot::Series2,
            [l1_pct],
        ))
        .series(ChartSeries::from_ys(
            format!("L0 Stub ({})", PROGRESS_LEVEL_COUNTS[0]),
            ChartColorSlot::Series5,
            [l0_pct],
        ))
        .series(ChartSeries::from_ys(
            format!(
                "L3-L4 ({})",
                PROGRESS_LEVEL_COUNTS[3] + PROGRESS_LEVEL_COUNTS[4]
            ),
            ChartColorSlot::Series0,
            [l3_l4_pct],
        ))
}

/// Builds the **L2+ Maturity Over Time (%)** area `ChartSpec` with explicit Y-axis (`0%..100%`)
/// and clean short dates (`Nov 25`, `Nov 27`, ...).
pub fn build_maturity_trend_spec() -> ChartSpec {
    let x_labels: Vec<String> = PROGRESS_HISTORY
        .iter()
        .map(|h| h.short_date.to_owned())
        .collect();
    let l2_pts: Vec<ChartPoint> = PROGRESS_HISTORY
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let pct = if h.audited_total > 0 {
                ((h.l2 + h.l3 + h.l4) as f32 / h.audited_total as f32) * 100.0
            } else {
                0.0
            };
            ChartPoint::new(i as f32, pct).with_label(h.short_date)
        })
        .collect();
    let ui_t1_pts: Vec<ChartPoint> = PROGRESS_HISTORY
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let pct = if h.ui_t1_total > 0 {
                (h.ui_t1_done as f32 / h.ui_t1_total as f32) * 100.0
            } else {
                0.0
            };
            ChartPoint::new(i as f32, pct).with_label(h.short_date)
        })
        .collect();

    ChartSpec::area()
        .show_axes(true)
        .show_grid(true)
        .show_legend(true)
        .y_scale(AxisScale::Linear)
        .y_format(AxisFormat::Percent)
        .y_bounds(Some(0.0), Some(100.0))
        .x_labels(x_labels)
        .series(
            ChartSeries::new("L2+ Core %", ChartColorSlot::Series1)
                .points(l2_pts)
                .area_fill(true),
        )
        .series(
            ChartSeries::new("UI Tier-1 %", ChartColorSlot::Series0)
                .points(ui_t1_pts)
                .dashed(true),
        )
        .reference_line(
            ChartReferenceLine::y_threshold(100.0, "100% L2+")
                .color_slot(ChartColorSlot::Threshold),
        )
}

/// Builds the **Codebase Growth (Source LOC)** area `ChartSpec` from exact non-blank,
/// non-generated source line counts across `packages/`, `hosts/`, and `examples/`.
pub fn build_growth_trend_spec() -> ChartSpec {
    let x_labels: Vec<String> = PROGRESS_HISTORY
        .iter()
        .map(|h| h.short_date.to_owned())
        .collect();
    let loc_pts: Vec<ChartPoint> = PROGRESS_HISTORY
        .iter()
        .enumerate()
        .map(|(i, h)| ChartPoint::new(i as f32, h.source_loc as f32).with_label(h.short_date))
        .collect();

    ChartSpec::area()
        .show_axes(true)
        .show_grid(true)
        .show_legend(true)
        .y_scale(AxisScale::Linear)
        .y_format(AxisFormat::Number)
        .y_bounds(Some(0.0), None)
        .x_labels(x_labels)
        .series(
            ChartSeries::new("Source LOC", ChartColorSlot::Series3)
                .points(loc_pts)
                .area_fill(true),
        )
}

/// Returns the ordered `(area_key, area_title, packages)` groups matching [`build_treemap_spec`].
pub fn treemap_groups(
    area_filter: Option<&str>,
) -> Vec<(&'static str, &'static str, Vec<&'static EmbeddedPackageEntry>)> {
    let mut groups = Vec::new();
    for &(area_key, area_title) in PROGRESS_AREAS {
        if area_filter.is_some_and(|f| f != area_key) {
            continue;
        }
        let entries: Vec<&'static EmbeddedPackageEntry> = PROGRESS_PACKAGES
            .iter()
            .filter(|p| p.area == area_key)
            .collect();
        if !entries.is_empty() {
            groups.push((area_key, area_title, entries));
        }
    }
    groups
}

/// Maps a `(area, id)` package key to its [`ChartSelection`] coordinates in [`build_treemap_spec`].
pub fn find_treemap_selection(
    area_filter: Option<&str>,
    area: &str,
    id: &str,
) -> Option<ChartSelection> {
    for (gi, (area_key, _, entries)) in treemap_groups(area_filter).into_iter().enumerate() {
        if area_key != area {
            continue;
        }
        if let Some(ii) = entries.iter().position(|p| p.id == id) {
            return Some(ChartSelection::new(gi as u16, ii as u16));
        }
    }
    None
}

/// Resolves a [`ChartSelection`] emitted by the treemap back to its [`EmbeddedPackageEntry`].
pub fn resolve_treemap_selection(
    area_filter: Option<&str>,
    selection: ChartSelection,
) -> Option<&'static EmbeddedPackageEntry> {
    let groups = treemap_groups(area_filter);
    groups
        .get(usize::from(selection.group_idx))
        .and_then(|(_, _, entries)| entries.get(usize::from(selection.item_idx)).copied())
}

/// Builds the hierarchical squarified treemap `ChartSpec` across all tracked packages (or one
/// filtered area), reserving `Series2` amber + diagonal hatching exclusively for `L1 Prototype`.
pub fn build_treemap_spec(weighting: TreemapWeighting, area_filter: Option<&str>) -> ChartSpec {
    let mut spec = ChartSpec::treemap().weighting(weighting);
    for (area_key, area_title, entries) in treemap_groups(area_filter) {
        let group_slot = area_color_slot(area_key);
        let items: Vec<ChartTreemapItem> = entries
            .into_iter()
            .map(|p| {
                let is_l1 = p.level == "L1";
                let is_l0 = p.level == "L0";
                let slot = if is_l1 {
                    ChartColorSlot::Series2
                } else if is_l0 {
                    ChartColorSlot::Series5
                } else {
                    group_slot
                };
                ChartTreemapItem::new(p.id, p.loc.max(1) as f32, slot)
                    .detail(format!("{} · {}", p.level, format_loc(p.loc)))
                    .hatched(is_l1 || is_l0)
            })
            .collect();
        spec = spec.treemap_group(
            ChartTreemapGroup::new(format!("{area_title} ({})", items.len()), group_slot)
                .items(items),
        );
    }
    spec
}
