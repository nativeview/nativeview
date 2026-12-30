//! One Elements row, including its disclosure control and inspection metadata.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_engine::devtools::TreeNodeInfo;
use nativeview_reactive::{Memo, ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, WhiteSpace};
use nativeview_view::{AriaProps, Match, Node, Show, Text, View};

use super::{DevToolsPalette, DevToolsState, MONO_FONT, ellipsized_label};

/// Keep the default rhythm until the deepest disclosure would consume
/// more than half of the pane. Before measurement use natural spacing.
pub(super) fn indent_step(width: f32, depth: u16) -> f32 {
    const STEP: f32 = 12.;
    if width > 0. && depth > 0 {
        STEP.min(width / (2. * f32::from(depth)))
    } else {
        STEP
    }
}

fn token() -> TypedStyle {
    TypedStyle::new()
        .flex_shrink(0.0)
        .white_space(WhiteSpace::NoWrap)
}

fn preview(width: f32) -> TypedStyle {
    // Limit a single name or preview to one pane of horizontal scrolling.
    let style = ellipsized_label().flex_shrink(0.);
    if width > 0. {
        style.max_width_px(width)
    } else {
        style
    }
}

pub(super) fn tree_row_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    row: ReadSignal<TreeNodeInfo>,
    indent_step: Memo<f32>,
) -> impl View {
    let nid = untrack(|| row.with(|r| r.node_id.raw()));
    let pane = state.source.structure.pane_width;
    let has_children = move || row.with(|r| r.child_count > 0);
    let id_label = format!("#{nid}");

    let s_sel = state.clone();
    let s_click = state.clone();
    let s_hover = state.clone();
    let s_toggle = state.clone();
    let collapsed = state.collapsed;
    let query = state.search_query;
    let selected = state.selected_id;
    let is_selected = Memo::new(move || selected.get() == Some(nid));
    let expanded =
        move || !query.with(|q| q.trim().is_empty()) || !collapsed.with(|set| set.contains(&nid));

    let rows = state.rows;
    rows.track(nid);
    let row_node = Node::new()
        .on_layout(move |cx| rows.measure(nid, cx.event().y(), cx.event().height()))
        .debug_id(format!("nv-dt-row-{nid}"))
        .test_id(format!("nv-dt-row-{nid}"))
        .aria(
            AriaProps::new()
                .role(AriaRole::TreeItem)
                .level(move || row.with(|r| Some(r.depth.min(254) as u8 + 1)))
                .expanded(move || has_children().then(|| AriaTriState::from(expanded())))
                .selected(move || Some(AriaTriState::from(is_selected.get()))),
        )
        .style(move || {
            let p = pal();
            let is_selected = is_selected.get();
            let is_hovered = s_sel.hovered_id.get() == Some(nid);
            let indent = row.with(|r| f32::from(r.depth)) * indent_step.get();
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
            // An inset outline survives forced colors and horizontal scrolling
            // without moving the label or competing with adjacent rows.
            let base = if is_selected {
                base.outline(1.5, p.accent).outline_offset(-1.5)
            } else {
                base
            };
            crate::structure::drag_view::apply_row_drag_style(
                base,
                s_sel.drag_indicator_for_row(nid),
                p,
            )
        })
        .on_press(move |_| {
            if !s_click.consume_suppressed_tree_press() {
                s_click.pin_tree_row(nid);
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
                    if has_children() {
                        cx.stop_propagation();
                    }
                })
                .on_press(move |cx| {
                    if has_children() {
                        cx.stop_propagation();
                        s_toggle.toggle_collapse(nid);
                    }
                })
                .child(Text(move || {
                    if !has_children() {
                        "·"
                    } else if !expanded() {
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
                .child(Text(move || row.with(|r| format!("<{}>", r.primary_table)))),
        )
        .child(Match::new(
            move || row.with(|r| r.component.clone()),
            move |value: &Option<String>| {
                value.as_ref().map(|name| {
                    Node::new()
                        .style(move || {
                            let p = pal();
                            preview(pane.get())
                                .padding_xy(4., 1.)
                                .border_radius(3.)
                                .bg(p.component_bg)
                                .font_family(MONO_FONT)
                                .font_size(10.)
                                .font_weight(600)
                                .text_color(p.component)
                        })
                        .child(Text(name.clone()))
                })
            },
        ))
        .child(Match::new(
            move || row.with(|r| r.test_id.clone()),
            move |value: &Option<String>| {
                value.as_ref().map(|tid| {
                    Node::new()
                        .style(move || {
                            preview(pane.get())
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(pal().attr)
                        })
                        .child(Text(format!("#{tid}")))
                })
            },
        ))
        .child(Match::new(
            move || row.with(|r| r.text_preview.clone()),
            move |value: &Option<String>| {
                value.as_ref().map(|text| {
                    Node::new()
                        .style(move || preview(pane.get()).font_size(10.5).text_color(pal().text))
                        .child(Text(format!("{text:?}")))
                })
            },
        ))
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
