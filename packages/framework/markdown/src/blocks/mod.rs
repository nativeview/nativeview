//! Block-level `nativeview-mdx` AST renderer (headings, paragraphs, lists/checklists, GFM tables,
//! blockquotes, rules, code blocks, math, directives, and MDX components).

mod details;
mod list;
mod table;
pub(crate) mod tasks;

use std::rc::Rc;
use std::slice;

use nativeview_abi::FlexAlign;
use nativeview_mdx::{Block, Inline};
use nativeview_reactive::create_effect;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, UserSelect};
use nativeview_ui::{Separator, link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{
    AnyView, AriaProps, MountBudget, Node, ProgressiveHandle, ProgressiveMount, Text, View,
    component,
};

use crate::code_block::CodeBlockView;
use crate::components::ComponentBlockView;
use crate::directives::DirectiveBlockView;
use crate::host::{MarkdownHostContext, test_id_prefix, try_use_markdown_host_context};
use crate::html::{data_slot_mod, focusable_mod, html_data_attrs_with, on_enter};
use crate::inlines::InlinesView;
use crate::math::MathBlockView;
use crate::recipes::{ProseCx, use_prose_cx};
use crate::view::{
    dispatch_anchor_link, dispatch_markdown_link_context, try_use_markdown_callbacks,
};
use details::DetailsBlockView;
use list::ListView;
use table::TableView;
use tasks::task_offsets;

/// Appends `(heading id, top-level block index)` for every heading reachable from `block`.
fn collect_block_anchors(block: &Block, block_idx: usize, out: &mut Vec<(String, usize)>) {
    match block {
        Block::Heading { id, .. } if !id.is_empty() => out.push((id.clone(), block_idx)),
        Block::Blockquote { blocks, .. } | Block::Details { blocks, .. } => {
            for b in blocks {
                collect_block_anchors(b, block_idx, out);
            }
        }
        Block::List { items, .. } => {
            for b in items.iter().flat_map(|item| &item.blocks) {
                collect_block_anchors(b, block_idx, out);
            }
        }
        _ => {}
    }
}

fn find_anchor_in_index(anchors: &[(String, usize)], anchor: &str) -> Option<usize> {
    let target = anchor.trim().trim_start_matches('#');
    if target.is_empty() {
        return None;
    }
    anchors
        .iter()
        .find_map(|(id, idx)| (id == target).then_some(*idx))
}

/// Renders an ordered list of [`Block`] AST nodes with stable scope keys.
///
/// Long documents mount progressively via [`ProgressiveMount`] (first 16 blocks on Frame 1,
/// streaming remaining blocks across follow-up frames) while `#anchor` deep links mount
/// synchronously through the target heading on Frame 1 and SSR mounts 100% eagerly.
#[component]
pub fn BlocksView(
    /// Ordered block AST nodes.
    blocks: Vec<Block>,
    /// Stable prefix for generated child scope keys and test IDs.
    scope_prefix: String,
    /// Number of interactive task checkboxes rendered before these blocks in document order
    /// (`0` for a document root); nested renderers pass each subtree its exact offset.
    #[prop(default)]
    task_base: usize,
    /// Optional reactive `#anchor` getter: Frame 1 mounts synchronously through the matching
    /// heading block, and every later change (a ToC click before progressive mount finishes, a
    /// cached page revisited with a new `#hash`) raises the mount floor through it again.
    #[prop(default)]
    ensure_anchor: Option<Rc<dyn Fn() -> Option<String>>>,
    /// Optional explicit [`MountBudget`] overriding the context default.
    #[prop(default)]
    budget: Option<MountBudget>,
) -> impl View {
    // Resolve the document's prose slots once for every descendant (no-op inside `MarkdownView`).
    let _ = use_prose_cx();
    let mut ensure_idx = None;
    let handle = ensure_anchor.and_then(|read_anchor| {
        let mut anchors = Vec::new();
        for (idx, block) in blocks.iter().enumerate() {
            collect_block_anchors(block, idx, &mut anchors);
        }
        if anchors.is_empty() {
            return None;
        }
        ensure_idx = read_anchor()
            .as_deref()
            .and_then(|a| find_anchor_in_index(&anchors, a));
        let handle = ProgressiveHandle::new();
        let handle_for_fx = handle.clone();
        create_effect(move || {
            if let Some(idx) = read_anchor()
                .as_deref()
                .and_then(|a| find_anchor_in_index(&anchors, a))
            {
                handle_for_fx.ensure_mounted(idx);
            }
        });
        Some(handle)
    });
    let bases = task_offsets(task_base, blocks.iter().map(slice::from_ref));
    let items: Vec<(Block, usize)> = blocks.into_iter().zip(bases).collect();
    let mut progressive = ProgressiveMount::new(items, move |(block, base), idx| {
        AnyView::new(BlockView::new(block, format!("{scope_prefix}-{idx}"), base))
    })
    .ensure_index(ensure_idx)
    .estimated_item_height(48.0);
    if let Some(handle) = handle {
        progressive = progressive.handle(handle);
    }
    if let Some(b) = budget {
        progressive = progressive.budget(b);
    }
    Node::new()
        .style(move || {
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(use_theme().scaled_control_px(16.0))
        })
        .child(progressive)
}

#[component]
fn BlockView(block: Block, scope_key: String, task_base: usize) -> impl View {
    if let Some(custom) = try_use_markdown_callbacks().and_then(|c| c.render_custom_block(&block)) {
        return custom;
    }
    let prose = use_prose_cx();

    match block {
        Block::Heading {
            level,
            id,
            content,
            text,
            ..
        } => heading_view(level, id, content, text, &prose),
        Block::Paragraph { content, .. } => AnyView::new(
            Node::new()
                .data_slot("md-paragraph")
                .class(prose.class(|s| &s.slots.paragraph))
                .child(
                    InlinesView::new(content)
                        .font_size(move || use_theme().typography.docs_body.size.round() as u32)
                        .line_height(move || Some(use_theme().typography.docs_body.line_height)),
                ),
        ),
        Block::CodeBlock(cb) => AnyView::new(CodeBlockView::new(cb, scope_key)),
        Block::Math { latex, .. } => AnyView::new(MathBlockView::new(latex, scope_key)),
        Block::List {
            ordered,
            start,
            items,
            ..
        } => AnyView::new(ListView::new(ordered, start, items, scope_key, task_base)),
        Block::Table {
            alignments,
            headers,
            rows,
            ..
        } => AnyView::new(TableView::new(alignments, headers, rows, scope_key)),
        Block::Blockquote { blocks, .. } => AnyView::new(
            Node::new()
                .data_slot("md-blockquote")
                .aria(AriaProps::new().role(AriaRole::Region))
                .class(prose.class(|s| &s.slots.blockquote))
                .child(
                    Node::new()
                        .data_slot("md-blockquote-accent")
                        .class(prose.class(|s| &s.slots.blockquote_accent)),
                )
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
                            BlocksView::new(blocks, format!("{scope_key}-bq")).task_base(task_base),
                        ),
                ),
        ),
        Block::ThematicBreak { .. } => AnyView::new(
            Separator::new()
                .with(data_slot_mod("md-thematic-break"))
                .class(prose.class(|s| &s.slots.thematic_break)),
        ),
        Block::Directive(dir) => {
            AnyView::new(DirectiveBlockView::new(dir, scope_key).task_base(task_base))
        }
        Block::Component(comp) => {
            AnyView::new(ComponentBlockView::new(comp, scope_key).task_base(task_base))
        }
        Block::Details {
            summary,
            blocks,
            open,
            ..
        } => AnyView::new(
            DetailsBlockView::new(summary, blocks, open, scope_key).task_base(task_base),
        ),
    }
}

