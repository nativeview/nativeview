//! Fenced `:::` directives (`callout`, `tabs`, `steps`, `cards`, `demo`, and custom directives).

use dioxus_core_macro::Props;
use nativeview_dioxus::prelude::*;
use nativeview_mdx::{Block, CalloutKind, CardItem, DirectiveBlock, StepItem, TabItem};
use nativeview_ui::{with_pressable_states, TabList, TabPanel, TabTrigger, TabsRoot};

use crate::render::blocks::BlocksView;
use crate::render::live_demo::LiveDemoView;
use crate::route::DocsRoute;
use crate::state::{navigate_to_target, use_docs_state};
use crate::theme::callout_tone;

/// Renders any fenced `:::` [`DirectiveBlock`].
#[component]
pub fn DirectiveBlockView(directive: DirectiveBlock, scope_key: String) -> Element {
    match directive {
        DirectiveBlock::Callout {
            kind,
            title,
            blocks,
            ..
        } => rsx! {
            CalloutView {
                kind: kind,
                title: title,
                blocks: blocks,
                scope_key: scope_key,
            }
        },
        DirectiveBlock::Tabs { items, .. } => rsx! {
            TabsDirectiveView {
                items: items,
                group_key: scope_key,
                default_label: None,
            }
        },
        DirectiveBlock::Steps { items, .. } => rsx! {
            StepsView {
                items: items,
                start: 1,
                scope_key: scope_key,
            }
        },
        DirectiveBlock::Cards { items, .. } => rsx! {
            CardsGridView {
                items: items,
                scope_key: scope_key,
            }
        },
        DirectiveBlock::Demo {
            id,
            hydrate,
            height,
            title,
            blocks,
            ..
        } => rsx! {
            LiveDemoView {
                id: id,
                hydrate: hydrate,
                height: height,
                title: title,
                code_override: None,
                fallback_blocks: blocks,
                scope_key: scope_key,
            }
        },
        DirectiveBlock::Custom { name, blocks, .. } => {
            let theme = nativeview_ui::use_theme();
            rsx! {
                view {
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(8.0)
                        .padding(14.0)
                        .radius(8.0)
                        .border(1.0, theme.border.default)
                        .bg(theme.surface.base),
                    text {
                        nv_style: TypedStyle::new().font_size(theme.typography.label.size).font_weight(700).color(theme.text.secondary),
                        "{name}"
                    }
                    BlocksView {
                        blocks: blocks,
                        scope_prefix: format!("{scope_key}-custom"),
                    }
                }
            }
        }
    }
}

/// Shared callout component used by both `:::callout` directives and `<Callout>` MDX tags.
#[component]
pub fn CalloutView(
    kind: CalloutKind,
    title: Option<String>,
    blocks: Vec<Block>,
    scope_key: String,
) -> Element {
    let theme = nativeview_ui::use_theme();
    let tone = callout_tone(&theme, kind);
    let heading = title.unwrap_or_else(|| tone.label.to_string());

    rsx! {
        view {
            test_id: "docs-callout-{scope_key}",
            accessibility_role: "note",
            nv_table: crate::render::html_data_attrs(vec![(
                "callout-kind".to_owned(),
                kind.as_str().to_owned(),
            )]),
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .gap(12.0)
                .padding(14.0)
                .radius(10.0)
                .bg(tone.colors.subtle)
                .border(1.0, tone.colors.border),
            view {
                nv_style: TypedStyle::new()
                    .width_px(3.0)
                    .flex_shrink(0.0)
                    .radius(2.0)
                    .bg(tone.colors.border),
            }
            view {
                nv_style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_col().gap(8.0),
                view {
                    nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0),
                    view {
                        nv_style: TypedStyle::new()
                            .padding_xy(6.0, 1.0)
                            .radius(4.0)
                            .border(1.0, tone.colors.border),
                        text {
                            nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(700).color(tone.colors.text),
                            "{tone.icon}"
                        }
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(theme.typography.ui.size).font_weight(700).color(tone.colors.text),
                        "{heading}"
                    }
                }
                BlocksView {
                    blocks: blocks,
                    scope_prefix: format!("{scope_key}-callout"),
                }
            }
        }
    }
}

