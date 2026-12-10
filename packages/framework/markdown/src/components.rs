//! Declarative MDX `<Component ... />` block and inline renderers (`Callout`, `Tabs`, `Steps`,
//! `Cards`, `Card`, `LiveDemo`, `Badge`, `Kbd`, `ApiTable`, `CodeGroup`, and host-defined blocks).

use nativeview_abi::FlexAlign;
use nativeview_mdx::{
    Block, CalloutKind, CardItem, ComponentNode, IslandTrigger, PropValue, StepItem, TabItem,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_ui::use_theme;
use nativeview_view::{component, AnyView, Node, Text, View};
use nativeview_web_html::SemanticElement;

use crate::blocks::BlocksView;
use crate::cards::{card_columns, CardsGridView};
use crate::directives::{render_demo_block, CalloutView, StepsView, TabsDirectiveView};
use crate::host::{test_id_prefix, try_use_markdown_host_context};
use crate::html::html_semantic;

const TAB: &str = "Tab";
const STEP: &str = "Step";
const CARD: &str = "Card";

/// Child block lists [`ComponentBlockView`] renders for `comp`, in document order (task
/// numbering counts exactly these). Demo fallbacks render only when `demo_fallback` is set.
pub(crate) fn rendered_component_children(
    comp: &ComponentNode,
    demo_fallback: bool,
) -> Vec<&[Block]> {
    let named = |name: &str| -> Vec<&[Block]> {
        comp.children
            .iter()
            .filter_map(|child| match child {
                Block::Component(c) if c.name == name => Some(c.children.as_slice()),
                _ => None,
            })
            .collect()
    };
    match comp.name.as_str() {
        "Tabs" => named(TAB),
        "Steps" => named(STEP),
        "Cards" => named(CARD),
        "LiveDemo" | "Demo" if !demo_fallback => Vec::new(),
        "Badge" | "Kbd" => Vec::new(),
        _ => vec![comp.children.as_slice()],
    }
}

/// Renders a block-level declarative `<Component ... />` MDX tag.
#[component]
pub fn ComponentBlockView(
    /// Parsed MDX component node.
    comp: ComponentNode,
    /// Stable scope key for child test IDs.
    scope_key: String,
    /// Task checkboxes rendered before this component in document order.
    #[prop(default)]
    task_base: usize,
) -> impl View {
    match comp.name.as_str() {
        "Callout" => {
            let kind = prop_str(&comp, "kind")
                .map(CalloutKind::parse)
                .unwrap_or(CalloutKind::Info);
            let title = prop_str(&comp, "title").map(str::to_string);
            AnyView::new(
                CalloutView::new(kind, title, comp.children, scope_key).task_base(task_base),
            )
        }
        "Tabs" => {
            let group = prop_str(&comp, "id")
                .or_else(|| prop_str(&comp, "group"))
                .map(str::to_string)
                .unwrap_or_else(|| scope_key.clone());
            let default_label = prop_str(&comp, "default").map(str::to_string);
            let items: Vec<TabItem> = comp
                .children
                .into_iter()
                .filter_map(|child| match child {
                    Block::Component(tab) if tab.name == TAB => {
                        let label = prop_str(&tab, "label")
                            .or_else(|| prop_str(&tab, "value"))
                            .unwrap_or("Tab")
                            .to_string();
                        Some(TabItem {
                            label,
                            blocks: tab.children,
                            line: tab.pos.line,
                        })
                    }
                    _ => None,
                })
                .collect();
            AnyView::new(TabsDirectiveView::new(items, group, default_label).task_base(task_base))
        }
        "Steps" => {
            let start = prop_int(&comp, "start")
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(1);
            let items: Vec<StepItem> = comp
                .children
                .into_iter()
                .filter_map(|child| match child {
                    Block::Component(step) if step.name == STEP => Some(StepItem {
                        title: prop_str(&step, "title").unwrap_or("Step").to_string(),
                        blocks: step.children,
                        line: step.pos.line,
                    }),
                    _ => None,
                })
                .collect();
            AnyView::new(StepsView::new(items, start, scope_key).task_base(task_base))
        }
        "Cards" => {
            let cols = card_columns(prop_int(&comp, "cols"));
            let items: Vec<CardItem> = comp
                .children
                .into_iter()
                .filter_map(|child| match child {
                    Block::Component(card) if card.name == CARD => Some(CardItem {
                        title: prop_str(&card, "title").unwrap_or("Card").to_string(),
                        href: prop_str(&card, "href").map(str::to_string),
                        description: prop_str(&card, "description").map(str::to_string),
                        icon: prop_str(&card, "icon").map(str::to_string),
                        blocks: card.children,
                        line: card.pos.line,
                    }),
                    _ => None,
                })
                .collect();
            AnyView::new(
                CardsGridView::new(items, scope_key)
                    .cols(cols)
                    .task_base(task_base),
            )
        }
        "Card" => {
            let item = CardItem {
                title: prop_str(&comp, "title").unwrap_or("Card").to_string(),
                href: prop_str(&comp, "href").map(str::to_string),
                description: prop_str(&comp, "description").map(str::to_string),
                icon: prop_str(&comp, "icon").map(str::to_string),
                blocks: comp.children,
                line: comp.pos.line,
            };
            AnyView::new(
                CardsGridView::new(vec![item], scope_key)
                    .cols(1)
                    .task_base(task_base),
            )
        }
        "LiveDemo" | "Demo" => {
            let id = prop_str(&comp, "id").unwrap_or("demo").to_string();
            let title = prop_str(&comp, "title").map(str::to_string);
            let hydrate = prop_str(&comp, "hydrate")
                .and_then(IslandTrigger::parse)
                .unwrap_or(IslandTrigger::Visible);
            let height = prop_int(&comp, "height").and_then(|v| u32::try_from(v).ok());
            let code_override = prop_str(&comp, "code").map(str::to_string);
            render_demo_block(
                id,
                hydrate,
                height,
                title,
                code_override,
                comp.children,
                scope_key,
                task_base,
            )
        }
        "CodeGroup" => {
            let default_label = prop_str(&comp, "default").map(str::to_string);
            let items: Vec<TabItem> = comp
                .children
                .into_iter()
                .enumerate()
                .map(|(idx, child)| match child {
                    Block::CodeBlock(cb) => {
                        let label = cb
                            .title
                            .clone()
                            .or_else(|| cb.lang.clone())
                            .unwrap_or_else(|| format!("Tab {}", idx + 1));
                        let line = cb.line;
                        TabItem {
                            label,
                            blocks: vec![Block::CodeBlock(cb)],
                            line,
                        }
                    }
                    other => TabItem {
                        label: format!("Tab {}", idx + 1),
                        blocks: vec![other],
                        line: comp.pos.line,
                    },
                })
                .collect();
            AnyView::new(
                TabsDirectiveView::new(items, format!("{scope_key}-codegroup"), default_label)
                    .task_base(task_base),
            )
        }
        "ApiTable" => {
            let title = prop_str(&comp, "title").map(str::to_string);
            let caption = prop_str(&comp, "caption").map(str::to_string);
            let title_view = title.map(|t| {
                Text(t).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .font_weight(700)
                        .color(theme.text.primary)
                })
            });
            let caption_view = caption.map(|c| {
                Text(c).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .color(theme.text.secondary)
                })
            });
            AnyView::new(
                Node::new()
                    .test_id(format!("{}-api-table-{scope_key}", test_id_prefix()))
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_col()
                            .gap(10.0)
                            .padding(14.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.base)
                    })
                    .child(title_view)
                    .child(caption_view)
                    .child(
                        BlocksView::new(comp.children, format!("{scope_key}-api"))
                            .task_base(task_base),
                    ),
            )
        }
        "Badge" | "Kbd" => AnyView::new(InlineComponentView::new(comp)),
        _ => {
            if let Some(view) =
                try_use_markdown_host_context().and_then(|h| h.render_component(&comp, &scope_key))
            {
                return view;
            }
            let tag_label = format!("<{}>", comp.name);
            AnyView::new(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(8.0)
                            .padding(12.0)
                            .radius(8.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.base)
                    })
                    .child(Text(tag_label).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.label.size)
                            .font_weight(600)
                            .color(theme.text.secondary)
                    }))
                    .child(
                        BlocksView::new(comp.children, format!("{scope_key}-comp"))
                            .task_base(task_base),
                    ),
            )
        }
    }
}

