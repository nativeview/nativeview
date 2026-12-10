//! Ordered / unordered lists and interactive GFM task checkboxes.

use nativeview_abi::ColorRgba;
use nativeview_mdx::{Block, ListItem};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, UserSelect};
use nativeview_ui::{PressActivationKeys, Pressable, use_theme, with_pressable_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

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
            let marker = match item.checked {
                Some(true) => "☑".to_string(),
                Some(false) => "☐".to_string(),
                None if ordered => format!("{}.", start + idx),
                None => "•".to_string(),
            };
            let checked = item.checked;
            let checked_aria = checked.map(|c| {
                if c {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }
            });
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
            let marker_text = Text(marker)
                .class(prose.class(|s| &s.slots.list_marker))
                .style(move || {
                    let theme = use_theme();
                    let marker_color = match checked {
                        Some(true) => theme.status.success.text,
                        Some(false) => theme.text.secondary,
                        None => theme.status.accent.text,
                    };
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .line_height_ratio(theme.typography.docs_body.line_height)
                        .color(marker_color)
                        .min_width_px(theme.scaled_control_px(18.0))
                        .user_select(UserSelect::None)
                });
            let marker_view = match (checked, task_index) {
                (Some(is_checked), Some(index)) if interactive => AnyView::new(task_checkbox(
                    format!("{prefix}-task-checkbox-{index}"),
                    index,
                    is_checked,
                    task_label(&item),
                    AnyView::new(marker_text),
                )),
                _ => AnyView::new(marker_text.data_slot("md-list-marker")),
            };
            AnyView::new(
                Node::new()
                    .data_slot("md-list-item")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::ListItem)
                            .checked(checked_aria),
                    )
                    .class(prose.class(|s| &s.slots.list_item))
                    .child(marker_view)
                    .child(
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

    Node::new()
        .data_slot("md-list")
        .aria(AriaProps::new().role(AriaRole::List))
        .class(prose.class(|s| &s.slots.list))
        .children(item_views)
}

/// Accessible label of a task item: the plain text of its leading paragraph.
fn task_label(item: &ListItem) -> String {
    match item.blocks.first() {
        Some(Block::Paragraph { content, .. }) => inlines_plain_text(content),
        _ => format!("Task {}", item.line),
    }
}

/// Interactive GFM task checkbox (`AriaRole::Checkbox`, `aria-checked`, focusable, pointer press
/// and `Enter` / `Space` activation) dispatching `on_toggle_task(index, !checked)`.
fn task_checkbox(
    test_id: String,
    index: usize,
    checked: bool,
    label: String,
    glyph: AnyView,
) -> impl View {
    Pressable::builder()
        .test_id(test_id)
        .data_slot("md-list-marker")
        .aria_role(AriaRole::Checkbox)
        .aria_checked(Some(if checked {
            AriaTriState::True
        } else {
            AriaTriState::False
        }))
        .activation_keys(PressActivationKeys::EnterAndSpace)
        .accessibility_label(label)
        .nv_style(move || {
            let theme = use_theme();
            Some(with_pressable_states(
                TypedStyle::new()
                    .radius(4.0)
                    .flex_shrink(0.0)
                    .user_select(UserSelect::None),
                &theme,
                ColorRgba::TRANSPARENT,
                false,
            ))
        })
        .on_press(move |()| dispatch_toggle_task(index, !checked))
        .children(glyph)
        .build()
}
