//! Full Per-Module Capability & Platform Matrix rendered via semantic `nativeview_ui::Table` listing
//! every single capability module individually with search, category, and level filters.

use nativeview_dioxus::prelude::*;
use nativeview_docs::use_docs_state;
use nativeview_ui::{
    Badge, BadgeVariant, Input, Table, TableAlign, TableBody, TableCell, TableHead,
    TableHeaderCell, TableRow, accent_indicator, with_subtle_nav_states,
};

use super::data::{
    EmbeddedModuleEntry, MATRIX_LEAF_COLUMNS, PROGRESS_MODULES, module_category_label,
};
use crate::site::contains_ascii_ci;

const MODULE_CATEGORY_FILTERS: &[(&str, &str)] = &[
    ("os-service", "OS Services"),
    ("media", "Media"),
    ("graphics", "Graphics"),
    ("ui-primitive", "UI Primitives"),
    ("web-interop", "Web Interop"),
    ("system", "System & Layout"),
];

fn category_matches(cat: &str, filter: &str) -> bool {
    match filter {
        "system" => matches!(cat, "system" | "layout" | "input" | "devtools" | "storage"),
        other => cat == other,
    }
}

fn leaf_cell_status(entry: &EmbeddedModuleEntry, keys: &[&str]) -> (&'static str, u8) {
    let mut best = 0u8; // 0 = absent, 1 = stub, 2 = cross-verified, 3 = verified
    for &(k, status) in entry.leaves {
        if keys.contains(&k) {
            let rank = match status {
                "verified" => 3,
                "cross-verified" => 2,
                _ => 1,
            };
            if rank > best {
                best = rank;
            }
        }
    }
    match best {
        3 => ("✓", 3),
        2 => ("◐", 2),
        1 => ("○", 1),
        _ => ("—", 0),
    }
}

