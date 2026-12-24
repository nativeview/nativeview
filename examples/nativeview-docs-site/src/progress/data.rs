//! Fetched (browser) / build-time-embedded (native hosts and WASM guests) `docs/progress.json` &
//! `docs/progress-history.jsonl` dataset store plus shared `nativeview-charts` `ChartSpec`
//! builders for `/progress` and landing teasers.

use std::sync::{Arc, OnceLock, RwLock};

use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartPoint, ChartReferenceLine, ChartSelection,
    ChartSeries, ChartSpec, ChartTreemapGroup, ChartTreemapItem, TreemapWeighting,
};
use nativeview_reactive::SharedSignal;

pub use super::codec::{
    ArchTrap, ModuleEntry, PackageEntry, ProgressDataError, ProgressDataset, ProgressHistoryPoint,
    UiItem, UiTier,
};

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
include!(concat!(env!("OUT_DIR"), "/embedded_progress.generated.rs"));

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
fn build_embedded_dataset() -> ProgressDataset {
    ProgressDataset {
        updated: PROGRESS_UPDATED.to_owned(),
        tracked_dirs: PROGRESS_TRACKED_DIRS,
        cargo_crates: PROGRESS_CARGO_CRATES,
        total_loc: PROGRESS_TOTAL_LOC,
        module_count: PROGRESS_MODULE_COUNT,
        host_count: PROGRESS_HOST_COUNT,
        direct_spec_modules: PROGRESS_DIRECT_SPEC_MODULES,
        verified_leaves: PROGRESS_VERIFIED_LEAVES,
        cross_verified_leaves: PROGRESS_CROSS_VERIFIED_LEAVES,
        stub_leaves: PROGRESS_STUB_LEAVES,
        level_counts: PROGRESS_LEVEL_COUNTS,
        packages: PROGRESS_PACKAGES
            .iter()
            .map(|p| PackageEntry {
                area: p.area.to_owned(),
                id: p.id.to_owned(),
                level: p.level.to_owned(),
                disposition: p.disposition.to_owned(),
                summary: p.summary.to_owned(),
                gaps: p.gaps.iter().map(|&g| g.to_owned()).collect(),
                loc: p.loc,
            })
            .collect(),
        modules: PROGRESS_MODULES
            .iter()
            .map(|m| ModuleEntry {
                id: m.id.to_owned(),
                category: m.category.to_owned(),
                level: m.level.to_owned(),
                direct_spec: m.direct_spec,
                leaves: m
                    .leaves
                    .iter()
                    .map(|&(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
                example_platforms: m.example_platforms.iter().map(|&s| s.to_owned()).collect(),
                disposition: m.disposition.to_owned(),
                summary: m.summary.to_owned(),
                gaps: m.gaps.iter().map(|&g| g.to_owned()).collect(),
                loc: m.loc,
            })
            .collect(),
        history: PROGRESS_HISTORY
            .iter()
            .map(|h| ProgressHistoryPoint {
                date: h.date.to_owned(),
                short_date: h.short_date.to_owned(),
                tracked_dirs: h.tracked_dirs,
                crates: h.crates,
                modules: h.modules,
                hosts: h.hosts,
                source_loc: h.source_loc,
                audited_total: h.audited_total,
                l0: h.l0,
                l1: h.l1,
                l2: h.l2,
                l3: h.l3,
                l4: h.l4,
                ui_t1_done: h.ui_t1_done,
                ui_t1_total: h.ui_t1_total,
                ui_t2_done: h.ui_t2_done,
                ui_t2_total: h.ui_t2_total,
            })
            .collect(),
        ui_tiers: PROGRESS_UI_TIERS
            .iter()
            .map(|t| UiTier {
                tier: t.tier,
                name: t.name.to_owned(),
                description: t.description.to_owned(),
                done: t.done,
                partial: t.partial,
                missing: t.missing,
                planned: t.planned,
                total: t.total,
                items: t
                    .items
                    .iter()
                    .map(|i| UiItem {
                        section: i.section.to_owned(),
                        id: i.id.to_owned(),
                        name: i.name.to_owned(),
                        status: i.status.to_owned(),
                        evidence: i.evidence.to_owned(),
                        edge_cases: i.edge_cases.to_owned(),
                    })
                    .collect(),
            })
            .collect(),
        traps: PROGRESS_TRAPS
            .iter()
            .map(|t| ArchTrap {
                id: t.id,
                name: t.name.to_owned(),
                position: t.position.to_owned(),
                summary: t.summary.to_owned(),
            })
            .collect(),
        deferred: PROGRESS_DEFERRED
            .iter()
            .map(|&(id, reason)| (id.to_owned(), reason.to_owned()))
            .collect(),
    }
}

static PROGRESS_STORE: OnceLock<RwLock<Option<Arc<ProgressDataset>>>> = OnceLock::new();
static PROGRESS_REV: OnceLock<SharedSignal<u64>> = OnceLock::new();

fn store_lock() -> &'static RwLock<Option<Arc<ProgressDataset>>> {
    PROGRESS_STORE.get_or_init(|| {
        #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
        {
            RwLock::new(Some(Arc::new(build_embedded_dataset())))
        }
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            RwLock::new(None)
        }
    })
}

