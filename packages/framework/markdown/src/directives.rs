//! Fenced `:::` directives (`callout`, `tabs`, `steps`, `cards`, `demo`, and custom directives).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_island::IslandTrigger;
use nativeview_mdx::{Block, CalloutKind, CardItem, DirectiveBlock, StepItem, TabItem};
use nativeview_reactive::{provide_context, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap, UserSelect};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    link_href_modifier, use_theme, with_pressable_states, TabList, TabPanel, TabTrigger, TabsRoot,
};
use nativeview_view::{component, AnyView, AriaProps, Node, Prop, Text, View};

use crate::blocks::tasks::task_offsets;
use crate::blocks::BlocksView;
use crate::host::{resolve_safe_link, test_id_prefix, try_use_markdown_host_context};
use crate::html::{focusable_mod, html_data_attrs, html_hard_nav_mod, on_enter};
use crate::recipes::{callout_styles, CalloutSlots};
use crate::theme::callout_tone;
use crate::view::{dispatch_markdown_link, try_use_markdown_callbacks};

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
    task_base: usize,
) -> AnyView {
    let host = try_use_markdown_host_context();
    if let Some(view) = host.as_ref().and_then(|host| {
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

    if host.is_some()
        && let Some(mut callbacks) = try_use_markdown_callbacks()
    {
        // Task numbering assumes a host renders its demos; when this host declined, the fallback
        // tasks were not counted, so they render as static markers instead of reusing indices.
        callbacks.on_toggle_task = None;
        provide_context(callbacks);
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
        AnyView::new(
            BlocksView::new(fallback_blocks, format!("{scope_key}-demo-fallback"))
                .task_base(task_base),
        )
    };

    AnyView::new(
        Node::new()
            .test_id(format!("{}-demo-{id}", test_id_prefix()))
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
    /// Task checkboxes rendered before this directive in document order.
    #[prop(default)]
    task_base: usize,
) -> impl View {
    match directive {
        DirectiveBlock::Callout {
            kind,
            title,
            blocks,
            ..
        } => AnyView::new(CalloutView::new(kind, title, blocks, scope_key).task_base(task_base)),
        DirectiveBlock::Tabs { items, .. } => {
            AnyView::new(TabsDirectiveView::new(items, scope_key, None).task_base(task_base))
        }
        DirectiveBlock::Steps { items, .. } => {
            AnyView::new(StepsView::new(items, 1, scope_key).task_base(task_base))
        }
        DirectiveBlock::Cards { items, .. } => {
            AnyView::new(CardsGridView::new(items, scope_key).task_base(task_base))
        }
        DirectiveBlock::Demo {
            id,
            hydrate,
            height,
            title,
            blocks,
            ..
        } => render_demo_block(
            id, hydrate, height, title, None, blocks, scope_key, task_base,
        ),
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
                .child(BlocksView::new(blocks, format!("{scope_key}-custom")).task_base(task_base)),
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
    /// Task checkboxes rendered before this callout in document order.
    #[prop(default)]
    task_base: usize,
) -> impl View {
    let tone = callout_tone(&nativeview_ui::Theme::LIGHT, kind);
    let heading = title.unwrap_or_else(|| tone.label.to_owned());
    let icon = tone.icon;
    let styles = callout_styles(kind, slots);

    Node::new()
        .test_id(format!("{}-callout-{scope_key}", test_id_prefix()))
        .data_slot("md-callout")
        .aria(AriaProps::new().role(AriaRole::Region))
        .with(html_data_attrs(vec![(
            "callout-kind".to_owned(),
            kind.as_str().to_owned(),
        )]))
        .class(styles.class_with(|s| &s.root, class.into_copy()))
        .child(
            Node::new()
                .data_slot("md-callout-accent")
                .class(styles.class(|s| &s.accent)),
        )
        .child(
            Node::new()
                .data_slot("md-callout-body")
                .class(styles.class(|s| &s.body))
                .child(
                    Node::new()
                        .data_slot("md-callout-header")
                        .class(styles.class(|s| &s.header))
                        .child(
                            Node::new()
                                .data_slot("md-callout-icon")
                                .class(styles.class(|s| &s.icon_badge))
                                .style(TypedStyle::new().user_select(UserSelect::None))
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
                                .class(styles.class(|s| &s.title))
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new().font_size(theme.typography.ui.size)
                                }),
                        ),
                )
                .child(
                    BlocksView::new(blocks, format!("{scope_key}-callout")).task_base(task_base),
                ),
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
    /// Task checkboxes rendered before these tabs in document order.
    #[prop(default)]
    task_base: usize,
) -> impl View {
    let host = try_use_markdown_host_context();
    if items.is_empty() {
        return AnyView::empty();
    }
    let prefix = test_id_prefix();
    let bases = task_offsets(task_base, items.iter().map(|i| i.blocks.as_slice()));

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
            let trigger_tid = format!("{prefix}-tab-{clean_key}-{idx}");
            AnyView::new(
                TabTrigger::new(label.clone())
                    .test_id(trigger_tid)
                    .children(Text(label)),
            )
        })
        .collect();

    let panels: Vec<AnyView> = items
        .into_iter()
        .zip(bases)
        .map(|(item, base)| {
            let label = item.label;
            let panel_tid = format!("{prefix}-tab-panel-{clean_key}");
            let scope_prefix = format!("{clean_key}-panel-{label}");
            let blocks = item.blocks;
            AnyView::new(TabPanel::new(label).test_id(panel_tid).children(move || {
                BlocksView::new(blocks.clone(), scope_prefix.clone()).task_base(base)
            }))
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
            .id_prefix(format!("{prefix}-tabs-{clean_key}"))
            .test_id(format!("{prefix}-tabs-{clean_key}"))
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
    /// Task checkboxes rendered before these steps in document order.
    #[prop(default)]
    task_base: usize,
) -> impl View {
    let bases = task_offsets(task_base, items.iter().map(|i| i.blocks.as_slice()));
    let step_views: Vec<AnyView> = items
        .into_iter()
        .zip(bases)
        .enumerate()
        .map(|(idx, (step, base))| {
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
                                    .user_select(UserSelect::None)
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
                            .child(
                                BlocksView::new(step.blocks, format!("{scope_key}-step-{idx}"))
                                    .task_base(base),
                            ),
                    ),
            )
        })
        .collect();

    Node::new()
        .test_id(format!("{}-steps-{scope_key}", test_id_prefix()))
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
///
/// A card `href` with an unsafe scheme (`javascript:`, `vbscript:`, non-raster `data:`), raw or
/// host-rewritten, renders a non-interactive card region without a link target.
#[component]
pub fn CardsGridView(
    /// Card items to display.
    items: Vec<CardItem>,
    /// Stable scope key for test IDs.
    scope_key: String,
    /// Task checkboxes rendered before these cards in document order.
    #[prop(default)]
    task_base: usize,
) -> impl View {
    let host = try_use_markdown_host_context();
    let prefix = test_id_prefix();
    let bases = task_offsets(task_base, items.iter().map(|i| i.blocks.as_slice()));

    let grid_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .gap(12.0)
        .flex_wrap(FlexWrap::Wrap)
        .at(MediaQuery::max_width(767), RowPatch::new().flex_col());

    let card_views: Vec<AnyView> = items
        .into_iter()
        .zip(bases)
        .enumerate()
        .map(|(idx, (card, base))| {
            let link = card
                .href
                .and_then(|raw| resolve_safe_link(host.as_ref(), &raw).map(|r| (raw, r)));
            let has_href = link.is_some();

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
            let blocks_view = (!card.blocks.is_empty()).then(|| {
                BlocksView::new(card.blocks, format!("{scope_key}-card-{idx}")).task_base(base)
            });

            let node = Node::new()
                .test_id(format!("{prefix}-card-{scope_key}-{idx}"))
                .aria(AriaProps::new().role(if has_href {
                    AriaRole::Link
                } else {
                    AriaRole::Region
                }))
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

            let Some((raw, resolved)) = link else {
                return AnyView::new(node);
            };
            let card_host = host.clone();
            let href = resolved.href.clone();
            let activate = move || dispatch_markdown_link(card_host.as_ref(), &raw, &href);
            let press = activate.clone();
            let node = node
                .with(focusable_mod())
                .with(link_href_modifier(resolved.href))
                .with(html_hard_nav_mod(resolved.is_hard_nav))
                .on_press(move |_| press());
            AnyView::new(on_enter(node, activate))
        })
        .collect();

    Node::new()
        .test_id(format!("{prefix}-cards-{scope_key}"))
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
