//! Fenced `:::` directives (`callout`, `tabs`, `steps`, `cards`, `demo`, and custom directives).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_island::IslandTrigger;
use nativeview_mdx::{Block, CalloutKind, CardItem, DirectiveBlock, StepItem, TabItem};
use nativeview_reactive::LocalSignal;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    link_href_modifier, use_theme, with_pressable_states, TabList, TabPanel, TabTrigger, TabsRoot,
};
use nativeview_view::{component, AnyView, AriaProps, Node, Prop, Text, View};

use crate::blocks::BlocksView;
use crate::host::{try_use_markdown_host_context, ResolvedMarkdownLink};
use crate::html::{focusable_mod, html_data_attrs, html_hard_nav_mod};
use crate::recipes::{
    merge_slot_and_class, try_use_markdown_recipe_theme, CalloutRecipe, CalloutRecipeProps,
    CalloutSlots,
};
use crate::theme::callout_tone;
use crate::view::dispatch_markdown_link;

/// Shared demo dispatcher used by both `DirectiveBlock::Demo` and `<LiveDemo />`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_demo_block(
    id: String,
    hydrate: IslandTrigger,
    height: Option<u32>,
    title: Option<String>,
    code_override: Option<String>,
    fallback_blocks: Vec<Block>,
    scope_key: String,
) -> AnyView {
    if let Some(view) = try_use_markdown_host_context().and_then(|host| {
        host.render_demo(
            id.clone(),
            hydrate,
            height,
            title.clone(),
            code_override.clone(),
            fallback_blocks.clone(),
            scope_key.clone(),
        )
    }) {
        return view;
    }

    let heading = title.unwrap_or_else(|| format!("Live Demo: {id}"));
    let body: AnyView = if fallback_blocks.is_empty() {
        AnyView::new(
            Text(format!("Interactive demo '{id}' requires a registered host demo provider."))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .color(theme.text.secondary)
                }),
        )
    } else {
        AnyView::new(BlocksView::new(
            fallback_blocks,
            format!("{scope_key}-demo-fallback"),
        ))
    };

    AnyView::new(
        Node::new()
            .test_id(format!("docs-demo-{id}"))
            .aria(AriaProps::new().role(AriaRole::Region).label(heading.clone()))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .gap(8.0)
                    .padding(14.0)
                    .radius(10.0)
                    .border(1.0, theme.border.default)
                    .bg(theme.surface.base)
            })
            .child(Text(heading).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.ui.size)
                    .font_weight(700)
                    .color(theme.text.primary)
            }))
            .child(body),
    )
}

