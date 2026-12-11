//! Searchable Elements & `#[component]` tree pane with collapsible subtrees, live hover sync,
//! and bottom component/source breadcrumb bar.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_engine::devtools::TreeNodeInfo;
use nativeview_reactive::{untrack, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, Overflow};
use nativeview_ui::Input;
use nativeview_view::{view, For, Node, Show, Text, View};

use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;

const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

/// Renders the searchable Elements & Components tree pane with bottom breadcrumb bar.
pub(crate) fn tree_pane_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_search_val = state.clone();
    let s_search_chg = state.clone();
    let s_rows = state.clone();
    let s_row_render = state.clone();
    let s_leave = state.clone();
    let s_crumb = state.clone();
    let s_crumb_open = state.clone();

    let s_dock = state.clone();
    Node::new()
        .test_id("nv-devtools-tree-pane")
        .style(move || {
            let p = pal();
            let horizontal = !matches!(s_dock.dock_mode.get(), crate::dock::DevToolsDockMode::Right);
            let base = TypedStyle::new()
                .flex_col()
                .flex_shrink(1.0)
                .flex_basis_px(0.0)
                .min_height_px(0.0)
                .min_width_px(0.0)
                .overflow(Overflow::Hidden)
                .bg(p.bg);
            if horizontal {
                base.flex_grow(46.0).height_pct(100.0)
            } else {
                base.flex_grow(38.0).width_pct(100.0)
            }
        })
        .child(
            // Search bar
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_shrink(0.0)
                        .padding_xy(8.0, 6.0)
                        .border_width(1.0)
                        .border_color(p.border)
                        .bg(p.bg_subtle)
                })
                .child(view! {
                    Input(
                        test_id: "nv-dt-search",
                        placeholder: "Filter #id, tag, component, test_id...",
                        value: move || s_search_val.search_query.get(),
                        on_change: move |v: String| s_search_chg.search_query.set(v),
                    )
                }),
        )
        .child(
            // Scrollable tree rows
            Node::new()
                .test_id("nv-devtools-tree-list")
                .style(
                    TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis_px(0.0)
                        .min_height_px(0.0)
                        .min_width_px(0.0)
                        .overflow_x(Overflow::Hidden)
                        .overflow_y(Overflow::Auto)
                        .padding_xy(4.0, 4.0)
                        .gap(1.0),
                )
                .on_pointer(InteractionEvent::PointerLeave, move |_| {
                    s_leave.hover_node(None);
                })
                .child(For::new(
                    move || s_rows.visible_tree_rows(),
                    |n: &TreeNodeInfo| n.node_id,
                    move |row: ReadSignal<TreeNodeInfo>| {
                        tree_row_view(s_row_render.clone(), pal, row)
                    },
                )),
        )
        .child(
            // Bottom breadcrumb bar: component stack + source origin
            Node::new()
                .test_id("nv-dt-breadcrumbs")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_row()
                        .flex_shrink(0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0)
                        .padding_xy(8.0, 4.0)
                        .bg(p.bg_subtle)
                        .border_width(1.0)
                        .border_color(p.border)
                })
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(p.text_muted)
                        })
                        .child(Text(move || {
                            let Some(d) = s_crumb.detail.get() else {
                                return "Select a node to inspect".to_owned();
                            };
                            if !d.component_stack.is_empty() {
                                format!("{} > #{}", d.component_stack.join(" > "), d.node_id)
                            } else {
                                format!("#{} <{}>", d.node_id, d.primary_table)
                            }
                        })),
                )
                .child(
                    Node::new()
                        .test_id("nv-dt-source-jump")
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(p.accent)
                        })
                        .on_press(move |_| {
                            if let Some(d) = untrack(|| s_crumb_open.detail.get())
                                && let Some(src) = d.source
                            {
                                s_crumb_open.open_source(&src.file, src.line, src.col);
                            }
                        })
                        .child(Text({
                            let s_src = state.clone();
                            move || {
                                s_src
                                    .detail
                                    .get()
                                    .and_then(|d| d.source)
                                    .map(|s| format!("{}:{}:{}", s.file, s.line, s.col))
                                    .unwrap_or_default()
                            }
                        })),
                ),
        )
}

