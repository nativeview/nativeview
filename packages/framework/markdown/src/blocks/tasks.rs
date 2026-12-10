//! Deterministic GFM task-item numbering.
//!
//! Every renderer that nests blocks receives an explicit `task_base` (the number of interactive
//! task checkboxes rendered before it in document order) and hands each child subtree its exact
//! base offset. Counting mirrors what the renderers actually emit (only `<Tab>` / `<Step>` /
//! `<Card>` children of `<Tabs>` / `<Steps>` / `<Cards>`, demo fallbacks only when no host renders
//! the demo), so indices are `0, 1, 2, ...` in document order independent of source lines, and
//! every `MarkdownView` / `StreamingMarkdownView` starts its own numbering at `0`.

use nativeview_mdx::{Block, DirectiveBlock};

use crate::components::rendered_component_children;
use crate::host::try_use_markdown_host_context;
use crate::view::try_use_markdown_callbacks;

/// `true` when an enclosing view handles `on_toggle_task` (task checkboxes are interactive).
#[inline]
pub(crate) fn task_toggle_enabled() -> bool {
    try_use_markdown_callbacks().is_some_and(|c| c.on_toggle_task.is_some())
}

/// `true` when `:::demo` / `<LiveDemo>` fallback blocks render (no host demo renderer).
#[inline]
pub(crate) fn demo_fallback_rendered() -> bool {
    try_use_markdown_host_context().is_none()
}

/// Number of task checkboxes rendered for `blocks`.
pub(crate) fn count_tasks(blocks: &[Block], demo_fallback: bool) -> usize {
    blocks.iter().map(|b| block_tasks(b, demo_fallback)).sum()
}

fn block_tasks(block: &Block, demo_fallback: bool) -> usize {
    let nested = |blocks: &[Block]| count_tasks(blocks, demo_fallback);
    match block {
        Block::List { items, .. } => items
            .iter()
            .map(|item| usize::from(item.checked.is_some()) + nested(&item.blocks))
            .sum(),
        Block::Blockquote { blocks, .. }
        | Block::Directive(
            DirectiveBlock::Callout { blocks, .. } | DirectiveBlock::Custom { blocks, .. },
        ) => nested(blocks),
        Block::Directive(DirectiveBlock::Demo { blocks, .. }) => {
            if demo_fallback {
                nested(blocks)
            } else {
                0
            }
        }
        Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
            items.iter().map(|i| nested(&i.blocks)).sum()
        }
        Block::Directive(DirectiveBlock::Steps { items, .. }) => {
            items.iter().map(|i| nested(&i.blocks)).sum()
        }
        Block::Directive(DirectiveBlock::Cards { items, .. }) => {
            items.iter().map(|i| nested(&i.blocks)).sum()
        }
        Block::Component(comp) => rendered_component_children(comp, demo_fallback)
            .into_iter()
            .map(nested)
            .sum(),
        Block::Heading { .. }
        | Block::Paragraph { .. }
        | Block::CodeBlock(_)
        | Block::Math { .. }
        | Block::Table { .. }
        | Block::ThematicBreak { .. } => 0,
    }
}

/// Task base offset of each block group rendered in order after `base` preceding tasks (all
/// `base` when task toggling is disabled, skipping the count).
pub(crate) fn task_offsets<'a>(
    base: usize,
    groups: impl IntoIterator<Item = &'a [Block]>,
) -> Vec<usize> {
    let enabled = task_toggle_enabled();
    let demo_fallback = demo_fallback_rendered();
    let mut next = base;
    groups
        .into_iter()
        .map(|group| {
            let at = next;
            if enabled {
                next += count_tasks(group, demo_fallback);
            }
            at
        })
        .collect()
}
