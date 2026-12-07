//! Fenced `:::` directives (`callout`, `tabs`, `steps`, `cards`, `demo`, and custom directives).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{Block, CalloutKind, CardItem, DirectiveBlock, StepItem, TabItem};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    link_href_modifier, use_theme, with_pressable_states, TabList, TabPanel, TabTrigger, TabsRoot,
};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use crate::render::blocks::BlocksView;
use crate::render::live_demo::LiveDemoView;
use crate::render::{focusable_mod, html_data_attrs, html_hard_nav_mod};
use crate::route::DocsRoute;
use nativeview_reactive::LocalSignal;
use crate::hooks::try_use_docs_state;
use crate::render::markdown::dispatch_markdown_link;
use crate::theme::callout_tone;

/// Renders any fenced `:::` [`DirectiveBlock`].
#[component]
pub fn DirectiveBlockView(directive: DirectiveBlock, scope_key: String) -> impl View {
    match directive {
        DirectiveBlock::Callout {
            kind,
            title,
            blocks,
            ..
        } => AnyView::new(CalloutView::new(kind, title, blocks, scope_key)),
        DirectiveBlock::Tabs { items, .. } => {
            AnyView::new(TabsDirectiveView::new(items, scope_key, None))
        }
        DirectiveBlock::Steps { items, .. } => AnyView::new(StepsView::new(items, 1, scope_key)),
        DirectiveBlock::Cards { items, .. } => AnyView::new(CardsGridView::new(items, scope_key)),
        DirectiveBlock::Demo {
            id,
            hydrate,
            height,
            title,
            blocks,
            ..
        } => AnyView::new(LiveDemoView::new(
            id, hydrate, height, title, None, blocks, scope_key,
        )),
        DirectiveBlock::Custom { name, blocks, .. } => AnyView::new(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(8.0)
                        .padding(14.0)
                        .radius(8.0)
                        .border(1.0, theme.border.default)
                        .bg(theme.surface.base)
                })
                .child(Text(name).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .font_weight(700)
                        .color(theme.text.secondary)
                }))
                .child(BlocksView::new(blocks, format!("{scope_key}-custom"))),
        ),
    }
}

/// Shared callout component used by both `:::callout` directives and `<Callout>` MDX tags.
#[component]
pub fn CalloutView(
    kind: CalloutKind,
    title: Option<String>,
    blocks: Vec<Block>,
    scope_key: String,
) -> impl View {
    let default_heading = callout_tone(&nativeview_ui::Theme::LIGHT, kind)
        .label
        .to_owned();
    let heading = title.unwrap_or(default_heading);
    let icon = callout_tone(&nativeview_ui::Theme::LIGHT, kind).icon;

    Node::new()
        .test_id(format!("docs-callout-{scope_key}"))
        .aria(AriaProps::new().role(AriaRole::Region))
        .with(html_data_attrs(vec![(
            "callout-kind".to_owned(),
            kind.as_str().to_owned(),
        )]))
        .style(move || {
            let theme = use_theme();
            let tone = callout_tone(&theme, kind);
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .gap(12.0)
                .padding(14.0)
                .radius(10.0)
                .bg(tone.colors.subtle)
                .border(1.0, tone.colors.border)
        })
        .child(Node::new().style(move || {
            let theme = use_theme();
            let tone = callout_tone(&theme, kind);
            TypedStyle::new()
                .width_px(3.0)
                .flex_shrink(0.0)
                .radius(2.0)
                .bg(tone.colors.border)
        }))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        )
                        .child(
                            Node::new()
                                .style(move || {
                                    let theme = use_theme();
                                    let tone = callout_tone(&theme, kind);
                                    TypedStyle::new()
                                        .padding_xy(6.0, 1.0)
                                        .radius(4.0)
                                        .border(1.0, tone.colors.border)
                                })
                                .child(Text(icon).style(move || {
                                    let theme = use_theme();
                                    let tone = callout_tone(&theme, kind);
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .font_weight(700)
                                        .color(tone.colors.text)
                                })),
                        )
                        .child(Text(heading).style(move || {
                            let theme = use_theme();
                            let tone = callout_tone(&theme, kind);
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(700)
                                .color(tone.colors.text)
                        })),
                )
                .child(BlocksView::new(blocks, format!("{scope_key}-callout"))),
        )
}

/// Interactive tabbed panel backed by `nativeview_ui::{TabsRoot, TabList, TabTrigger, TabPanel}`
/// with full WAI-ARIA `ArrowLeft`/`ArrowRight`/`Home`/`End` roving focus.
#[component]
pub fn TabsDirectiveView(
    items: Vec<TabItem>,
    group_key: String,
    default_label: Option<String>,
) -> impl View {
    let state = try_use_docs_state();
    if items.is_empty() {
        return AnyView::empty();
    }

    let fallback_label = default_label
        .filter(|d| items.iter().any(|it| it.label == *d))
        .unwrap_or_else(|| items[0].label.clone());
    let local_tab = LocalSignal::new(fallback_label.clone());
    let clean_key = sanitize_tid(&group_key);
    let group_for_value = group_key.clone();
    let fallback_for_value = fallback_label.clone();
    let group_for_change = group_key;

    let triggers: Vec<AnyView> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let label = item.label.clone();
            let trigger_tid = format!("docs-tab-{clean_key}-{idx}");
            AnyView::new(
                TabTrigger::new(label.clone())
                    .test_id(trigger_tid)
                    .children(Text(label)),
            )
        })
        .collect();

    let panels: Vec<AnyView> = items
        .into_iter()
        .map(|item| {
            let label = item.label;
            let panel_tid = format!("docs-tab-panel-{clean_key}");
            let scope_prefix = format!("{clean_key}-panel-{label}");
            let blocks = item.blocks;
            AnyView::new(
                TabPanel::new(label)
                    .test_id(panel_tid)
                    .children(move || BlocksView::new(blocks.clone(), scope_prefix.clone())),
            )
        })
        .collect();

    let tab_list = TabList::new()
        .accessibility_label("Content tabs")
        .nv_style(TypedStyle::new().width_pct(100.0).flex_wrap(FlexWrap::Wrap))
        .children(triggers);

    AnyView::new(
        TabsRoot::new()
            .value(move || {
                Some(state.map_or_else(
                    || local_tab.get(),
                    |s| s.active_tab(&group_for_value, &fallback_for_value),
                ))
            })
            .default_value(fallback_label)
            .id_prefix(format!("docs-tabs-{clean_key}"))
            .test_id(format!("docs-tabs-{clean_key}"))
            .on_change(move |next: String| {
                if let Some(s) = state {
                    s.set_active_tab(group_for_change.clone(), next);
                } else {
                    local_tab.set(next);
                }
            })
            .children((tab_list, panels)),
    )
}

