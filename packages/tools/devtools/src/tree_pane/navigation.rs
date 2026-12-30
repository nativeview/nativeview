//! Explicit tree navigation. Layout observations can finish an outstanding
//! request, but cannot create one.
use nativeview_abi::reveal::reveal_delta;
use nativeview_engine::LayoutRect;
use nativeview_reactive::{ReadSignal, StoredValue, untrack};
use nativeview_tables::tables::Scroll;
use nativeview_view::{Node, table_effect};

use super::DevToolsState;

impl DevToolsState {
    pub(crate) fn prepare_tree_reveal(&self, id: u32) {
        if self
            .search_query
            .with_untracked(|query| !query.trim().is_empty())
            && !untrack(|| self.rows.visible()).iter().any(|r| r.id == id)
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

    fn navigation_index(&self, rows: &[super::layout::Row]) -> Option<usize> {
        let id = self.selected_id.peek()?;
        let position = |id| rows.iter().position(|r| r.id == id);
        position(id).or_else(|| self.ancestors(id).into_iter().find_map(position))
    }

    fn select_visible_node_by(&self, step: isize) -> Option<u32> {
        let rows = untrack(|| self.rows.visible());
        let index = self
            .navigation_index(&rows)
            .map_or(0, |idx| idx.saturating_add_signed(step));
        let target = rows.get(index).or_else(|| rows.last())?.id;
        self.select_node(target);
        Some(target)
    }

    pub(super) fn navigate_tree(
        &self,
        key: &str,
        viewport: ReadSignal<Option<LayoutRect>>,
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
                let rows = untrack(|| self.rows.visible());
                if let Some(row) = if key == HOME {
                    rows.first()
                } else {
                    rows.last()
                } {
                    self.select_node(row.id);
                }
            }
            PAGE_UP | PAGE_DOWN => {
                let bottom = viewport
                    .peek()
                    .map_or(0., |r| r.y + r.height - super::TREE_BOTTOM);
                // Count complete measured rows, including the actual gaps between
                // them, without depending on a particular platform font metric.
                let page = untrack(|| self.rows.page_size(bottom));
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
        self.horizontal_step(true);
    }

    /// Keyboard navigation (`ArrowLeft`): collapses an expanded node (when not filtering) or
    /// ascends to its visible parent.
    pub fn collapse_or_ascend_selected(&self) {
        self.horizontal_step(false);
    }

    fn horizontal_step(&self, right: bool) {
        let rows = untrack(|| self.rows.visible());
        let Some(index) = self.navigation_index(&rows) else {
            return;
        };
        let id = rows[index].id;
        let Some((parent, expandable, child)) = self.tree.with_untracked(|tree| {
            let nodes = &tree.as_ref()?.nodes;
            let row = &nodes[rows[index].index];
            let child = rows
                .get(index + 1)
                .filter(|r| nodes[r.index].parent_id == row.node_id);
            Some((
                row.parent_id.raw(),
                row.child_count > 0,
                child.map(|r| r.id),
            ))
        }) else {
            return;
        };
        let filtering = self.search_query.with_untracked(|q| !q.trim().is_empty());
        let collapsed = self.collapsed.with_untracked(|set| set.contains(&id));
        if expandable && !filtering && collapsed == right {
            self.toggle_collapse(id);
        } else if right && let Some(child) = child {
            self.select_node(child);
            return;
        } else if !right && rows.iter().any(|r| r.id == parent) {
            self.select_node(parent);
            return;
        }
        if self.selected_id.peek() != Some(id) {
            self.select_node(id);
        }
    }
}

/// A browser can clamp scrollTop before reporting the new viewport height.
/// Decide whether the scroll superseded a pick only with the matching layout.
/// The host rounds scroll extents and device-pixel offsets independently.
const BOTTOM_CLAMP_SLACK: f32 = 2.5;

pub(super) fn tree_scroller(
    state: &DevToolsState,
    viewport: ReadSignal<Option<LayoutRect>>,
) -> Node {
    let request = state.tree_reveal;
    let selected = state.selected_id;
    let rows = state.rows;
    let scroll = state.source.structure.tree_scroll_top;
    let decreased = StoredValue::new(None);
    let last_end = StoredValue::new(None);
    let scroller = Node::new().on_scroll(move |cx| {
        let y = cx.event().y();
        let next = if y.is_finite() { y.max(0.) } else { 0. };
        let previous = scroll.peek();
        // A newly mounted tree reports its own starting offset. The previous
        // tab's last offset is not evidence that the user moved this tree.
        if scroll.set_if_changed(next)
            && last_end.get().is_some()
            && let (generation, Some(_)) = request.peek()
        {
            if next < previous {
                decreased.set(Some(generation));
            } else {
                // A shrinking range can only move the offset toward zero.
                request.set((generation, None));
            }
        }
    });
    let reveal = table_effect(
        move || {
            let bottom = rows.measured_bottom()?;
            let view = viewport.get()?;
            if !view.is_finite_non_empty() {
                return None;
            }
            let max_offset = (bottom - view.y - view.height).max(0.);
            let prior_end = last_end.with_mut(|end| end.replace(max_offset));
            let (generation, pending) = request.get();
            let id = pending?;
            // Slack only applies to an actual range contraction. Even a
            // subpixel scroll away from an unchanged end cancels the pick.
            let clamped = prior_end.is_some_and(|end| end > max_offset)
                && scroll.peek() + BOTTOM_CLAMP_SLACK >= max_offset;
            if (decreased.get() == Some(generation) && !clamped)
                || selected.get() != Some(id)
                || !rows.visible().iter().any(|r| r.id == id)
            {
                request.set((generation, None));
                return None;
            }
            let row = rows.bounds(id)?;
            let offset = scroll.peek().min(max_offset);
            let delta = reveal_delta(
                row.top,
                row.top + row.height,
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
    );
    scroller.with(reveal)
}