/// Interactive tabbed panel backed by `nativeview_ui::{TabsRoot, TabList, TabTrigger, TabPanel}`
/// with full WAI-ARIA `ArrowLeft`/`ArrowRight`/`Home`/`End` roving focus.
#[component]
pub fn TabsDirectiveView(
    items: Vec<TabItem>,
    group_key: String,
    default_label: Option<String>,
) -> Element {
    let mut state = use_docs_state();
    if items.is_empty() {
        return rsx! {};
    }

    let fallback_label = default_label
        .filter(|d| items.iter().any(|it| it.label == *d))
        .unwrap_or_else(|| items[0].label.clone());
    let snap = state.read();
    let active_label = snap.active_tab(&group_key, &fallback_label);
    drop(snap);

    let clean_key = sanitize_tid(&group_key);
    let group_for_change = group_key.clone();

    rsx! {
        TabsRoot {
            value: Some(active_label.clone()),
            default_value: fallback_label,
            id_prefix: Some(format!("docs-tabs-{clean_key}")),
            test_id: Some(format!("docs-tabs-{clean_key}")),
            on_change: move |next: String| {
                state.write().set_active_tab(group_for_change.clone(), next);
            },
            TabList {
                accessibility_label: Some("Content tabs".to_owned()),
                nv_style: Some(TypedStyle::new().width_pct(100.0).flex_wrap(FlexWrap::Wrap)),
                for (idx, item) in items.iter().enumerate() {
                    {
                        let label = item.label.clone();
                        let trigger_tid = format!("docs-tab-{clean_key}-{idx}");
                        rsx! {
                            TabTrigger {
                                key: "{clean_key}-tab-{idx}",
                                value: label.clone(),
                                test_id: Some(trigger_tid),
                                "{label}"
                            }
                        }
                    }
                }
            }
            for (idx, item) in items.into_iter().enumerate() {
                {
                    let label = item.label;
                    let panel_tid = format!("docs-tab-panel-{clean_key}");
                    let scope_prefix = format!("{clean_key}-panel-{label}");
                    rsx! {
                        TabPanel {
                            key: "{clean_key}-panel-{idx}",
                            value: label,
                            test_id: Some(panel_tid),
                            BlocksView {
                                blocks: item.blocks,
                                scope_prefix: scope_prefix,
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Numbered vertical steps shared by `:::steps` and `<Steps>`.
#[component]
pub fn StepsView(items: Vec<StepItem>, start: usize, scope_key: String) -> Element {
    let theme = nativeview_ui::use_theme();

    rsx! {
        view {
            test_id: "docs-steps-{scope_key}",
            nv_style: TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(14.0),
            for (idx, step) in items.into_iter().enumerate() {
                {
                    let step_no = start + idx;
                    rsx! {
                        view {
                            key: "{scope_key}-step-{idx}",
                            nv_style: TypedStyle::new()
                                .width_pct(100.0)
                                .min_width_px(0.0)
                                .flex_row()
                                .align_items(FlexAlign::FlexStart)
                                .gap(12.0),
                            view {
                                nv_style: TypedStyle::new()
                                    .min_width_px(theme.scaled_control_px(26.0))
                                    .min_height_px(theme.scaled_control_px(26.0))
                                    .padding_xy(theme.spacing.xs, 2.0)
                                    .radius(999.0)
                                    .justify_content(FlexJustify::Center)
                                    .align_items(FlexAlign::Center)
                                    .bg(theme.status.accent.subtle)
                                    .border(1.0, theme.status.accent.border)
                                    .flex_shrink(0.0),
                                text {
                                    nv_style: TypedStyle::new().font_size(theme.typography.label.size).font_weight(700).color(theme.text.link),
                                    "{step_no}"
                                }
                            }
                            view {
                                nv_style: TypedStyle::new()
                                    .flex_grow(1.0)
                                    .min_width_px(0.0)
                                    .flex_col()
                                    .gap(8.0)
                                    .padding_y(2.0),
                                text {
                                    nv_style: TypedStyle::new().font_size(theme.typography.body.size).font_weight(700).color(theme.text.primary),
                                    "{step.title}"
                                }
                                BlocksView {
                                    blocks: step.blocks,
                                    scope_prefix: format!("{scope_key}-step-{idx}"),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Responsive cards grid shared by `:::cards`, `<Cards>`, and `<Card>`.
#[component]
pub fn CardsGridView(items: Vec<CardItem>, scope_key: String) -> Element {
    let state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let snap = state.read();
    let config = snap.config.clone();
    drop(snap);

    let grid_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(12.0)
        .flex_wrap(FlexWrap::Wrap)
        .at(MediaQuery::max_width(767), RowPatch::new().flex_col());

    rsx! {
        view {
            test_id: "docs-cards-{scope_key}",
            nv_style: grid_style,
            for (idx, card) in items.into_iter().enumerate() {
                {
                    let target = card.href.as_deref().and_then(|h| {
                        DocsRoute::parse_link_target(h).map(|(r, a)| {
                            (r.map(|rt| config.docs_route_for_content(rt.as_str())), a)
                        })
                    });
                    let resolved_href = card.href.as_deref().map(|h| match &target {
                        Some((Some(r), Some(a))) => {
                            format!("{}#{a}", config.resolve_href(r.as_str()))
                        }
                        Some((Some(r), None)) => config.resolve_href(r.as_str()),
                        Some((None, Some(a))) => format!("#{a}"),
                        _ => h.to_string(),
                    });
                    let has_href = resolved_href.is_some();
                    let base_card = TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(220.0)
                        .flex_col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(10.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default);
                    let card_style = if has_href {
                        with_pressable_states(base_card, &theme, theme.surface.base, false)
                    } else {
                        base_card
                    };

                    let is_hard_nav = has_href && target.is_none();
                    let card_table = TableAttr::chain_opt(
                        resolved_href.map(nativeview_ui::link_href_attr),
                        Some(crate::render::html_hard_nav_attr(is_hard_nav)),
                    );
                    rsx! {
                        pressable {
                            key: "{scope_key}-card-{idx}",
                            test_id: "docs-card-{scope_key}-{idx}",
                            accessibility_role: if has_href { "link" } else { "region" },
                            nv_table: card_table,
                            nv_style: card_style,
                            onpress: move |_| {
                                if let Some((route, anchor)) = target.clone() {
                                    navigate_to_target(state, route, anchor);
                                }
                            },
                            view {
                                nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0),
                                if let Some(ref icon_txt) = card.icon {
                                    text {
                                        nv_style: TypedStyle::new().font_size(theme.typography.body.size).color(theme.text.link),
                                        "{icon_txt}"
                                    }
                                }
                                text {
                                    nv_style: TypedStyle::new().font_size(theme.typography.body.size).font_weight(700).color(theme.text.primary),
                                    "{card.title}"
                                }
                            }
                            if let Some(ref desc) = card.description {
                                text {
                                    nv_style: TypedStyle::new().font_size(theme.typography.ui.size).color(theme.text.secondary),
                                    "{desc}"
                                }
                            }
                            if !card.blocks.is_empty() {
                                BlocksView {
                                    blocks: card.blocks,
                                    scope_prefix: format!("{scope_key}-card-{idx}"),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn sanitize_tid(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}
