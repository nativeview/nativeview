//! Searchable Elements & `#[component]` tree pane with collapsible subtrees, live hover sync,
//! and bottom component/source breadcrumb bar.

mod row;

use std::collections::{BTreeMap, BTreeSet};

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_engine::LayoutRect;
use nativeview_engine::devtools::{SourcePlace, TreeNodeInfo};
use nativeview_primitives::{
    ScrollIntoViewBehavior, ScrollIntoViewOptions, use_scroll_into_view_controller,
};
use nativeview_reactive::{LocalSignal, Memo, ReadSignal, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, OverflowAnchor, ScrollAxes, WhiteSpace};
use nativeview_ui::Input;
use nativeview_view::{
    For, Match, Node, ScrollProps, Text, View, use_node_rect, use_node_ref, view,
};

use crate::palette::DevToolsPalette;
use crate::source::link::breadcrumb_source;
use crate::state::DevToolsState;
use crate::{MONO_FONT, ellipsized_label};
use row::tree_row_view;

const TREE_GUTTER: f32 = 4.;
/// Reserve a second gutter underneath revealed rows for overlay scrollbars.
const TREE_BOTTOM: f32 = TREE_GUTTER * 2.;

impl DevToolsState {
    /// Computes visible tree rows honoring `search_query` (retaining ancestors of matches) and
    /// `collapsed` subtrees.
    pub fn visible_tree_rows(&self) -> Vec<TreeNodeInfo> {
        let Some(tree) = self.tree.get() else {
            return Vec::new();
        };
        let query = self.search_query.get();
        let needle = query.trim();
        let collapsed = self.collapsed.get();

        if needle.is_empty() {
            let mut out = Vec::with_capacity(tree.nodes.len());
            let mut skip_depth: Option<u16> = None;
            for node in tree.nodes {
                if let Some(sd) = skip_depth {
                    if node.depth > sd {
                        continue;
                    }
                    skip_depth = None;
                }
                if node.child_count > 0 && collapsed.contains(&node.node_id.raw()) {
                    skip_depth = Some(node.depth);
                }
                out.push(node);
            }
            return out;
        }

        let parent_map: BTreeMap<u32, u32> = tree
            .nodes
            .iter()
            .map(|n| (n.node_id.raw(), n.parent_id.raw()))
            .collect();
        let mut keep = BTreeSet::new();
        for node in &tree.nodes {
            if matches_query(node, needle) {
                keep.insert(node.node_id.raw());
                let mut cur = node.node_id.raw();
                for _ in 0..128 {
                    let Some(&p) = parent_map.get(&cur) else {
                        break;
                    };
                    if p == 0 || p == cur {
                        break;
                    }
                    keep.insert(p);
                    cur = p;
                }
            }
        }
        tree.nodes
            .into_iter()
            .filter(|n| keep.contains(&n.node_id.raw()))
            .collect()
    }

    fn select_visible_node_by(&self, step: isize) -> Option<u32> {
        let rows = untrack(|| self.visible_tree_rows());
        if rows.is_empty() {
            return None;
        }
        let cur = untrack(|| self.selected_id.get());
        let target = match cur.and_then(|id| rows.iter().position(|r| r.node_id.raw() == id)) {
            Some(idx) => {
                let next_idx = idx.saturating_add_signed(step).min(rows.len() - 1);
                rows[next_idx].node_id.raw()
            }
            None => rows[0].node_id.raw(),
        };
        self.select_node(target);
        Some(target)
    }

    /// Keyboard navigation: selects the next visible row in the Elements tree (`ArrowDown`).
    pub fn select_next_visible_node(&self) -> Option<u32> {
        self.select_visible_node_by(1)
    }

    /// Keyboard navigation: selects the previous visible row in the Elements tree (`ArrowUp`).
    pub fn select_prev_visible_node(&self) -> Option<u32> {
        self.select_visible_node_by(-1)
    }

    /// Keyboard navigation (`ArrowRight`): expands a collapsed node (when not filtering) or
    /// descends to its first visible child.
    pub fn expand_or_descend_selected(&self) {
        let rows = untrack(|| self.visible_tree_rows());
        let Some(cur) = untrack(|| self.selected_id.get()) else {
            return;
        };
        let Some(idx) = rows.iter().position(|r| r.node_id.raw() == cur) else {
            return;
        };
        if rows[idx].child_count == 0 {
            return;
        }
        let searching = !untrack(|| self.search_query.get().trim().is_empty());
        if !searching && untrack(|| self.collapsed.get().contains(&cur)) {
            self.toggle_collapse(cur);
        } else if let Some(child) = rows.get(idx + 1)
            && child.parent_id.raw() == cur
        {
            self.select_node(child.node_id.raw());
        }
    }

