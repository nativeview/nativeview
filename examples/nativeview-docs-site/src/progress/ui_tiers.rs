//! UI Maturity Tiers 1–3 & 5 Architectural Traps section rendered with `nativeview_ui::Progress`,
//! `nativeview_ui::Disclosure`, `nativeview_ui::Table`, and `nativeview_ui::Badge`.

use nativeview_dioxus::prelude::*;
use nativeview_docs::use_docs_state;
use nativeview_ui::{
    Badge, BadgeVariant, Disclosure, Progress, Table, TableAlign, TableBody, TableCell, TableHead,
    TableHeaderCell, TableRow,
};

use super::data::{PROGRESS_DEFERRED, PROGRESS_TRAPS, PROGRESS_UI_TIERS};

fn status_badge_variant(status: &str) -> BadgeVariant {
    match status {
        "done" | "avoided" => BadgeVariant::Success,
        "partial" | "partially-avoided" => BadgeVariant::Warning,
        "missing" | "action-needed" => BadgeVariant::Danger,
        _ => BadgeVariant::Neutral,
    }
}

fn status_label(status: &str) -> &'static str {
    match status {
        "done" => "Done",
        "partial" => "Partial",
        "missing" => "Missing",
        "planned" => "Planned",
        "avoided" => "Avoided",
        "partially-avoided" => "Partially Avoided",
        "action-needed" => "Action Needed",
        _ => "Unknown",
    }
}

#[component]
pub fn UiMaturitySection() -> Element {
    let state = use_docs_state();
    let theme = state.read().theme();

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(14.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    rsx! {
        view {
            test_id: "progress-ui-maturity-section",
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(20.0),

            // Section header
            view {
                nv_style: TypedStyle::new().flex_col().gap(4.0),
                text {
                    nv_style: TypedStyle::new().font_size(12.0).font_weight(700).color(theme.text.link),
                    "CLEAN-SLATE UI MATURITY INVENTORY"
                }
                view {
                    accessibility_role: "heading",
                    "aria-level": "2",
                    text {
                        nv_style: TypedStyle::new().font_size(22.0).font_weight(800).color(theme.text.primary),
                        "UI Maturity Tiers 1–3 & 5 Architectural Traps"
                    }
                }
            }

            // Tier summary strip (3 cards with nativeview_ui::Progress bars)
            view {
                nv_style: mobile_col_row.clone(),
                for tier in PROGRESS_UI_TIERS {
                    {
                        let pct = if tier.total > 0 {
                            (tier.done as f64 / tier.total as f64) * 100.0
                        } else {
                            0.0
                        };
                        let tint = if tier.tier == 1 {
                            theme.status.success.text
                        } else if tier.tier == 2 {
                            theme.status.info.text
                        } else {
                            theme.status.accent.text
                        };
                        rsx! {
                            view {
                                key: "tier-summary-{tier.tier}",
                                test_id: "ui-tier-card-{tier.tier}",
                                nv_style: TypedStyle::new()
                                    .flex_1()
                                    .min_width_px(0.0)
                                    .flex_col()
                                    .gap(10.0)
                                    .padding(18.0)
                                    .radius(14.0)
                                    .bg(theme.surface.base)
                                    .border(1.0, theme.border.default),
                                view {
                                    nv_style: TypedStyle::new().width_pct(100.0).flex_row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center).gap(8.0),
                                    text {
                                        nv_style: TypedStyle::new().font_size(13.0).font_weight(700).color(theme.text.primary),
                                        "Tier {tier.tier}: {tier.name}"
                                    }
                                    text {
                                        nv_style: TypedStyle::new().font_size(13.0).font_weight(800).font_family(theme.typography.code.family.css()).color(tint),
                                        "{tier.done}/{tier.total} ({pct:.0}%)"
                                    }
                                }
                                Progress {
                                    value: tier.done as f32,
                                    total: tier.total.max(1) as f32,
                                    tint: Some(tint),
                                    accessibility_label: Some(format!("Tier {} completion: {} of {} done", tier.tier, tier.done, tier.total)),
                                }
                                view {
                                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                                    Badge { label: format!("Done: {}", tier.done), variant: BadgeVariant::Success }
                                    Badge { label: format!("Partial: {}", tier.partial), variant: BadgeVariant::Warning }
                                    if tier.missing > 0 {
                                        Badge { label: format!("Missing: {}", tier.missing), variant: BadgeVariant::Danger }
                                    }
                                    if tier.planned > 0 {
                                        Badge { label: format!("Planned: {}", tier.planned), variant: BadgeVariant::Neutral }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Expandable Tier 1, 2, 3 full capability tables via nativeview_ui::Disclosure + nativeview_ui::Table
            view {
                nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(12.0),
                for tier in PROGRESS_UI_TIERS {
                    Disclosure {
                        key: "tier-disc-{tier.tier}",
                        test_id: Some(format!("ui-tier-disclosure-{}", tier.tier)),
                        summary: format!(
                            "Tier {} — {} ({}/{} done, {} partial, {} missing/planned)",
                            tier.tier,
                            tier.name,
                            tier.done,
                            tier.total,
                            tier.partial,
                            tier.missing + tier.planned
                        ),
                        default_open: tier.tier == 1,
                        view {
                            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(10.0).padding_top(8.0),
                            text {
                                nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary).line_height_ratio(1.5),
                                "{tier.description}"
                            }
                            Table {
                                dense: true,
                                striped: true,
                                aria_label: Some(format!("Tier {} capabilities", tier.tier)),
                                TableHead {
                                    TableRow {
                                        TableHeaderCell { "Capability" }
                                        TableHeaderCell { "Section" }
                                        TableHeaderCell { align: TableAlign::Center, "Status" }
                                        TableHeaderCell { "Evidence & Open Gaps" }
                                    }
                                }
                                TableBody {
                                    for item in tier.items {
                                        TableRow {
                                            key: "ui-item-{item.id}",
                                            TableCell {
                                                text {
                                                    nv_style: TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.primary),
                                                    "{item.name}"
                                                }
                                            }
                                            TableCell {
                                                text {
                                                    nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary),
                                                    "{item.section}"
                                                }
                                            }
                                            TableCell {
                                                align: Some(TableAlign::Center),
                                                Badge {
                                                    label: status_label(item.status).to_string(),
                                                    variant: status_badge_variant(item.status),
                                                }
                                            }
                                            TableCell {
                                                text {
                                                    nv_style: TypedStyle::new().font_size(11.0).color(theme.text.secondary).line_height_ratio(1.45),
                                                    "{item.evidence}"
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

            // Deferred Pure-L0 Modules (deleted stubs)
            Disclosure {
                test_id: Some("progress-deferred-disclosure".to_string()),
                summary: format!(
                    "Deferred Pure-L0 Modules ({} deleted stubs — re-introduce only with real OS backends)",
                    PROGRESS_DEFERRED.len()
                ),
                default_open: false,
                view {
                    nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(6.0).padding_top(8.0),
                    for &(id, reason) in PROGRESS_DEFERRED {
                        view {
                            key: "def-{id}",
                            nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::FlexStart).gap(8.0),
                            Badge { label: id.to_string(), variant: BadgeVariant::Neutral }
                            text {
                                nv_style: TypedStyle::new().font_size(12.0).color(theme.text.secondary).line_height_ratio(1.45),
                                "{reason}"
                            }
                        }
                    }
                }
            }
        }
    }
}