/// Numbered vertical steps shared by `:::steps` and `<Steps>`.
#[component]
pub fn StepsView(items: Vec<StepItem>, start: usize, scope_key: String) -> impl View {
    let step_views: Vec<AnyView> = items
        .into_iter()
        .enumerate()
        .map(|(idx, step)| {
            let step_no = (start + idx).to_string();
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_row()
                            .align_items(FlexAlign::FlexStart)
                            .gap(12.0),
                    )
                    .child(
                        Node::new()
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .min_width_px(theme.scaled_control_px(26.0))
                                    .min_height_px(theme.scaled_control_px(26.0))
                                    .padding_xy(theme.spacing.xs, 2.0)
                                    .radius(999.0)
                                    .justify_content(FlexJustify::Center)
                                    .align_items(FlexAlign::Center)
                                    .bg(theme.status.accent.subtle)
                                    .border(1.0, theme.status.accent.border)
                                    .flex_shrink(0.0)
                            })
                            .child(Text(step_no).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.label.size)
                                    .font_weight(700)
                                    .color(theme.text.link)
                            })),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_grow(1.0)
                                    .min_width_px(0.0)
                                    .flex_col()
                                    .gap(8.0)
                                    .padding_y(2.0),
                            )
                            .child(Text(step.title).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            }))
                            .child(BlocksView::new(
                                step.blocks,
                                format!("{scope_key}-step-{idx}"),
                            )),
                    ),
            )
        })
        .collect();

    Node::new()
        .test_id(format!("docs-steps-{scope_key}"))
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(14.0),
        )
        .children(step_views)
}

/// Responsive cards grid shared by `:::cards`, `<Cards>`, and `<Card>`.
#[component]
pub fn CardsGridView(items: Vec<CardItem>, scope_key: String) -> impl View {
    let state = try_use_docs_state();
    let config = state.map(|s| s.config());

    let grid_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(12.0)
        .flex_wrap(FlexWrap::Wrap)
        .at(MediaQuery::max_width(767), RowPatch::new().flex_col());

    let card_views: Vec<AnyView> = items
        .into_iter()
        .enumerate()
        .map(|(idx, card)| {
            let target = config.as_ref().and_then(|cfg| {
                card.href.as_deref().and_then(|h| {
                    DocsRoute::parse_link_target(h)
                        .map(|(r, a)| (r.map(|rt| cfg.docs_route_for_content(rt.as_str())), a))
                })
            });
            let resolved_href = card.href.as_deref().map(|h| match (&config, &target) {
                (Some(cfg), Some((Some(r), Some(a)))) => {
                    format!("{}#{a}", cfg.resolve_href(r.as_str()))
                }
                (Some(cfg), Some((Some(r), None))) => cfg.resolve_href(r.as_str()),
                (_, Some((None, Some(a)))) => format!("#{a}"),
                _ => h.to_string(),
            });
            let press_href = resolved_href.clone();
            let has_href = resolved_href.is_some();
            let is_hard_nav = has_href && target.is_none();

            let icon_view = card.icon.map(|icon_txt| {
                Text(icon_txt).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .color(theme.text.link)
                })
            });
            let desc_view = card.description.map(|desc| {
                Text(desc).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .color(theme.text.secondary)
                })
            });
            let blocks_view = (!card.blocks.is_empty())
                .then(|| BlocksView::new(card.blocks, format!("{scope_key}-card-{idx}")));

            let mut node = Node::new()
                .test_id(format!("docs-card-{scope_key}-{idx}"))
                .aria(AriaProps::new().role(if has_href {
                    AriaRole::Link
                } else {
                    AriaRole::Region
                }))
                .with(focusable_mod())
                .with(html_hard_nav_mod(is_hard_nav))
                .style(move || {
                    let theme = use_theme();
                    let base_card = TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(220.0)
                        .flex_col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(10.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default);
                    if has_href {
                        with_pressable_states(base_card, &theme, theme.surface.base, false)
                    } else {
                        base_card
                    }
                })
                .on_press(move |_| {
                    if let Some(ref href) = press_href {
                        dispatch_markdown_link(state, target.clone(), href);
                    }
                })
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        )
                        .child(icon_view)
                        .child(Text(card.title).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.body.size)
                                .font_weight(700)
                                .color(theme.text.primary)
                        })),
                )
                .child(desc_view)
                .child(blocks_view);

            if let Some(href) = resolved_href {
                node = node.with(link_href_modifier(href));
            }
            AnyView::new(node)
        })
        .collect();

    Node::new()
        .test_id(format!("docs-cards-{scope_key}"))
        .style(grid_style)
        .children(card_views)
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