/// Heading `#` anchor link (`H2` / `H3`): press, `Enter`, and context-menu dispatch.
fn heading_anchor(
    id: &str,
    heading_text: &str,
    prefix: &str,
    host: Option<MarkdownHostContext>,
) -> Node {
    let anchor_href = format!("#{id}");
    let ctx_href = anchor_href.clone();
    let ctx_label = heading_text.to_owned();
    let anchor_id = id.to_owned();
    let anchor_icon = host
        .as_ref()
        .and_then(MarkdownHostContext::heading_anchor_icon)
        .unwrap_or_else(|| {
            AnyView::new(Text("#").style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.body.size)
                    .font_weight(600)
                    .color(theme.text.secondary)
            }))
        });
    let activate = move || dispatch_anchor_link(host.as_ref(), &anchor_id);
    let press = activate.clone();
    let node = Node::new()
        .test_id(format!("{prefix}-heading-anchor-{id}"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(format!("Link to {heading_text}")),
        )
        .with(focusable_mod())
        .with(link_href_modifier(anchor_href))
        .style(move || {
            let theme = use_theme();
            let hover_bg = theme.state.hover;
            let focus = theme.border.focus;
            with_subtle_nav_states(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(4.0, 4.0)
                    .radius(4.0)
                    .flex_shrink(0.0)
                    .user_select(UserSelect::None)
                    .opacity(0.0)
                    .transition_all()
                    .duration_ms(u32::from(theme.motion.fast_ms))
                    .ease_out(),
                &theme,
                false,
            )
            .on_group_hover_with(|p| p.opacity(1.0))
            .on_hover_with(|p| p.opacity(1.0).bg(hover_bg))
            .on_focus_visible_with(|p| p.opacity(1.0).outline(2.0, focus).outline_offset(2.0))
        })
        .on_press(move |_| press())
        .on_context_menu(move |cx| {
            dispatch_markdown_link_context(&ctx_href, &ctx_label, cx.event().x(), cx.event().y());
        })
        .child(anchor_icon);
    on_enter(node, activate)
}

