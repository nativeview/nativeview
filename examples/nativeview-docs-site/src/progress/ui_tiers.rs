//! UI Maturity Tiers 1–3 & 5 Architectural Traps section rendered with `nativeview_ui::Progress`,
//! `nativeview_ui::Disclosure`, `nativeview_ui::Table`, and `nativeview_ui::Badge`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::use_docs_state;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    Badge, BadgeVariant, Disclosure, Progress, Table, TableAlign, TableBody, TableCell, TableHead,
    TableHeaderCell, TableRow,
};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use super::data::progress_dataset;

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
pub fn UiMaturitySection() -> impl View {
    let state = use_docs_state();
    let ds = progress_dataset();

    let mobile_col_row = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(14.0)
        .at(MediaQuery::max_width(959), RowPatch::new().flex_col());

    let tier_cards: Vec<AnyView> = ds
        .ui_tiers
        .iter()
        .map(|tier| {
            let tier_num = tier.tier;
            let pct = if tier.total > 0 {
                (tier.done as f64 / tier.total as f64) * 100.0
            } else {
                0.0
            };
            let tint_fn = move || {
                let theme = state.theme();
                if tier_num == 1 {
                    theme.status.success.text
                } else if tier_num == 2 {
                    theme.status.info.text
                } else {
                    theme.status.accent.text
                }
            };
            let missing_badge = (tier.missing > 0).then(|| {
                Badge::new(format!("Missing: {}", tier.missing)).variant(BadgeVariant::Danger)
            });
            let planned_badge = (tier.planned > 0).then(|| {
                Badge::new(format!("Planned: {}", tier.planned)).variant(BadgeVariant::Neutral)
            });

            AnyView::new(
                Node::new()
                    .test_id(format!("ui-tier-card-{}", tier.tier))
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .flex_1()
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(10.0)
                            .padding(18.0)
                            .radius(14.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default)
                    })
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0),
                            )
                            .child(Text(format!("Tier {}: {}", tier.tier, tier.name)).style(
                                move || {
                                    TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(700)
                                        .color(state.theme().text.primary)
                                },
                            ))
                            .child(
                                Text(format!("{}/{} ({pct:.0}%)", tier.done, tier.total)).style(
                                    move || {
                                        let theme = state.theme();
                                        TypedStyle::new()
                                            .font_size(13.0)
                                            .font_weight(800)
                                            .font_family(theme.typography.code.family.css())
                                            .color(tint_fn())
                                    },
                                ),
                            ),
                    )
                    .child(
                        Progress::new()
                            .value(tier.done as f32)
                            .total(tier.total.max(1) as f32)
                            .tint(move || Some(tint_fn()))
                            .accessibility_label(format!(
                                "Tier {} completion: {} of {} done",
                                tier.tier, tier.done, tier.total
                            )),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(6.0),
                            )
                            .child(
                                Badge::new(format!("Done: {}", tier.done))
                                    .variant(BadgeVariant::Success),
                            )
                            .child(
                                Badge::new(format!("Partial: {}", tier.partial))
                                    .variant(BadgeVariant::Warning),
                            )
                            .child(missing_badge)
                            .child(planned_badge),
                    ),
            )
        })
        .collect();

    let tier_disclosures: Vec<AnyView> = ds
        .ui_tiers
        .iter()
        .map(|tier| {
            let summary = format!(
                "Tier {} — {} ({}/{} done, {} partial, {} missing/planned)",
                tier.tier,
                tier.name,
                tier.done,
                tier.total,
                tier.partial,
                tier.missing + tier.planned
            );
            let item_rows: Vec<AnyView> = tier
                .items
                .iter()
                .map(|item| {
                    AnyView::new(TableRow::new().children((
                        TableCell::new().children(Text(item.name.clone()).style(move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(600)
                                .color(state.theme().text.primary)
                        })),
                        TableCell::new().children(Text(item.section.clone()).style(move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .color(state.theme().text.secondary)
                        })),
                        TableCell::new().align(TableAlign::Center).children(
                            Badge::new(status_label(&item.status))
                                .variant(status_badge_variant(&item.status)),
                        ),
                        TableCell::new().children(Text(item.evidence.clone()).style(move || {
                            TypedStyle::new()
                                .font_size(11.0)
                                .color(state.theme().text.secondary)
                                .line_height_ratio(1.45)
                        })),
                    )))
                })
                .collect();

            AnyView::new(
                Disclosure::new(summary)
                    .test_id(format!("ui-tier-disclosure-{}", tier.tier))
                    .default_open(tier.tier == 1)
                    .children(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_col()
                                    .gap(10.0)
                                    .padding_top(8.0),
                            )
                            .child(Text(tier.description.clone()).style(move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(state.theme().text.secondary)
                                    .line_height_ratio(1.5)
                            }))
                            .child(
                                Table::new()
                                    .dense(true)
                                    .striped(true)
                                    .aria_label(format!("Tier {} capabilities", tier.tier))
                                    .children((
                                        TableHead::new().children(TableRow::new().children((
                                            TableHeaderCell::new().children(Text("Capability")),
                                            TableHeaderCell::new().children(Text("Section")),
                                            TableHeaderCell::new()
                                                .align(TableAlign::Center)
                                                .children(Text("Status")),
                                            TableHeaderCell::new()
                                                .children(Text("Evidence & Open Gaps")),
                                        ))),
                                        TableBody::new().children(item_rows),
                                    )),
                            ),
                    ),
            )
        })
        .collect();

    let deferred_rows: Vec<AnyView> = ds
        .deferred
        .iter()
        .map(|(id, reason)| {
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::FlexStart)
                            .gap(8.0),
                    )
                    .child(Badge::new(id.clone()).variant(BadgeVariant::Neutral))
                    .child(Text(reason.clone()).style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .color(state.theme().text.secondary)
                            .line_height_ratio(1.45)
                    })),
            )
        })
        .collect();

    Node::new()
        .test_id("progress-ui-maturity-section")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(20.0))
        .child(
            Node::new()
                .style(TypedStyle::new().flex_col().gap(4.0))
                .child(Text("CLEAN-SLATE UI MATURITY INVENTORY").style(move || {
                    TypedStyle::new()
                        .font_size(12.0)
                        .font_weight(700)
                        .color(state.theme().text.link)
                }))
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                        .child(
                            Text("UI Maturity Tiers 1–3 & 5 Architectural Traps").style(move || {
                                TypedStyle::new()
                                    .font_size(22.0)
                                    .font_weight(800)
                                    .color(state.theme().text.primary)
                            }),
                        ),
                ),
        )
        .child(Node::new().style(mobile_col_row).children(tier_cards))
        .child(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(12.0))
                .children(tier_disclosures),
        )
        .child(
            Disclosure::new(format!(
                "Deferred Pure-L0 Modules ({} deleted stubs — re-introduce only with real OS backends)",
                ds.deferred.len()
            ))
            .test_id("progress-deferred-disclosure")
            .default_open(false)
            .children(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(6.0)
                            .padding_top(8.0),
                    )
                    .children(deferred_rows),
            ),
        )
}
