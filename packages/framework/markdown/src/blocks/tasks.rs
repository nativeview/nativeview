//! Deterministic GFM task-item numbering.
//!
//! Every renderer that nests blocks receives an explicit `task_base` (the number of interactive
//! task checkboxes rendered before it in document order) and hands each child subtree its exact
//! base offset. Counting mirrors what the renderers actually emit (only `<Tab>` / `<Step>` /
//! `<Card>` children of `<Tabs>` / `<Steps>` / `<Cards>`, demo fallbacks only when no host renders
//! the demo), so indices are `0, 1, 2, ...` in document order independent of source lines, and
//! every `MarkdownView` / `StreamingMarkdownView` starts its own numbering at `0`.

use nativeview_mdx::{Block, DirectiveBlock, ListItem};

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
    let mut n = 0;
    visit_tasks(blocks, demo_fallback, &mut |_| n += 1);
    n
}

/// Visits every rendered GFM task item of `blocks` in document order (the order renderers number
/// their checkboxes), descending exactly into the subtrees that render: only `<Tab>` / `<Step>` /
/// `<Card>` children of `<Tabs>` / `<Steps>` / `<Cards>`, and demo fallbacks only when
/// `demo_fallback` is set.
pub(crate) fn visit_tasks(blocks: &[Block], demo_fallback: bool, f: &mut impl FnMut(&ListItem)) {
    for block in blocks {
        match block {
            Block::List { items, .. } => {
                for item in items {
                    if item.checked.is_some() {
                        f(item);
                    }
                    visit_tasks(&item.blocks, demo_fallback, f);
                }
            }
            Block::Blockquote { blocks, .. }
            | Block::Directive(
                DirectiveBlock::Callout { blocks, .. } | DirectiveBlock::Custom { blocks, .. },
            ) => visit_tasks(blocks, demo_fallback, f),
            Block::Directive(DirectiveBlock::Demo { blocks, .. }) => {
                if demo_fallback {
                    visit_tasks(blocks, demo_fallback, f);
                }
            }
            Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
                items
                    .iter()
                    .for_each(|i| visit_tasks(&i.blocks, demo_fallback, f));
            }
            Block::Directive(DirectiveBlock::Steps { items, .. }) => {
                items
                    .iter()
                    .for_each(|i| visit_tasks(&i.blocks, demo_fallback, f));
            }
            Block::Directive(DirectiveBlock::Cards { items, .. }) => {
                items
                    .iter()
                    .for_each(|i| visit_tasks(&i.blocks, demo_fallback, f));
            }
            Block::Component(comp) => rendered_component_children(comp, demo_fallback)
                .into_iter()
                .for_each(|children| visit_tasks(children, demo_fallback, f)),
            Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::CodeBlock(_)
            | Block::Math { .. }
            | Block::Table { .. }
            | Block::ThematicBreak { .. } => {}
        }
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