/// Reactive revision signal bumped whenever [`install_progress_dataset_bytes`] installs fresh data.
pub fn progress_data_rev() -> SharedSignal<u64> {
    PROGRESS_REV.get_or_init(|| SharedSignal::new(0)).clone()
}

/// Returns `true` when the progress dataset is loaded (always `true` on native/SSR).
pub fn is_progress_dataset_loaded() -> bool {
    store_lock()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

/// Returns the active [`ProgressDataset`] (or an empty default while `wasm32` fetches it).
pub fn progress_dataset() -> Arc<ProgressDataset> {
    store_lock()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| Arc::new(ProgressDataset::default()))
}

/// Decodes a binary `data/progress.<h>.nv-data` payload, installs it, and notifies subscribers.
pub fn install_progress_dataset_bytes(bytes: &[u8]) -> Result<(), ProgressDataError> {
    let decoded = Arc::new(ProgressDataset::decode(bytes)?);
    *store_lock().write().unwrap_or_else(|e| e.into_inner()) = Some(decoded);
    progress_data_rev().with_mut(|v| *v = v.wrapping_add(1));
    Ok(())
}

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

/// Platform leaf columns rendered in the full capability module matrix table.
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
        b"core" => ChartColorSlot::Series4,
        b"modules" => ChartColorSlot::Series1,
        b"framework" => ChartColorSlot::Series0,
        b"hosts" => ChartColorSlot::Series3,
        b"backends" => ChartColorSlot::Series5,
        b"tools" => ChartColorSlot::Series0,
        b"examples" => ChartColorSlot::Series3,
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
    let ds = progress_dataset();
    readiness_percentages_for(&ds)
}

pub fn readiness_percentages_for(ds: &ProgressDataset) -> (f64, f64, f64) {
    let total = ds.tracked_dirs.max(1) as f64;
    let l0 = ds.level_counts[0] as f64 / total * 100.0;
    let l1 = ds.level_counts[1] as f64 / total * 100.0;
    let l2_plus =
        (ds.level_counts[2] + ds.level_counts[3] + ds.level_counts[4]) as f64 / total * 100.0;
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
    let ds = progress_dataset();
    let total = ds.tracked_dirs.max(1) as f32;
    let l2_pct = (ds.level_counts[2] as f32 / total) * 100.0;
    let l1_pct = (ds.level_counts[1] as f32 / total) * 100.0;
    let l0_pct = (ds.level_counts[0] as f32 / total) * 100.0;
    let l3_l4_pct = ((ds.level_counts[3] + ds.level_counts[4]) as f32 / total) * 100.0;

    ChartSpec::stacked_bar()
        .horizontal(true)
        .show_axes(true)
        .show_grid(false)
        .show_legend(true)
        .y_format(AxisFormat::Percent)
        .y_bounds(Some(0.0), Some(100.0))
        .x_labels(["Maturity"])
        .series(ChartSeries::from_ys(
            format!("L2 Working ({})", ds.level_counts[2]),
            ChartColorSlot::Series1,
            [l2_pct],
        ))
        .series(ChartSeries::from_ys(
            format!("L1 Prototype ({})", ds.level_counts[1]),
            ChartColorSlot::Series2,
            [l1_pct],
        ))
        .series(ChartSeries::from_ys(
            format!("L0 Stub ({})", ds.level_counts[0]),
            ChartColorSlot::Series5,
            [l0_pct],
        ))
        .series(ChartSeries::from_ys(
            format!("L3-L4 ({})", ds.level_counts[3] + ds.level_counts[4]),
            ChartColorSlot::Series0,
            [l3_l4_pct],
        ))
}