/// Renders inline MDX components (`<Badge />`, `<Kbd />`).
#[component]
pub fn InlineComponentView(
    /// Parsed inline MDX component node.
    comp: ComponentNode,
) -> impl View {
    match comp.name.as_str() {
        "Badge" => {
            let label = prop_str(&comp, "label").unwrap_or("Badge").to_string();
            let tone = prop_str(&comp, "tone")
                .or_else(|| prop_str(&comp, "variant"))
                .unwrap_or("accent")
                .to_owned();
            let tone_for_fg = tone.clone();
            let resolve_colors = |tone_s: &str| {
                let theme = use_theme();
                let st = theme.status;
                let tinted = |t: nativeview_ui::Tone| (t.subtle, t.border, t.text);
                match tone_s {
                    "success" | "tip" => tinted(st.success),
                    "warning" => tinted(st.warning),
                    "danger" | "error" => tinted(st.danger),
                    "muted" | "neutral" => (
                        theme.surface.subtle,
                        theme.border.default,
                        theme.text.secondary,
                    ),
                    _ => tinted(st.accent),
                }
            };
            AnyView::new(
                Node::new()
                    .style(move || {
                        let (bg, border, _) = resolve_colors(&tone);
                        TypedStyle::new()
                            .display(Display::InlineFlex)
                            .align_items(FlexAlign::Center)
                            .padding_xy(7.0, 2.0)
                            .radius(999.0)
                            .bg(bg)
                            .border(1.0, border)
                    })
                    .child(Text(label).style(move || {
                        let theme = use_theme();
                        let (_, _, fg) = resolve_colors(&tone_for_fg);
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(theme.typography.caption.size)
                            .font_weight(600)
                            .color(fg)
                    })),
            )
        }
        "Kbd" => {
            let keys = prop_str(&comp, "keys").unwrap_or("").to_string();
            AnyView::new(
                Node::new()
                    .with(html_semantic(SemanticElement::Kbd))
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .display(Display::InlineFlex)
                            .align_items(FlexAlign::Center)
                            .padding_xy(6.0, 1.0)
                            .radius(4.0)
                            .bg(theme.surface.subtle)
                            .border(1.0, theme.border.default)
                    })
                    .child(Text(keys).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(theme.typography.caption.size)
                            .font_weight(600)
                            .font_family(theme.typography.code.family.css())
                            .color(theme.text.primary)
                    })),
            )
        }
        _ => {
            let tag_label = format!("<{} />", comp.name);
            AnyView::new(Text(tag_label).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .display(Display::Inline)
                    .font_size(theme.typography.ui.size)
                    .color(theme.text.secondary)
            }))
        }
    }
}

fn prop_str<'a>(comp: &'a ComponentNode, name: &str) -> Option<&'a str> {
    match comp.prop(name)? {
        PropValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

fn prop_int(comp: &ComponentNode, name: &str) -> Option<i64> {
    match comp.prop(name)? {
        PropValue::Int(v) => Some(*v),
        _ => None,
    }
}
