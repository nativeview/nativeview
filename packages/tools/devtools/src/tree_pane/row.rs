//! One Elements row, including its disclosure control and inspection metadata.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_engine::devtools::TreeNodeInfo;
use nativeview_reactive::{ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, WhiteSpace};
use nativeview_view::{Node, Show, Text, View};

use super::{DevToolsPalette, DevToolsState, MONO_FONT, ellipsized_label};

/// Preserve the full disclosure and ID even at the deepest supported indentation.
const INDENT_LEVELS: u16 = 20;
const INDENT_STEP: f32 = 12.0;

fn token() -> TypedStyle {
    TypedStyle::new()
        .flex_shrink(0.0)
        .white_space(WhiteSpace::NoWrap)
}

fn preview(width: f32) -> TypedStyle {
    // Limit a single name or preview to one pane of horizontal scrolling.
    ellipsized_label().flex_shrink(0.0).max_width_px(width)
}

pub(super) fn tree_row_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    row: ReadSignal<TreeNodeInfo>,
) -> impl View {
    let node = untrack(|| row.get());
    let nid = node.node_id.raw();
    let pane = state.source.structure.pane_size;
    let has_children = node.child_count > 0;
    let tag_label = format!("<{}>", node.primary_table);
    let id_label = format!("#{nid}");
    // Show the `[Component]` pill only when entering a component boundary (differs from parent)
    // so nested subtrees stay clean while `TreeSnapshot` and breadcrumbs retain the full stack.
    let comp_label = node.component.filter(|name| {
        untrack(|| {
            state.tree.with(|tree| {
                let parent = tree
                    .as_ref()
                    .and_then(|t| t.nodes.iter().find(|p| p.node_id == node.parent_id));
                parent.and_then(|p| p.component.as_ref()) != Some(name)
            })
        })
    });

    let s_sel = state.clone();
    let s_click = state.clone();
    let s_hover = state.clone();
    let s_toggle = state.clone();
    let s_collapsed = state.clone();

    let row_node = Node::new()
        .test_id(format!("nv-dt-row-{nid}"))
        .style(move || {
            let p = pal();
            let is_selected = s_sel.selected_id.get() == Some(nid);
            let is_hovered = s_sel.hovered_id.get() == Some(nid);
            // Reserve at least two thirds of the pane for content. Keep levels distinct
            // as the dock resizes, including when a keyed row moves to another depth.
            let step = INDENT_STEP.min(pane.get().0 / (3.0 * f32::from(INDENT_LEVELS)));
            let indent = row.with(|r| f32::from(r.depth.min(INDENT_LEVELS))) * step;
            let base = TypedStyle::new()
                .flex_shrink(0.0)
                .position_relative()
                .cursor(CursorKind::Pointer)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(5.0)
                .padding_y(3.0)
                .padding_inline_start(6.0 + indent)
                .padding_inline_end(6.0)
                .border_radius(4.0)
                .bg(if is_selected {
                    p.bg_selected
                } else if is_hovered {
                    p.bg_elevated
                } else {
                    ColorRgba::TRANSPARENT
                });
            crate::structure::drag_view::apply_row_drag_style(
                base,
                s_sel.drag_indicator_for_row(nid),
                p,
            )
        })
        .on_press(move |_| {
            if !s_click.consume_suppressed_tree_press() {
                s_click.select_node(nid);
            }
        })
        .on_pointer(InteractionEvent::PointerEnter, move |_| {
            s_hover.hover_node(Some(nid));
        });

    crate::structure::drag_view::attach_row_drag_handlers(row_node, state.clone(), nid)
        .child(crate::structure::drag_view::drop_line_view(
            state.clone(),
            pal,
            nid,
            true,
        ))
        .child(crate::structure::drag_view::drop_line_view(
            state, pal, nid, false,
        ))
        .child(
            // Expand/collapse disclosure chevron
            Node::new()
                .test_id(format!("nv-dt-toggle-{nid}"))
                .style(move || {
                    let p = pal();
                    token()
                        .width_px(14.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .font_size(10.0)
                        .text_color(p.text_muted)
                })
                .on_pointer(InteractionEvent::PointerDown, move |cx| {
                    if has_children {
                        cx.stop_propagation();
                    }
                })
                .on_press(move |cx| {
                    if has_children {
                        cx.stop_propagation();
                        s_toggle.toggle_collapse(nid);
                    }
                })
                .child(Text(move || {
                    if !has_children {
                        "·"
                    } else if s_collapsed.collapsed.get().contains(&nid) {
                        "▸"
                    } else {
                        "▾"
                    }
                })),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    token()
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(p.text_muted)
                })
                .child(Text(id_label)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    token()
                        .font_family(MONO_FONT)
                        .font_size(11.0)
                        .font_weight(600)
                        .text_color(p.tag)
                })
                .child(Text(tag_label)),
        )
        .child(comp_label.map(|name| {
            Node::new()
                .style(move || {
                    let p = pal();
                    preview(pane.get().0)
                        .padding_xy(4.0, 1.0)
                        .border_radius(3.0)
                        .bg(p.component_bg)
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .font_weight(600)
                        .text_color(p.component)
                })
                .child(Text(name))
        }))
        .child(node.test_id.map(|tid| {
            Node::new()
                .style(move || {
                    preview(pane.get().0)
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(pal().attr)
                })
                .child(Text(format!("#{tid}")))
        }))
        .child(node.text_preview.map(|text| {
            Node::new()
                .style(move || preview(pane.get().0).font_size(10.5).text_color(pal().text))
                .child(Text(format!("{text:?}")))
        }))
        .child(Show::new(
            move || row.with(|r| r.warnings != 0),
            move || {
                Node::new()
                    .style(move || {
                        let p = pal();
                        token()
                            .padding_xy(4.0, 1.0)
                            .border_radius(3.0)
                            .bg(p.warn_bg)
                            .font_size(9.5)
                            .font_weight(700)
                            .text_color(p.warn)
                    })
                    .child(Text("WARN"))
            },
        ))
        .child(Show::new(
            move || row.with(|r| r.has_overrides),
            move || {
                Node::new()
                    .style(move || {
                        let p = pal();
                        token()
                            .padding_xy(4.0, 1.0)
                            .border_radius(3.0)
                            .bg(p.edited_bg)
                            .font_size(9.5)
                            .font_weight(700)
                            .text_color(p.edited)
                    })
                    .child(Text("edited"))
            },
        ))
        .child(Show::new(
            move || row.with(|r| r.rect.is_some()),
            move || {
                Node::new()
                    .style(move || {
                        let p = pal();
                        token()
                            .font_family(MONO_FONT)
                            .font_size(10.0)
                            .text_color(p.text_muted)
                    })
                    .child(Text(move || {
                        row.with(|r| r.rect)
                            .map(|r| format!("{:.0}×{:.0}", r.width, r.height))
                            .unwrap_or_default()
                    }))
            },
        ))
}
