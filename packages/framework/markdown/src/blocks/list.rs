//! Ordered / unordered lists and GFM task lists.
//!
//! Lists use the engine's list primitive: `<ol start>` / `<ul>` semantics, and markers the engine
//! numbers (`list-decimal` / `list-disc`, accent marker color). Task items show a checkbox
//! instead of a marker: interactive with `on_toggle_task`, read-only (disabled) otherwise.

use nativeview_mdx::{Block, ListItem};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, ListStyleType, UserSelect};
use nativeview_ui::{Checkbox, CheckboxState, use_theme};
use nativeview_view::{AnyView, AriaProps, ListMarker, Node, View, component};

use super::BlocksView;
use super::tasks::{count_tasks, demo_fallback_rendered, task_toggle_enabled};
use crate::host::test_id_prefix;
use crate::inlines::inlines_plain_text;
use crate::recipes::use_prose_cx;
use crate::view::dispatch_toggle_task;

#[component]
pub(super) fn ListView(
    ordered: bool,
    start: usize,
    items: Vec<ListItem>,
    scope_prefix: String,
    /// Task checkboxes rendered before this list in document order.
    task_base: usize,
) -> impl View {
    let prose = use_prose_cx();
    let interactive = task_toggle_enabled();
    let demo_fallback = demo_fallback_rendered();
    let prefix = test_id_prefix();
    let mut next_task = task_base;

    let item_views: Vec<AnyView> = items
        .into_iter()
        .enumerate()
        .map(|(idx, item)| {
            let checked = item.checked;
            // Document order: the item's own checkbox precedes tasks nested in its body.
            let task_index = checked.is_some().then(|| {
                let at = next_task;
                next_task += 1;
                at
            });
            let body_base = next_task;
            if interactive {
                next_task += count_tasks(&item.blocks, demo_fallback);
            }
            let checkbox = checked.map(|is_checked| {
                let mut cb = Checkbox::builder()
                    .checked(CheckboxState::from(is_checked))
                    .accessibility_label(task_label(&item))
                    .disabled(!interactive)
                    .nv_style(
                        TypedStyle::new()
                            .flex_shrink(0.0)
                            .user_select(UserSelect::None),
                    );
                if interactive && let Some(index) = task_index {
                    cb = cb
                        .test_id(format!("{prefix}-task-checkbox-{index}"))
                        .on_change(move |next: bool| dispatch_toggle_task(index, next));
                }
                AnyView::new(cb.build())
            });
            let mut li = Node::new()
                .data_slot("md-list-item")
                .aria(AriaProps::new().role(AriaRole::ListItem))
                .class(prose.class(|s| &s.slots.list_item))
                .child(
                    ListMarker()
                        .data_slot("md-list-marker")
                        .class(prose.class(|s| &s.slots.list_marker))
                        // The marker sits on the item's first line: give it the body text's
                        // size and line height.
                        .style(|| {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.body.size)
                                .line_height_ratio(theme.typography.docs_body.line_height)
                        }),
                );
            if checkbox.is_some() {
                // A task shows its checkbox, not a marker.
                li = li.style(TypedStyle::new().list_style_type(ListStyleType::None));
            }
            AnyView::new(
                li.children(checkbox).child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .min_width_px(0.0)
                                .flex_col()
                                .gap(6.0),
                        )
                        .child(
                            BlocksView::new(item.blocks, format!("{scope_prefix}-li-{idx}"))
                                .task_base(body_base),
                        ),
                ),
            )
        })
        .collect();

    let start = i32::try_from(start).unwrap_or(i32::MAX);
    Node::new()
        .data_slot("md-list")
        .aria(
            AriaProps::new()
                .role(AriaRole::List)
                .ordered(ordered)
                .list_start((ordered && start != 1).then_some(start)),
        )
        .class(prose.class(|s| &s.slots.list))
        .style(move || {
            TypedStyle::new()
                .list_style_type(if ordered {
                    ListStyleType::Decimal
                } else {
                    ListStyleType::Disc
                })
                .marker_color(use_theme().status.accent.text)
        })
        .children(item_views)
}

/// Accessible label of a task item: the plain text of its leading paragraph.
fn task_label(item: &ListItem) -> String {
    match item.blocks.first() {
        Some(Block::Paragraph { content, .. }) => inlines_plain_text(content),
        _ => format!("Task {}", item.line),
    }
}