/// Builds the **L2+ Maturity Over Time (%)** area `ChartSpec`.
pub fn build_maturity_trend_spec() -> ChartSpec {
    let ds = progress_dataset();
    let x_labels: Vec<String> = ds.history.iter().map(|h| h.short_date.clone()).collect();
    let l2_pts: Vec<ChartPoint> = ds
        .history
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let pct = if h.audited_total > 0 {
                ((h.l2 + h.l3 + h.l4) as f32 / h.audited_total as f32) * 100.0
            } else {
                0.0
            };
            ChartPoint::new(i as f32, pct).with_label(h.short_date.as_str())
        })
        .collect();
    let ui_t1_pts: Vec<ChartPoint> = ds
        .history
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let pct = if h.ui_t1_total > 0 {
                (h.ui_t1_done as f32 / h.ui_t1_total as f32) * 100.0
            } else {
                0.0
            };
            ChartPoint::new(i as f32, pct).with_label(h.short_date.as_str())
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

/// Builds the **Codebase Growth (Source LOC)** area `ChartSpec`.
pub fn build_growth_trend_spec() -> ChartSpec {
    let ds = progress_dataset();
    let x_labels: Vec<String> = ds.history.iter().map(|h| h.short_date.clone()).collect();
    let loc_pts: Vec<ChartPoint> = ds
        .history
        .iter()
        .enumerate()
        .map(|(i, h)| {
            ChartPoint::new(i as f32, h.source_loc as f32).with_label(h.short_date.as_str())
        })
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
pub fn treemap_groups<'a>(
    ds: &'a ProgressDataset,
    area_filter: Option<&str>,
) -> Vec<(&'static str, &'static str, Vec<&'a PackageEntry>)> {
    let mut groups = Vec::new();
    for &(area_key, area_title) in PROGRESS_AREAS {
        if area_filter.is_some_and(|f| f != area_key) {
            continue;
        }
        let entries: Vec<&'a PackageEntry> = ds
            .packages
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
    ds: &ProgressDataset,
    area_filter: Option<&str>,
    area: &str,
    id: &str,
) -> Option<ChartSelection> {
    for (gi, (area_key, _, entries)) in treemap_groups(ds, area_filter).into_iter().enumerate() {
        if area_key != area {
            continue;
        }
        if let Some(ii) = entries.iter().position(|p| p.id == id) {
            return Some(ChartSelection::new(gi as u16, ii as u16));
        }
    }
    None
}

/// Resolves a [`ChartSelection`] emitted by the treemap back to its `(area, id)` pair.
pub fn resolve_treemap_selection(
    ds: &ProgressDataset,
    area_filter: Option<&str>,
    selection: ChartSelection,
) -> Option<(String, String)> {
    let groups = treemap_groups(ds, area_filter);
    groups
        .get(usize::from(selection.group_idx))
        .and_then(|(_, _, entries)| entries.get(usize::from(selection.item_idx)).copied())
        .map(|p| (p.area.clone(), p.id.clone()))
}

/// Builds the hierarchical squarified treemap `ChartSpec` across all tracked packages.
pub fn build_treemap_spec(weighting: TreemapWeighting, area_filter: Option<&str>) -> ChartSpec {
    let ds = progress_dataset();
    let mut spec = ChartSpec::treemap().weighting(weighting);
    for (area_key, area_title, entries) in treemap_groups(&ds, area_filter) {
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
                ChartTreemapItem::new(p.id.as_str(), p.loc.max(1) as f32, slot)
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
