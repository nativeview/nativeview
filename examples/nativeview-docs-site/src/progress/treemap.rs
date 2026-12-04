//! Hierarchical Squarified Treemap section for `/progress` with interactive weighting toggle
//! (`Balanced √LOC | Equal Weight | Raw LOC`), area filters, clickable treemap tiles, and
//! selected-package detail drawer.

use nativeview_charts::{ChartSelection, TreemapWeighting};
use nativeview_dioxus::prelude::*;
use nativeview_docs::use_docs_state;
use nativeview_ui::{
    Badge, BadgeVariant, ChartView, accent_indicator, with_subtle_nav_states,
};

use super::data::{
    EmbeddedPackageEntry, PROGRESS_AREAS, PROGRESS_PACKAGES, area_label, build_treemap_spec,
    find_treemap_selection, format_loc, resolve_treemap_selection,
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
    let selected_coords = selected_entry
        .and_then(|pkg| find_treemap_selection(active_area, pkg.area, pkg.id));

    let weight_options: [(&'static str, &'static str, TreemapWeighting); 3] = [
        ("sqrt", "Balanced √LOC", TreemapWeighting::Sqrt),
        ("equal", "Equal Weight", TreemapWeighting::Equal),
        ("raw", "Raw LOC", TreemapWeighting::Raw),
    ];

    let treemap_style = TypedStyle::new()
        .width_px(1138.0)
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
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(16.0)
                .padding(20.0)
                .radius(14.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default),

            // Header + weighting toggle
            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(12.0),
                view {
                    nv_style: TypedStyle::new().flex_col().gap(3.0),
                    text {
                        nv_style: TypedStyle::new().font_size(16.0).font_weight(700).color(theme.text.primary),
                        "Workspace Architecture Treemap ({visible_packages.len()} Tracked Packages)"
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                        "Real non-generated source LOC per directory. Click any tile to inspect package details. Amber hatched tiles uniquely mark L1 Prototype packages."
                    }
                }
                view {
                    test_id: "treemap-weighting-toggle",
                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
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
                                    nv_style: with_subtle_nav_states(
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
                                        nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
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
                nv_style: TypedStyle::new().width_pct(100.0).flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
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
                            nv_style: with_subtle_nav_states(
                                TypedStyle::new().flex_shrink(0.0).padding_xy(10.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                &theme,
                                sel,
                            ),
                            onpress: move |_| area_filter.set(None),
                            text {
                                nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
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
                                nv_style: with_subtle_nav_states(
                                    TypedStyle::new().flex_shrink(0.0).padding_xy(10.0, 5.0).radius(7.0).bg(bg).border(1.0, bc),
                                    &theme,
                                    sel,
                                ),
                                onpress: move |_| area_filter.set(Some(area_key)),
                                text {
                                    nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(fg),
                                    "{area_title} ({count})"
                                }
                            }
                        }
                    }
                }
            }

            // L4 nativeview-charts Squarified Treemap with clickable tiles
            ChartView {
                test_id: Some("progress-treemap-chart".to_string()),
                spec: treemap_spec,
                title: Some("Workspace Package Maturity Treemap".to_string()),
                aria_label: Some("Hierarchical squarified treemap of all tracked packages sized by source LOC. Select any tile to inspect package details.".to_string()),
                selected: selected_coords,
                on_select: move |sel: ChartSelection| {
                    if let Some(pkg) = resolve_treemap_selection(area_filter(), sel) {
                        selected_pkg.set((pkg.area, pkg.id));
                    }
                },
                nv_style: Some(treemap_style),
            }

            // Selected-item detail drawer
            if let Some(pkg) = selected_entry {
                view {
                    test_id: "treemap-detail-drawer",
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(10.0)
                        .padding(16.0)
                        .radius(10.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default),
                    view {
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                        view {
                            nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0),
                            text {
                                nv_style: TypedStyle::new().font_size(14.0).font_weight(700).font_family(theme.typography.code.family.css()).color(theme.text.primary),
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
                            nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary),
                            "Area: {area_label(pkg.area)}"
                        }
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(13.0).color(theme.text.primary).line_height_ratio(1.5),
                        "{pkg.summary}"
                    }
                    if !pkg.gaps.is_empty() {
                        view {
                            nv_style: TypedStyle::new().flex_col().gap(4.0),
                            text {
                                nv_style: TypedStyle::new().font_size(12.0).font_weight(700).color(theme.status.warning.text),
                                "Known Gaps:"
                            }
                            for (gi, gap) in pkg.gaps.iter().enumerate() {
                                text {
                                    key: "pkg-gap-{gi}",
                                    nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary).line_height_ratio(1.45),
                                    "• {gap}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