#[component]
pub fn ModuleMatrixSection() -> Element {
    let state = use_docs_state();
    let theme = state.read().theme();

    let mut search = use_signal(String::new);
    let mut category_filter = use_signal(|| Option::<&'static str>::None);
    let mut level_filter = use_signal(|| Option::<&'static str>::None);

    let search_val = search();
    let q = search_val.trim();
    let active_cat = category_filter();
    let active_lvl = level_filter();

    let rows: Vec<&'static EmbeddedModuleEntry> = PROGRESS_MODULES
        .iter()
        .filter(|m| active_cat.is_none_or(|c| category_matches(m.category, c)))
        .filter(|m| active_lvl.is_none_or(|l| m.level == l))
        .filter(|m| {
            if q.is_empty() {
                return true;
            }
            contains_ascii_ci(m.id, q)
                || contains_ascii_ci(m.summary, q)
                || contains_ascii_ci(m.category, q)
                || m.leaves.iter().any(|&(leaf, _)| contains_ascii_ci(leaf, q))
                || m.gaps.iter().any(|g| contains_ascii_ci(g, q))
        })
        .collect();

    rsx! {
        view {
            test_id: "progress-module-matrix-section",
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(14.0)
                .padding(20.0)
                .radius(14.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default),

            // Header + legend
            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::FlexEnd)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(10.0),
                view {
                    nv_style: TypedStyle::new().flex_col().gap(3.0),
                    text {
                        nv_style: TypedStyle::new().font_size(16.0).font_weight(700).color(theme.text.primary),
                        "Per-Module Capability & Platform Matrix ({rows.len()} / {PROGRESS_MODULES.len()} Modules)"
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                        "Every capability module under packages/modules/* listed individually. ✓ Verified live · ◐ Cross-verified · ○ Stub · — N/A or planned."
                    }
                }
                view {
                    nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0),
                    for (lid, llabel, lval) in [("all", "All Levels", None), ("l2", "L2", Some("L2")), ("l1", "L1", Some("L1"))] {
                        {
                            let sel = active_lvl == lval;
                            let bg = if sel { theme.status.accent.subtle } else { theme.surface.subtle };
                            let fg = if sel { theme.text.link } else { theme.text.secondary };
                            let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                            rsx! {
                                pressable {
                                    key: "mod-lvl-{lid}",
                                    test_id: "module-level-{lid}",
                                    accessibility_role: "button",
                                    "aria-pressed": if sel { "true" } else { "false" },
                                    nv_style: with_subtle_nav_states(
                                        TypedStyle::new().flex_shrink(0.0).padding_xy(9.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                        &theme,
                                        sel,
                                    ),
                                    onpress: move |_| level_filter.set(lval),
                                    text {
                                        nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                        "{llabel}"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Search input + category pills
            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(10.0),
                view {
                    nv_style: TypedStyle::new().min_width_px(220.0).max_width_px(320.0).flex_grow(1.0),
                    Input {
                        test_id: Some("module-matrix-search".to_string()),
                        value: search(),
                        placeholder: Some("Filter modules, leaves, or gaps...".to_string()),
                        on_change: move |v: String| search.set(v),
                    }
                }
                view {
                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                    {
                        let sel = active_cat.is_none();
                        let bg = if sel { theme.status.accent.subtle } else { theme.surface.subtle };
                        let fg = if sel { theme.text.link } else { theme.text.secondary };
                        let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                        rsx! {
                            pressable {
                                test_id: "module-cat-all",
                                accessibility_role: "button",
                                "aria-pressed": if sel { "true" } else { "false" },
                                nv_style: with_subtle_nav_states(
                                    TypedStyle::new().flex_shrink(0.0).padding_xy(9.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                    &theme,
                                    sel,
                                ),
                                onpress: move |_| category_filter.set(None),
                                text {
                                    nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                    "All"
                                }
                            }
                        }
                    }
                    for &(cid, clabel) in MODULE_CATEGORY_FILTERS {
                        {
                            let sel = active_cat == Some(cid);
                            let bg = if sel { theme.status.accent.subtle } else { theme.surface.subtle };
                            let fg = if sel { theme.text.link } else { theme.text.secondary };
                            let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                            rsx! {
                                pressable {
                                    key: "mod-cat-{cid}",
                                    test_id: "module-cat-{cid}",
                                    accessibility_role: "button",
                                    "aria-pressed": if sel { "true" } else { "false" },
                                    nv_style: with_subtle_nav_states(
                                        TypedStyle::new().flex_shrink(0.0).padding_xy(9.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                        &theme,
                                        sel,
                                    ),
                                    onpress: move |_| category_filter.set(Some(cid)),
                                    text {
                                        nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                        "{clabel}"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Semantic nativeview_ui::Table
            Table {
                test_id: Some("progress-modules-table".to_string()),
                dense: true,
                striped: true,
                aria_label: Some("All 30 capability modules and platform leaf verification status".to_string()),
                TableHead {
                    TableRow {
                        TableHeaderCell { "Module" }
                        TableHeaderCell { align: TableAlign::Center, "Level" }
                        TableHeaderCell { align: TableAlign::Center, "Direct-FFI" }
                        for &(col_label, _) in MATRIX_LEAF_COLUMNS {
                            TableHeaderCell { key: "col-{col_label}", align: TableAlign::Center, "{col_label}" }
                        }
                        TableHeaderCell { "Example" }
                        TableHeaderCell { "Known Gaps" }
                    }
                }
                TableBody {
                    for m in rows {
                        {
                            let level_var = if m.level == "L2" || m.level == "L3" || m.level == "L4" {
                                BadgeVariant::Success
                            } else if m.level == "L1" {
                                BadgeVariant::Warning
                            } else {
                                BadgeVariant::Neutral
                            };
                            let ffi_label = match (m.direct_spec, m.interface_id) {
                                (true, Some(id)) => id.to_string(),
                                (true, None) => "Yes".to_string(),
                                (false, _) => "Table".to_string(),
                            };
                            let ex_label = if m.example_platforms.is_empty() {
                                "—".to_string()
                            } else {
                                m.example_platforms.join(", ")
                            };
                            let gap_label = match m.gaps {
                                [] => "None".to_string(),
                                [only] => (*only).to_string(),
                                [first, rest @ ..] => format!("{first} (+{})", rest.len()),
                            };
                            rsx! {
                                TableRow {
                                    key: "mod-row-{m.id}",
                                    test_id: Some(format!("module-row-{}", m.id)),
                                    TableCell {
                                        view {
                                            nv_style: TypedStyle::new().flex_col().gap(2.0),
                                            text {
                                                nv_style: TypedStyle::new().font_size(12.0).font_weight(700).font_family(theme.typography.code.family.css()).color(theme.text.primary),
                                                "{m.id}"
                                            }
                                            text {
                                                nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary),
                                                "{module_category_label(m.category)}"
                                            }
                                        }
                                    }
                                    TableCell {
                                        align: Some(TableAlign::Center),
                                        Badge { label: m.level.to_string(), variant: level_var }
                                    }
                                    TableCell {
                                        align: Some(TableAlign::Center),
                                        text {
                                            nv_style: TypedStyle::new().font_size(11.0).font_family(theme.typography.code.family.css()).color(if m.direct_spec { theme.text.link } else { theme.text.secondary }),
                                            "{ffi_label}"
                                        }
                                    }
                                    for &(col_label, keys) in MATRIX_LEAF_COLUMNS {
                                        {
                                            let (glyph, rank) = leaf_cell_status(m, keys);
                                            let color = match rank {
                                                3 => theme.status.success.text,
                                                2 => theme.status.info.text,
                                                1 => theme.status.warning.text,
                                                _ => theme.text.secondary,
                                            };
                                            rsx! {
                                                TableCell {
                                                    key: "leaf-{m.id}-{col_label}",
                                                    align: Some(TableAlign::Center),
                                                    text {
                                                        nv_style: TypedStyle::new().font_size(12.0).font_weight(700).color(color),
                                                        "{glyph}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    TableCell {
                                        text {
                                            nv_style: TypedStyle::new().font_size(11.0).font_family(theme.typography.code.family.css()).color(theme.text.secondary),
                                            "{ex_label}"
                                        }
                                    }
                                    TableCell {
                                        text {
                                            nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary).line_height_ratio(1.4),
                                            "{gap_label}"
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