    /// Keyboard navigation (`ArrowLeft`): collapses an expanded node (when not filtering) or
    /// ascends to its visible parent.
    pub fn collapse_or_ascend_selected(&self) {
        let rows = untrack(|| self.visible_tree_rows());
        let Some(cur) = untrack(|| self.selected_id.get()) else {
            return;
        };
        let Some(row) = rows.iter().find(|r| r.node_id.raw() == cur) else {
            return;
        };
        let searching = !untrack(|| self.search_query.get().trim().is_empty());
        if !searching && row.child_count > 0 && !untrack(|| self.collapsed.get().contains(&cur)) {
            self.toggle_collapse(cur);
        } else if !row.parent_id.is_null() && rows.iter().any(|r| r.node_id == row.parent_id) {
            self.select_node(row.parent_id.raw());
        }
    }
}

/// Whether `n` matches the tree search `needle` (`#<node id>`, or any of its table, component,
/// test id, text preview, or source file containing `needle` ignoring ASCII case).
fn matches_query(n: &TreeNodeInfo, needle: &str) -> bool {
    let id_str = format!("#{}", n.node_id.raw());
    let fields = [
        Some(id_str.as_str()),
        Some(n.primary_table.as_str()),
        n.component.as_deref(),
        n.test_id.as_deref(),
        n.text_preview.as_deref(),
        n.place.as_ref().map(|p| p.file.as_str()),
    ];
    fields
        .into_iter()
        .flatten()
        .any(|s| nativeview_abi::contains_ignore_ascii_case(s, needle))
}

