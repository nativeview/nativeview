//! Explicit tree navigation. Layout observations can finish an outstanding
//! request, but cannot create one.
use nativeview_abi::reveal::reveal_delta;
use nativeview_engine::LayoutRect;
use nativeview_reactive::{LocalSignal, ReadSignal, untrack};
use nativeview_tables::tables::Scroll;
use nativeview_view::{Modifier, table_effect};

use super::DevToolsState;

impl DevToolsState {
    pub(crate) fn prepare_tree_reveal(&self, id: u32) {
        if self
            .search_query
            .with_untracked(|query| !query.trim().is_empty())
            && !untrack(|| self.visible_tree_rows())
                .iter()
                .any(|r| r.node_id.raw() == id)
        {
            self.search_query.set(String::new());
        }
        self.expand_ancestors(id);
        self.request_tree_reveal(id);
    }

    pub(super) fn request_tree_reveal(&self, id: u32) {
        self.tree_reveal.with_mut(|(generation, pending)| {
            *generation = generation.saturating_add(1);
            *pending = Some(id);
        });
    }

    fn select_visible_node_by(&self, step: isize) -> Option<u32> {
        let rows = untrack(|| self.visible_tree_rows());
        let index = self
            .selected_id
            .peek()
            .and_then(|id| rows.iter().position(|r| r.node_id.raw() == id))
            .map_or(0, |idx| idx.saturating_add_signed(step));
        let target = rows.get(index).or_else(|| rows.last())?.node_id.raw();
        self.select_node(target);
        Some(target)
    }

    pub(super) fn navigate_tree(
        &self,
        key: &str,
        viewport: ReadSignal<Option<LayoutRect>>,
        visible: LocalSignal<Vec<u32>>,
    ) -> bool {
        use nativeview_abi::key_names::*;
        match key {
            ARROW_DOWN => {
                self.select_next_visible_node();
            }
            ARROW_UP => {
                self.select_prev_visible_node();
            }
            ARROW_RIGHT => self.expand_or_descend_selected(),
            ARROW_LEFT => self.collapse_or_ascend_selected(),
            HOME | END => {
                let edge = visible.with_untracked(|ids| {
                    if key == HOME { ids.first() } else { ids.last() }.copied()
                });
                if let Some(id) = edge {
                    self.select_node(id);
                }
            }
            PAGE_UP | PAGE_DOWN => {
                let height = viewport.peek().map_or(0., |r| r.height)
                    - super::TREE_GUTTER
                    - super::TREE_BOTTOM;
                // Count complete measured rows, including the actual gaps between
                // them, without depending on a particular platform font metric.
                let page = visible.with_untracked(|ids| {
                    self.source.structure.row_rects.with_untracked(|rects| {
                        let Some(&(top, _)) = ids.first().and_then(|id| rects.get(id)) else {
                            return 1;
                        };
                        ids.iter()
                            .take_while(|&id| {
                                rects.get(id).is_some_and(|(y, h)| y + h <= top + height)
                            })
                            .count()
                            .max(1) as isize
                    })
                });
                self.select_visible_node_by(if key == PAGE_UP { -page } else { page });
            }
            _ => return false,
        }
        true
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

/// Content-only changes need not emit a host scroll or resize event. Use
/// the actual row and column layout, never a cached scroll-content extent.
/// Request just the vertical axis so even negative RTL offsets are preserved.
pub(super) fn reveal_selection(
    state: &DevToolsState,
    viewport: ReadSignal<Option<LayoutRect>>,
    content: ReadSignal<Option<LayoutRect>>,
    visible: LocalSignal<Vec<u32>>,
) -> impl Modifier + use<> {
    let request = state.tree_reveal;
    let selected = state.selected_id;
    let bounds = state.source.structure.row_rects;
    let scroll = state.source.structure.tree_scroll_top;
    table_effect(
        move || {
            let (generation, pending) = request.get();
            let id = pending?;
            let view = viewport.get()?;
            let col = content.get()?;
            if !view.is_finite_non_empty() || !col.is_finite_non_empty() {
                return None;
            }
            let rows = visible.read();
            if selected.get() != Some(id) || !rows.contains(&id) {
                request.set((generation, None));
                return None;
            }
            // Filtering can move retained rows. Wait until the column and the
            // last mounted row agree on the bottom edge (within pixel rounding).
            let measured = bounds.read();
            let &(last, h) = measured.get(rows.last()?)?;
            if measured.len() != rows.len() || (last + h - col.y - col.height).abs() > 1. {
                return None;
            }
            let &(top, height) = measured.get(&id)?;
            let max_offset =
                (col.y + col.height + super::TREE_BOTTOM - view.y - view.height).max(0.);
            let offset = scroll.peek().min(max_offset);
            let delta = reveal_delta(
                top,
                top + height,
                view.y + offset + super::TREE_GUTTER,
                view.y + offset + view.height - super::TREE_BOTTOM,
            );
            Some((generation, (offset + delta).clamp(0., max_offset)))
        },
        move |tx, node, value: &Option<(u64, f32)>| {
            if let Some((generation, y)) = *value {
                request.set((generation, None));
                scroll.set_if_changed(y);
                // Scroll restoration can also advance the host sequence.
                let next = tx
                    .store()
                    .row::<Scroll>(node)
                    .requested_scroll_seq()
                    .wrapping_add(1)
                    .max(1);
                tx.edit::<Scroll>(node)
                    .requested_scroll_x(None)
                    .requested_scroll_y(Some(y))
                    .requested_scroll_seq(next);
            }
        },
    )
}