fn heading_view(
    level: u8,
    id: String,
    content: Vec<Inline>,
    heading_text: String,
    prose: &ProseCx,
) -> AnyView {
    let host = try_use_markdown_host_context();
    let prefix = test_id_prefix();
    let clamped = level.clamp(1, 6);
    let is_toc_heading = clamped == 2 || clamped == 3;
    let anchor_view =
        is_toc_heading.then(|| heading_anchor(&id, &heading_text, prefix, host.clone()));
    let class = if clamped <= 2 {
        prose.class(|s| &s.major_heading)
    } else {
        prose.class(|s| &s.slots.heading)
    };

    let mut container = Node::new()
        .test_id(format!("{prefix}-heading-{id}"))
        .debug_id(id.clone())
        .group()
        .data_slot("md-heading")
        .aria(
            AriaProps::new()
                .role(AriaRole::Heading)
                .label(heading_text)
                .level(clamped),
        )
        .class(class);
    if is_toc_heading {
        let heading_id_attr = id.clone();
        container = container
            .with(html_data_attrs_with(move || {
                vec![(format!("{prefix}-heading-id"), heading_id_attr)]
            }))
            .on_layout(move |cx| {
                if let Some(h) = host.as_ref() {
                    h.on_heading_layout(&id, cx.event().y());
                }
            });
    }
    AnyView::new(
        container
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    )
                    .child(
                        Node::new()
                            .style(TypedStyle::new().flex_shrink(1.0).min_width_px(0.0))
                            .child(
                                InlinesView::new(content)
                                    .font_size(move || {
                                        let theme = use_theme();
                                        let sz = match clamped {
                                            1 => theme.typography.display_sm.size,
                                            2 => theme.typography.heading.size,
                                            _ => theme.typography.docs_body.size,
                                        };
                                        sz.round() as u32
                                    })
                                    .bold(true),
                            ),
                    )
                    .child(anchor_view),
            ),
    )
}
