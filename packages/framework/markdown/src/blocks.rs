//! Block-level `nativeview-mdx` AST renderer (headings, paragraphs, lists/checklists, GFM tables,
//! blockquotes, rules, code blocks, math, directives, and MDX components).

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_mdx::{Block, DirectiveBlock, ListItem, MdxTableAlign};
use nativeview_reactive::{provide_context, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, UserSelect};
use nativeview_ui::{
    PressActivationKeys, Pressable, Separator, Table, TableAlign as UiTableAlign, TableBody,
    TableCell, TableHead, TableHeaderCell, TableHeaderScope, TableRow, link_href_modifier,
    use_theme, with_pressable_states, with_subtle_nav_states,
};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::code_block::CodeBlockView;
use crate::components::ComponentBlockView;
use crate::directives::DirectiveBlockView;
use crate::host::try_use_markdown_host_context;
use crate::html::{data_slot_mod, focusable_mod, html_data_attrs};
use crate::inlines::{InlinesView, inlines_plain_text};
use crate::math::MathBlockView;
use crate::recipes::{
    resolve_prose_slots, try_use_markdown_recipe_theme, try_use_prose_slot_overrides,
};
use crate::view::{
    dispatch_anchor_link, dispatch_markdown_link_context, dispatch_toggle_task,
    try_use_markdown_callbacks,
};

/// Document-order task-item numbering: `base` plus the rank of an item's (absolute, 1-based)
/// source line among all task-item lines of the rendered document.
#[derive(Clone)]
struct TaskIndex {
    base: usize,
    lines: Rc<[usize]>,
}

impl TaskIndex {
    fn of(&self, line: usize) -> usize {
        self.base + self.lines.partition_point(|&l| l < line)
    }
}

/// Visits the source line of every GFM task item in `blocks`, including items nested inside
/// lists, blockquotes, directives, and MDX components.
fn visit_task_lines<F: FnMut(usize)>(blocks: &[Block], f: &mut F) {
    for block in blocks {
        match block {
            Block::List { items, .. } => {
                for item in items {
                    if item.checked.is_some() {
                        f(item.line);
                    }
                    visit_task_lines(&item.blocks, f);
                }
            }
            Block::Blockquote { blocks, .. }
            | Block::Directive(
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. },
            ) => visit_task_lines(blocks, f),
            Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
                items.iter().for_each(|i| visit_task_lines(&i.blocks, f));
            }
            Block::Directive(DirectiveBlock::Steps { items, .. }) => {
                items.iter().for_each(|i| visit_task_lines(&i.blocks, f));
            }
            Block::Directive(DirectiveBlock::Cards { items, .. }) => {
                items.iter().for_each(|i| visit_task_lines(&i.blocks, f));
            }
            Block::Component(comp) => visit_task_lines(&comp.children, f),
            _ => {}
        }
    }
}

/// Number of GFM task items in `blocks` (used as the task-index base of a streaming tail).
pub(crate) fn count_task_items(blocks: &[Block]) -> usize {
    let mut n = 0;
    visit_task_lines(blocks, &mut |_| n += 1);
    n
}

/// Provides document-order task numbering for `blocks`, offset by `base` preceding tasks.
pub(crate) fn provide_task_index(blocks: &[Block], base: usize) {
    let mut lines = Vec::new();
    visit_task_lines(blocks, &mut |line| lines.push(line));
    lines.sort_unstable();
    provide_context(TaskIndex {
        base,
        lines: lines.into(),
    });
}

#[inline]
fn task_toggle_enabled() -> bool {
    try_use_markdown_callbacks().is_some_and(|c| c.on_toggle_task.is_some())
}

/// Renders an ordered list of [`Block`] AST nodes with stable scope keys.
#[component]
pub fn BlocksView(
    /// Ordered block AST nodes.
    blocks: Vec<Block>,
    /// Stable prefix for generated child scope keys and test IDs.
    scope_prefix: String,
) -> impl View {
    if task_toggle_enabled() && try_use_context::<TaskIndex>().is_none() {
        provide_task_index(&blocks, 0);
    }
    let children: Vec<AnyView> = blocks
        .into_iter()
        .enumerate()
        .map(|(idx, block)| AnyView::new(BlockView::new(block, format!("{scope_prefix}-{idx}"))))
        .collect();
    Node::new()
        .style(move || {
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(use_theme().scaled_control_px(14.0))
        })
        .children(children)
}

