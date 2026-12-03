//! Hierarchical Squarified Treemap section for `/progress` with interactive weighting toggle
//! (`Balanced √LOC | Equal Weight | Raw LOC`), area filters, and selected-package detail drawer.

use nve_charts::TreemapWeighting;
use nve_dioxus::prelude::*;
use nve_docs::use_docs_state;
use nve_ui::{
    Badge, BadgeVariant, ChartView, Separator, accent_indicator, with_subtle_nav_states,
};

use super::data::{
    EmbeddedPackageEntry, PROGRESS_AREAS, PROGRESS_PACKAGES, area_label, build_treemap_spec,
    format_loc,
};

#[component]
pub fn TreemapSection() -> Element {
    let state = use_docs_state();
    let theme = state.read().theme();

    let mut weighting = use_signal(|| TreemapWeighting::Sqrt);
    let mut area_filter = use_signal(|| Option::<&'static str>::None);
    let mut selected_pkg = use_signal(|| {
        PROGRESS_PACKAGES
            .first()
            .map(|p| (p.area, p.id))
            .unwrap_or(("core", "abi"))
    });

    let active_weight = weighting();
    let active_area = area_filter();
    let (sel_area, sel_id) = selected_pkg();

    let treemap_spec = build_treemap_spec(active_weight, active_area);
    let visible_packages: Vec<&'static EmbeddedPackageEntry> = PROGRESS_PACKAGES
        .iter()
        .filter(|p| active_area.is_none_or(|a| p.area == a))
        .collect();
    let selected_entry = visible_packages
        .iter()
        .copied()
        .find(|p| p.area == sel_area && p.id == sel_id)
        .or_else(|| visible_packages.first().copied());

    let weight_options: [(&'static str, &'static str, TreemapWeighting); 3] = [
        ("sqrt", "Balanced √LOC", TreemapWeighting::Sqrt),
        ("equal", "Equal Weight", TreemapWeighting::Equal),
        ("raw", "Raw LOC", TreemapWeighting::Raw),
    ];

    let treemap_style = TypedStyle::new()
        .width_px(1100.0)
        .max_width_pct(100.0)
        .height_px(440.0)
        .radius(10.0)
        .border(1.0, theme.border.default)
        .overflow_mode(Overflow::Hidden)
        .at(MediaQuery::max_width(959), RowPatch::new().height_px(300.0));

    let level_badge_variant = |level: &str| match level {
        "L2" | "L3" | "L4" => BadgeVariant::Success,
        "L1" => BadgeVariant::Warning,
        _ => BadgeVariant::Neutral,
    };

    rsx! {
        view {
            test_id: "progress-treemap-section",
            nve_style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(16.0)
                .padding(20.0)
                .radius(14.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default),

            // Header + weighting toggle
            view {
                nve_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(12.0),
                view {
                    nve_style: TypedStyle::new().flex_col().gap(3.0),
                    text {
                        nve_style: TypedStyle::new().font_size(16.0).font_weight(700).color(theme.text.primary),
                        "Workspace Architecture Treemap ({visible_packages.len()} Tracked Packages)"
                    }
                    text {
                        nve_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                        "Real non-generated source LOC per directory. Amber hatched tiles uniquely mark L1 Prototype packages."
                    }
                }
                view {
                    test_id: "treemap-weighting-toggle",
                    nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                    for (wid, wlabel, mode) in weight_options {
                        {
                            let sel = active_weight == mode;
                            let bg = if sel { theme.status.accent.subtle } else { theme.surface.subtle };
                            let fg = if sel { theme.text.link } else { theme.text.secondary };
                            let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                            rsx! {
                                pressable {
                                    key: "tm-weight-{wid}",
                                    test_id: "treemap-weight-{wid}",
                                    accessibility_role: "button",
                                    "aria-pressed": if sel { "true" } else { "false" },
                                    nve_style: with_subtle_nav_states(
                                        TypedStyle::new()
                                            .flex_shrink(0.0)
                                            .padding_xy(10.0, 5.0)
                                            .radius(7.0)
                                            .bg(bg)
                                            .border(1.0, bc),
                                        &theme,
                                        sel,
                                    ),
                                    onpress: move |_| weighting.set(mode),
                                    text {
                                        nve_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                        "{wlabel}"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Area filter pills
            view {
                test_id: "treemap-area-filters",
                nve_style: TypedStyle::new().width_pct(100.0).flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                {
                    let sel = active_area.is_none();
                    let bg = if sel { theme.status.accent.subtle } else { theme.surface.subtle };
                    let fg = if sel { theme.text.link } else { theme.text.secondary };
                    let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                    rsx! {
                        pressable {
                            test_id: "treemap-area-all",
                            accessibility_role: "button",
                            "aria-pressed": if sel { "true" } else { "false" },
                            nve_style: with_subtle_nav_states(
                                TypedStyle::new().flex_shrink(0.0).padding_xy(10.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                &theme,
                                sel,
                            ),
                            onpress: move |_| area_filter.set(None),
                            text {
                                nve_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                "All ({PROGRESS_PACKAGES.len()})"
                            }
                        }
                    }
                }
                for &(area_key, area_title) in PROGRESS_AREAS {
                    {
                        let count = PROGRESS_PACKAGES.iter().filter(|p| p.area == area_key).count();
                        let sel = active_area == Some(area_key);
                        let bg = if sel { theme.status.accent.subtle } else { theme.surface.subtle };
                        let fg = if sel { theme.text.link } else { theme.text.secondary };
                        let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                        rsx! {
                            pressable {
                                key: "tm-area-{area_key}",
                                test_id: "treemap-area-{area_key}",
                                accessibility_role: "button",
                                "aria-pressed": if sel { "true" } else { "false" },
                                nve_style: with_subtle_nav_states(
                                    TypedStyle::new().flex_shrink(0.0).padding_xy(10.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                    &theme,
                                    sel,
                                ),
                                onpress: move |_| area_filter.set(Some(area_key)),
                                text {
                                    nve_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                    "{area_title} ({count})"
                                }
                            }
                        }
                    }
                }
            }

            // L4 nve-charts Squarified Treemap
            ChartView {
                test_id: Some("progress-treemap-chart".to_string()),
                spec: treemap_spec,
                title: Some("Workspace Package Maturity Treemap".to_string()),
                aria_label: Some("Hierarchical squarified treemap of all tracked packages sized by source LOC".to_string()),
                nve_style: Some(treemap_style),
            }

            // Selected-item detail drawer + interactive package inspector chips
            if let Some(pkg) = selected_entry {
                view {
                    test_id: "treemap-detail-drawer",
                    nve_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(10.0)
                        .padding(16.0)
                        .radius(10.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default),
                    view {
                        nve_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                        view {
                            nve_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0),
                            text {
                                nve_style: TypedStyle::new().font_size(14.0).font_weight(700).font_family(theme.typography.code.family.css()).color(theme.text.primary),
                                "{pkg.area}/{pkg.id}"
                            }
                            Badge {
                                label: pkg.level.to_string(),
                                variant: level_badge_variant(pkg.level),
                            }
                            Badge {
                                label: format_loc(pkg.loc),
                                variant: BadgeVariant::Neutral,
                            }
                            Badge {
                                label: pkg.disposition.to_string(),
                                variant: BadgeVariant::Accent,
                            }
                        }
                        text {
                            nve_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                            "Area: {area_label(pkg.area)}"
                        }
                    }
                    text {
                        nve_style: TypedStyle::new().font_size(13.0).color(theme.text.primary).line_height_ratio(1.5),
                        "{pkg.summary}"
                    }
                    if !pkg.gaps.is_empty() {
                        view {
                            nve_style: TypedStyle::new().flex_col().gap(4.0),
                            text {
                                nve_style: TypedStyle::new().font_size(12.0).font_weight(700).color(theme.status.warning.text),
                                "Known Gaps:"
                            }
                            for (gi, gap) in pkg.gaps.iter().enumerate() {
                                text {
                                    key: "pkg-gap-{gi}",
                                    nve_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary).line_height_ratio(1.45),
                                    "• {gap}"
                                }
                            }
                        }
                    }
                }
            }

            Separator {}

            // Compact clickable package selector chips to inspect any package in the detail drawer
            view {
                nve_style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0),
                text {
                    nve_style: TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.secondary),
                    "Inspect Package Details (click any package):"
                }
                view {
                    test_id: "treemap-pkg-chips",
                    nve_style: TypedStyle::new().width_pct(100.0).flex_row().flex_wrap(FlexWrap::Wrap).gap(5.0),
                    for pkg in &visible_packages {
                        {
                            let is_sel = selected_entry.is_some_and(|s| s.area == pkg.area && s.id == pkg.id);
                            let is_l1 = pkg.level == "L1";
                            let bg = if is_sel {
                                theme.status.accent.subtle
                            } else if is_l1 {
                                theme.status.warning.subtle
                            } else {
                                theme.surface.subtle
                            };
                            let fg = if is_sel {
                                theme.text.link
                            } else if is_l1 {
                                theme.status.warning.text
                            } else {
                                theme.text.secondary
                            };
                            let bc = if is_sel {
                                accent_indicator(&theme)
                            } else if is_l1 {
                                theme.status.warning.border
                            } else {
                                theme.border.default
                            };
                            let area = pkg.area;
                            let id = pkg.id;
                            rsx! {
                                pressable {
                                    key: "chip-{area}-{id}",
                                    test_id: "treemap-chip-{area}-{id}",
                                    accessibility_role: "button",
                                    "aria-pressed": if is_sel { "true" } else { "false" },
                                    nve_style: with_subtle_nav_states(
                                        TypedStyle::new().flex_shrink(0.0).padding_xy(7.0, 3.0).radius(6.0).bg(bg).border(1.0, bc),
                                        &theme,
                                        is_sel,
                                    ),
                                    onpress: move |_| selected_pkg.set((area, id)),
                                    text {
                                        nve_style: TypedStyle::new().font_size(11.0).font_family(theme.typography.code.family.css()).color(fg),
                                        "{id} ({pkg.level})"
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