fn tree_row_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    row: ReadSignal<TreeNodeInfo>,
) -> impl View {
    let node = untrack(|| row.get());
    let nid = node.node_id;
    let depth = node.depth;
    let has_children = node.child_count > 0;
    let tag_label = format!("<{}>", node.primary_table);
    let id_label = format!("#{nid}");
    // Show the `[Component]` pill only when entering a component boundary (differs from parent)
    // so nested subtrees stay clean while `TreeSnapshot` and breadcrumbs retain the full stack.
    let parent_comp = untrack(|| {
        state.tree.get().and_then(|t| {
            t.nodes
                .iter()
                .find(|p| p.node_id == node.parent_id)
                .and_then(|p| p.component.clone())
        })
    });
    let comp_label = node
        .component
        .clone()
        .filter(|c| parent_comp.as_deref() != Some(c.as_str()));
    let tid_label = node.test_id.clone();
    let txt_label = node.text_preview.clone();

    let s_sel = state.clone();
    let s_click = state.clone();
    let s_hover = state.clone();
    let s_toggle = state.clone();
    let s_collapsed = state.clone();

    Node::new()
        .test_id(format!("nv-dt-row-{nid}"))
        .style(move || {
            let p = pal();
            let is_selected = s_sel.selected_id.get() == Some(nid);
            let is_hovered = s_sel.hovered_id.get() == Some(nid);
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(5.0)
                .padding_y(3.0)
                .padding_left(6.0 + f32::from(depth.min(20)) * 12.0)
                .padding_right(6.0)
                .border_radius(4.0)
                .bg(if is_selected {
                    p.bg_selected
                } else if is_hovered {
                    p.bg_elevated
                } else {
                    ColorRgba::TRANSPARENT
                })
        })
        .on_press(move |_| s_click.select_node(nid))
        .on_pointer(InteractionEvent::PointerEnter, move |_| {
            s_hover.hover_node(Some(nid));
        })
        .child(
            // Expand/collapse disclosure chevron
            Node::new()
                .test_id(format!("nv-dt-toggle-{nid}"))
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .width_px(14.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .font_size(10.0)
                        .text_color(p.text_muted)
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
                    TypedStyle::new()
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
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(11.0)
                        .font_weight(600)
                        .text_color(p.tag)
                })
                .child(Text(tag_label)),
        )
        .child(Show::new(comp_label.is_some(), move || {
            let name = comp_label.clone().unwrap_or_default();
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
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
        .child(Show::new(tid_label.is_some(), move || {
            let tid = format!("#{}", tid_label.clone().unwrap_or_default());
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.5)
                        .text_color(p.attr)
                })
                .child(Text(tid))
        }))
        .child(Show::new(txt_label.is_some(), move || {
            let t = format!("{:?}", txt_label.clone().unwrap_or_default());
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_size(10.5)
                        .text_color(p.text)
                })
                .child(Text(t))
        }))
        .child(Show::new(move || row.get().warnings != 0, move || {
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .padding_xy(4.0, 1.0)
                        .border_radius(3.0)
                        .bg(p.warn_bg)
                        .font_size(9.5)
                        .font_weight(700)
                        .text_color(p.warn)
                })
                .child(Text("WARN"))
        }))
        .child(Show::new(move || row.get().has_overrides, move || {
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .padding_xy(4.0, 1.0)
                        .border_radius(3.0)
                        .bg(p.edited_bg)
                        .font_size(9.5)
                        .font_weight(700)
                        .text_color(p.edited)
                })
                .child(Text("edited"))
        }))
        .child(Show::new(move || row.get().rect.is_some(), move || {
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .font_family(MONO_FONT)
                        .font_size(10.0)
                        .text_color(p.text_muted)
                })
                .child(Text(move || {
                    row.get()
                        .rect
                        .map(|r| format!("{:.0}×{:.0}", r.width, r.height))
                        .unwrap_or_default()
                }))
        }))
}