#[component]
fn BlockView(block: Block, scope_key: String) -> impl View {
    let host = try_use_markdown_host_context();
    let recipe_theme = try_use_markdown_recipe_theme();
    let slot_overrides = try_use_prose_slot_overrides();

    if let Some(custom) = try_use_markdown_callbacks().and_then(|c| c.render_custom_block(&block)) {
        return custom;
    }

    match block {
        Block::Heading {
            level,
            id,
            content,
            text: heading_text,
            ..
        } => {
            let clamped = level.clamp(1, 6);
            let tid = format!("docs-heading-{id}");
            let top_pad = if clamped <= 2 { 10.0 } else { 4.0 };
            let is_toc_heading = clamped == 2 || clamped == 3;
            let anchor_href = format!("#{id}");
            let anchor_id = id.clone();
            let anchor_tid = format!("docs-heading-anchor-{id}");
            let host_for_anchor = host.clone();
            let host_for_layout = host;
            let heading_attrs = is_toc_heading
                .then(|| html_data_attrs(vec![("docs-heading-id".to_owned(), id.clone())]));
            let anchor_view = is_toc_heading.then(|| {
                let ctx_href = anchor_href.clone();
                let ctx_label = heading_text.clone();
                Node::new()
                    .test_id(anchor_tid)
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Link)
                            .label(format!("Link to {heading_text}")),
                    )
                    .with(focusable_mod())
                    .with(link_href_modifier(anchor_href))
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .padding_xy(5.0, 2.0)
                                .radius(4.0)
                                .flex_shrink(0.0)
                                .user_select(UserSelect::None),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| {
                        dispatch_anchor_link(host_for_anchor.as_ref(), &anchor_id);
                    })
                    .on_context_menu(move |cx| {
                        dispatch_markdown_link_context(
                            &ctx_href,
                            &ctx_label,
                            cx.event().x(),
                            cx.event().y(),
                        );
                    })
                    .child(Text("#").style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.body.size)
                            .font_weight(600)
                            .color(theme.text.secondary)
                    }))
            });
            let sep_view = (clamped == 2).then(Separator::new);

            let layout_heading_id = is_toc_heading.then(|| id.clone());
            let mut container = Node::new()
                .test_id(tid)
                .debug_id(id)
                .data_slot("md-heading")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Heading)
                        .label(heading_text)
                        .level(clamped),
                )
                .class(move || resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).heading)
                .style(TypedStyle::new().padding_y(top_pad));
            if let Some(attrs) = heading_attrs {
                container = container.with(attrs);
            }
            if let Some(hid) = layout_heading_id {
                container = container.on_layout(move |cx| {
                    if let Some(h) = host_for_layout.as_ref() {
                        h.on_heading_layout(&hid, cx.event().y());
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
                                    .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                                    .child(
                                        InlinesView::new(content)
                                            .font_size(move || {
                                                let theme = use_theme();
                                                let sz = match clamped {
                                                    1 => theme.typography.display_sm.size,
                                                    2 => theme.typography.heading.size,
                                                    3 => theme.typography.title.size,
                                                    4 => theme.typography.docs_body.size,
                                                    5 => theme.typography.body.size,
                                                    _ => theme.typography.ui.size,
                                                };
                                                sz.round() as u32
                                            })
                                            .bold(true),
                                    ),
                            )
                            .child(anchor_view),
                    )
                    .child(sep_view),
            )
        }
        Block::Paragraph { content, .. } => AnyView::new(
            Node::new()
                .data_slot("md-paragraph")
                .class(move || resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).paragraph)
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
        } => AnyView::new(ListView::new(ordered, start, items, scope_key)),
        Block::Table {
            alignments,
            headers,
            rows,
            ..
        } => AnyView::new(TableView::new(alignments, headers, rows, scope_key)),
        Block::Blockquote { blocks, .. } => {
            let ov_accent = slot_overrides.clone();
            AnyView::new(
                Node::new()
                    .data_slot("md-blockquote")
                    .aria(AriaProps::new().role(AriaRole::Region))
                    .class(move || {
                        resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).blockquote
                    })
                    .child(
                        Node::new()
                            .data_slot("md-blockquote-accent")
                            .class(move || {
                                resolve_prose_slots(recipe_theme, ov_accent.as_ref())
                                    .blockquote_accent
                            }),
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
                            .child(BlocksView::new(blocks, format!("{scope_key}-bq"))),
                    ),
            )
        }
        Block::ThematicBreak { .. } => AnyView::new(
            Separator::new()
                .margin(6.0)
                .with(data_slot_mod("md-thematic-break"))
                .class(move || {
                    resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).thematic_break
                }),
        ),
        Block::Directive(dir) => AnyView::new(DirectiveBlockView::new(dir, scope_key)),
        Block::Component(comp) => AnyView::new(ComponentBlockView::new(comp, scope_key)),
    }
}