/// The snapshot is preorder. Record component boundaries while each parent is
/// still on the path, so a change to the parent also updates a keyed child.
fn display_rows(state: &DevToolsState, deepest: LocalSignal<u16>) -> Vec<TreeNodeInfo> {
    let mut rows = state.visible_tree_rows();
    let mut path = Vec::new();
    let mut max_depth = 0;
    for node in &mut rows {
        max_depth = max_depth.max(node.depth);
        path.truncate(usize::from(node.depth));
        let inherited = path.last() == Some(&node.component);
        path.push(if inherited {
            node.component.take()
        } else {
            node.component.clone()
        });
    }
    deepest.set_if_changed(max_depth);
    rows
}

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
    let s_scroll = state.clone();
    let s_drag_move = state.clone();
    let s_drag_up = state.clone();
    let s_drag_cancel = state.clone();
    let s_pane_sz = state.clone();
    let s_crumb = state.clone();
    let s_place = state.clone();

    let deepest = LocalSignal::new(0);
    let width = state.source.structure.pane_width;
    let indent = Memo::new(move || row::indent_step(width.get(), deepest.get()));

    // The full column is wider than its viewport. Reveal only the selected
    // row's vertical span at the current horizontal viewport center, including
    // negative RTL offsets. User scrolling alone must never re-pin selection.
    let reveal = use_scroll_into_view_controller(
        ScrollIntoViewOptions::nearest()
            .nested(false)
            .behavior(ScrollIntoViewBehavior::Instant),
    );
    let list = use_node_ref();
    let viewport = use_node_rect(list);
    let column = use_node_ref();
    let content = use_node_rect(column);
    let scroll_x = LocalSignal::new(0.);
    let selected = state.selected_id;
    let bounds = state.source.structure.row_rects;
    let target = Memo::new(move || {
        let id = selected.get()?;
        bounds.with(|rows| rows.get(&id).copied()).map(|r| (id, r))
    });
    create_effect(move || {
        let (Some((_, (top, height))), Some(node), Some(view), Some(col)) =
            (target.get(), column.get(), viewport.get(), content.get())
        else {
            return;
        };
        reveal.scroll_to_node_rect(
            node,
            LayoutRect {
                x: view.x + view.width / 2. + untrack(|| scroll_x.get()) - col.x,
                y: top - col.y,
                width: 0.,
                height,
            },
        );
    });

    let s_dock = state.clone();
    Node::new()
        .test_id("nv-devtools-tree-pane")
        .style(move || {
            let p = pal();
            let horizontal =
                !matches!(s_dock.dock_mode.get(), crate::dock::DevToolsDockMode::Right);
            let base = TypedStyle::new()
                .position_relative()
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
        .on_layout(move |cx| {
            let ev = cx.event();
            s_pane_sz.record_tree_pane_size(ev.width(), ev.height());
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
        .child(crate::structure::actions::tree_action_strip_view(
            state.clone(),
            pal,
        ))
        .child(crate::structure::insert_picker::insert_picker_view(
            state.clone(),
            pal,
        ))
        .child(crate::structure::extract_form::extract_form_view(
            state.clone(),
            pal,
        ))
        .child(
            // Scrollable focusable tree rows with keyboard navigation & pointer drag-to-reorder
            Node::new()
                .test_id("nv-devtools-tree-list")
                .with(crate::pressable::Reachable)
                .node_ref(list)
                // Collapsing a branch can change the indent of every row.
                // Content anchoring would also shift the horizontal offset.
                .with(
                    ScrollProps::new()
                        .axes(ScrollAxes::Both)
                        .scroll_padding_top(TREE_GUTTER)
                        .scroll_padding_bottom(TREE_BOTTOM)
                        .overflow_anchor(OverflowAnchor::None),
                )
                .with(reveal.container())
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::FlexStart)
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis_px(0.0)
                        .min_height_px(0.0)
                        .min_width_px(0.0)
                        .overflow(Overflow::Auto)
                        .padding(TREE_GUTTER)
                        .padding_bottom(TREE_BOTTOM),
                )
                .on_pointer(InteractionEvent::PointerLeave, move |_| {
                    s_leave.hover_node(None);
                })
                .on_scroll(move |cx| {
                    scroll_x.set_if_changed(cx.event().x());
                    s_scroll.record_tree_scroll_top(cx.event().y());
                })
                .on_pointer(InteractionEvent::PointerMove, move |cx| {
                    let ev = cx.event();
                    if untrack(|| s_drag_move.source.structure.drag.with(Option::is_some)) {
                        s_drag_move.handle_tree_drag_move_event(
                            ev.x(),
                            ev.y(),
                            ev.pointer_buttons(),
                            None,
                            crate::structure::drag::monotonic_now_ms(Some(ev.timestamp().0)),
                        );
                    }
                })
                .on_pointer(InteractionEvent::PointerUp, move |_| {
                    s_drag_up.finish_tree_drag();
                })
                .on_pointer(InteractionEvent::PointerCancel, move |_| {
                    s_drag_cancel.cancel_tree_drag();
                })
                .on_key(InteractionEvent::KeyDown, {
                    let s_nav = state.clone();
                    move |cx| {
                        if crate::structure::shortcuts::handle_tree_keydown(&s_nav, cx) {
                            return;
                        }
                        let ev = cx.event();
                        if ev.is_composing() || ev.alt() || ev.has_primary_modifier() {
                            return;
                        }
                        match ev.key() {
                            nativeview_abi::key_names::ARROW_DOWN => {
                                cx.prevent_default();
                                s_nav.select_next_visible_node();
                            }
                            nativeview_abi::key_names::ARROW_UP => {
                                cx.prevent_default();
                                s_nav.select_prev_visible_node();
                            }
                            nativeview_abi::key_names::ARROW_RIGHT => {
                                cx.prevent_default();
                                s_nav.expand_or_descend_selected();
                            }
                            nativeview_abi::key_names::ARROW_LEFT => {
                                cx.prevent_default();
                                s_nav.collapse_or_ascend_selected();
                            }
                            _ => {}
                        }
                    }
                })
                // One intrinsic-width column gives both native and DOM scroll containers a
                // real content extent. Short rows still fill the pane and share its scroll offset.
                .child(
                    Node::new()
                        .node_ref(column)
                        .with(reveal.container())
                        .style(
                            TypedStyle::new()
                                .flex_col()
                                .flex_shrink(0.0)
                                .min_width_pct(100.0)
                                .gap(1.0),
                        )
                        .child(For::new(
                            move || display_rows(&s_rows, deepest),
                            |n: &TreeNodeInfo| n.node_id,
                            move |row: ReadSignal<TreeNodeInfo>| {
                                tree_row_view(s_row_render.clone(), pal, row, indent)
                            },
                        )),
                ),
        )
        .child(
            // Bottom breadcrumb bar: component stack + place of the element
            Node::new()
                .test_id("nv-dt-breadcrumbs")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_row()
                        .flex_shrink(0.0)
                        .align_items(FlexAlign::Center)
                        .min_width_px(0.0)
                        .overflow(Overflow::Hidden)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0)
                        .padding_xy(6.0, 4.0)
                        .bg(p.bg_subtle)
                        .border_width(1.0)
                        .border_color(p.border)
                })
                .child(
                    Node::new()
                        .style(move || {
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                // The ID supplies the minimum intrinsic width. The
                                // path grows only into space left by the source.
                                .flex_grow(1.)
                                .flex_shrink(0.)
                                .gap(3.)
                                .overflow(Overflow::Hidden)
                                .font_family(MONO_FONT)
                                .font_size(10.5)
                                .text_color(pal().text_muted)
                        })
                        .child(
                            Node::new()
                                .style(ellipsized_label().width_px(0.).flex_grow(1.))
                                .child(Text(move || {
                                    s_crumb.detail.with(|detail| {
                                        let Some(d) = detail else {
                                            return "Select a node to inspect".to_owned();
                                        };
                                        if d.components.is_empty() {
                                            return format!("<{}> › ", d.primary_table);
                                        }
                                        let mut path = String::new();
                                        for component in &d.components {
                                            path.push_str(&component.name);
                                            path.push_str(" › ");
                                        }
                                        path
                                    })
                                })),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_shrink(0.)
                                        .white_space(WhiteSpace::NoWrap),
                                )
                                .child(Text({
                                    let detail = state.detail;
                                    move || {
                                        detail.with(|d| {
                                            d.as_ref()
                                                .map(|d| format!("#{}", d.node_id.raw()))
                                                .unwrap_or_default()
                                        })
                                    }
                                })),
                        ),
                )
                .child(Match::new(
                    move || {
                        (
                            s_place.has_source(),
                            s_place
                                .detail
                                .with(|d| d.as_ref().and_then(|d| d.place.clone())),
                        )
                    },
                    move |(_, place): &(bool, Option<SourcePlace>)| {
                        place
                            .as_ref()
                            .map(|place| breadcrumb_source(&state, pal, place))
                    },
                )),
        )
}