/// Renders any fenced `:::` [`DirectiveBlock`].
#[component]
pub fn DirectiveBlockView(
    /// Parsed directive AST node.
    directive: DirectiveBlock,
    /// Stable scope key for child test IDs and tab groups.
    scope_key: String,
) -> impl View {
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
        } => render_demo_block(id, hydrate, height, title, None, blocks, scope_key),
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
    /// Semantic callout tone (`Tip`, `Info`, `Warning`, `Danger`, `Note`).
    kind: CalloutKind,
    /// Optional explicit heading overriding the default uppercase label.
    title: Option<String>,
    /// Nested body blocks inside the callout.
    blocks: Vec<Block>,
    /// Stable scope key for test IDs.
    scope_key: String,
    /// Optional utility class overrides applied to the callout root.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional per-slot recipe overrides.
    #[prop(default)]
    slots: CalloutSlots,
) -> impl View {
    let default_heading = callout_tone(&nativeview_ui::Theme::LIGHT, kind)
        .label
        .to_owned();
    let heading = title.unwrap_or(default_heading);
    let icon = callout_tone(&nativeview_ui::Theme::LIGHT, kind).icon;
    let class_copy = class.into_copy();
    let recipe_theme = try_use_markdown_recipe_theme();
    let CalloutSlots {
        root: slot_root,
        accent: slot_accent,
        header: slot_header,
        icon_badge: slot_icon_badge,
        title: slot_title,
        body: slot_body,
    } = slots;

    let resolve_callout = move || {
        let props = CalloutRecipeProps { kind };
        match recipe_theme {
            Some(sig) => sig.with(|rt| (rt.callout)(&props)),
            None => CalloutRecipe.resolve_slots(&props),
        }
    };

    Node::new()
        .test_id(format!("docs-callout-{scope_key}"))
        .data_slot("md-callout")
        .aria(AriaProps::new().role(AriaRole::Region))
        .with(html_data_attrs(vec![(
            "callout-kind".to_owned(),
            kind.as_str().to_owned(),
        )]))
        .class(move || {
            merge_slot_and_class(resolve_callout().root, slot_root.clone(), class_copy.get())
        })
        .child(
            Node::new()
                .data_slot("md-callout-accent")
                .class(move || resolve_callout().accent.merge(slot_accent.clone())),
        )
        .child(
            Node::new()
                .data_slot("md-callout-body")
                .class(move || resolve_callout().body.merge(slot_body.clone()))
                .child(
                    Node::new()
                        .data_slot("md-callout-header")
                        .class(move || resolve_callout().header.merge(slot_header.clone()))
                        .child(
                            Node::new()
                                .data_slot("md-callout-icon")
                                .class(move || {
                                    resolve_callout().icon_badge.merge(slot_icon_badge.clone())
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
                        .child(
                            Text(heading)
                                .data_slot("md-callout-title")
                                .class(move || resolve_callout().title.merge(slot_title.clone()))
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new().font_size(theme.typography.ui.size)
                                }),
                        ),
                )
                .child(BlocksView::new(blocks, format!("{scope_key}-callout"))),
        )
}

/// Interactive tabbed panel backed by `nativeview_ui::{TabsRoot, TabList, TabTrigger, TabPanel}`
/// with full WAI-ARIA `ArrowLeft`/`ArrowRight`/`Home`/`End` roving focus.
#[component]
pub fn TabsDirectiveView(
    /// Ordered tab definitions.
    items: Vec<TabItem>,
    /// Persistence group key (shared via [`crate::MarkdownHostContext`] when available).
    group_key: String,
    /// Optional initial active tab label.
    default_label: Option<String>,
) -> impl View {
    let host = try_use_markdown_host_context();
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
    let host_for_value = host.clone();
    let host_for_change = host;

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
                Some(
                    host_for_value
                        .as_ref()
                        .and_then(|h| h.active_tab(&group_for_value, &fallback_for_value))
                        .unwrap_or_else(|| local_tab.get()),
                )
            })
            .default_value(fallback_label)
            .id_prefix(format!("docs-tabs-{clean_key}"))
            .test_id(format!("docs-tabs-{clean_key}"))
            .on_change(move |next: String| {
                if !host_for_change
                    .as_ref()
                    .is_some_and(|h| h.set_active_tab(&group_for_change, next.clone()))
                {
                    local_tab.set(next);
                }
            })
            .children((tab_list, panels)),
    )
}

/// Numbered vertical steps shared by `:::steps` and `<Steps>`.
#[component]
pub fn StepsView(
    /// Ordered step items.
    items: Vec<StepItem>,
    /// Starting step index (typically `1`).
    start: usize,
    /// Stable scope key for test IDs.
    scope_key: String,
) -> impl View {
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
pub fn CardsGridView(
    /// Card items to display.
    items: Vec<CardItem>,
    /// Stable scope key for test IDs.
    scope_key: String,
) -> impl View {
    let host = try_use_markdown_host_context();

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
            let resolved = card.href.as_deref().map(|h| {
                host.as_ref()
                    .map(|ctx| ctx.resolve_link(h))
                    .unwrap_or_else(|| ResolvedMarkdownLink::external(h.to_owned()))
            });
            let raw_href = card.href;
            let resolved_href = resolved.as_ref().map(|r| r.href.clone());
            let press_href = resolved_href.clone();
            let has_href = resolved.is_some();
            let is_hard_nav = resolved.as_ref().is_some_and(|r| r.is_hard_nav);
            let card_host = host.clone();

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
                    if let (Some(raw), Some(href)) = (raw_href.as_deref(), press_href.as_deref()) {
                        dispatch_markdown_link(card_host.as_ref(), raw, href);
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