#[component]
fn ListView(ordered: bool, start: usize, items: Vec<ListItem>, scope_prefix: String) -> impl View {
    let recipe_theme = try_use_markdown_recipe_theme();
    let slot_overrides = try_use_prose_slot_overrides();
    let task_index = task_toggle_enabled()
        .then(try_use_context::<TaskIndex>)
        .flatten();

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
            let ov_item = slot_overrides.clone();
            let ov_marker = slot_overrides.clone();
            let marker_text = Text(marker)
                .class(move || resolve_prose_slots(recipe_theme, ov_marker.as_ref()).list_marker)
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
            let marker_view = match (checked, task_index.as_ref()) {
                (Some(is_checked), Some(ti)) => AnyView::new(task_checkbox(
                    ti.of(item.line),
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
                    .class(move || resolve_prose_slots(recipe_theme, ov_item.as_ref()).list_item)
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
                            .child(BlocksView::new(
                                item.blocks,
                                format!("{scope_prefix}-li-{idx}"),
                            )),
                    ),
            )
        })
        .collect();

    Node::new()
        .data_slot("md-list")
        .aria(AriaProps::new().role(AriaRole::List))
        .class(move || resolve_prose_slots(recipe_theme, slot_overrides.as_ref()).list)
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
fn task_checkbox(index: usize, checked: bool, label: String, glyph: AnyView) -> impl View {
    Pressable::builder()
        .test_id(format!("md-task-checkbox-{index}"))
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

#[component]
fn TableView(
    alignments: Vec<MdxTableAlign>,
    headers: Vec<Vec<nativeview_mdx::Inline>>,
    rows: Vec<Vec<Vec<nativeview_mdx::Inline>>>,
    scope_key: String,
) -> impl View {
    let cell_align = |col: usize| -> UiTableAlign {
        match alignments.get(col).copied().unwrap_or(MdxTableAlign::None) {
            MdxTableAlign::Center => UiTableAlign::Center,
            MdxTableAlign::Right => UiTableAlign::Right,
            MdxTableAlign::Left | MdxTableAlign::None => UiTableAlign::Left,
        }
    };

    let col_count = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let total_rows = rows.len() + usize::from(!headers.is_empty());
    let body_row_base = if headers.is_empty() { 1 } else { 2 };
    let min_table_w = if col_count >= 3 {
        (col_count as u32).saturating_mul(135).min(680)
    } else {
        0
    };
    let table_style = (min_table_w > 0).then(|| TypedStyle::new().min_width_px(min_table_w as f32));

    let head_el = (!headers.is_empty()).then(|| {
        let th_cells: Vec<AnyView> = headers
            .into_iter()
            .enumerate()
            .map(|(col_idx, cell)| {
                AnyView::new(
                    TableHeaderCell::new()
                        .scope(TableHeaderScope::Col)
                        .align(cell_align(col_idx))
                        .col_index((col_idx + 1) as u32)
                        .children(
                            InlinesView::new(cell)
                                .font_size(move || use_theme().typography.ui.size.round() as u32)
                                .bold(true),
                        ),
                )
            })
            .collect();
        AnyView::new(TableHead::new().children(TableRow::new().row_index(1u32).children(th_cells)))
    });

    let body_el = (!rows.is_empty()).then(|| {
        let tr_views: Vec<AnyView> = rows
            .into_iter()
            .enumerate()
            .map(|(row_idx, row)| {
                let td_cells: Vec<AnyView> = row
                    .into_iter()
                    .enumerate()
                    .map(|(col_idx, cell)| {
                        AnyView::new(
                            TableCell::new()
                                .align(cell_align(col_idx))
                                .col_index((col_idx + 1) as u32)
                                .children(InlinesView::new(cell).font_size(move || {
                                    use_theme().typography.ui.size.round() as u32
                                })),
                        )
                    })
                    .collect();
                AnyView::new(
                    TableRow::new()
                        .row_index((row_idx + body_row_base) as u32)
                        .even(row_idx % 2 == 1)
                        .children(td_cells),
                )
            })
            .collect();
        AnyView::new(TableBody::new().children(tr_views))
    });

    let sections: Vec<AnyView> = [head_el, body_el].into_iter().flatten().collect();

    Table::new()
        .wrapper_test_id(format!("docs-table-wrap-{scope_key}"))
        .test_id(format!("docs-table-{scope_key}"))
        .striped(true)
        .row_count((total_rows > 0).then_some(total_rows as u32))
        .col_count((col_count > 0).then_some(col_count as u32))
        .nv_style(table_style)
        .children(sections)
}
