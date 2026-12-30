//! A keyed row can move without resizing. Only its height belongs to the key.
//! Derive positions from the rendered preorder for reveal, paging and drag.
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use nativeview_engine::devtools::{TreeNodeInfo, TreeSnapshot};
use nativeview_reactive::{LocalSignal, Memo, on_cleanup};

use super::{DevToolsState, matches_query};

pub(super) const ROW_GAP: f32 = 1.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Row {
    index: usize,
    pub(super) id: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct RowBounds {
    pub(crate) id: u32,
    pub(crate) top: f32,
    pub(crate) height: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct TreeRows {
    pub(super) order: Memo<Rc<[Row]>>,
    pub(super) rendered: LocalSignal<Rc<[Row]>>,
    pub(super) column: LocalSignal<(f32, f32)>,
    heights: LocalSignal<BTreeMap<u32, f32>>,
    bounds: Memo<Vec<RowBounds>>,
}

impl TreeRows {
    pub(crate) fn new(
        tree: LocalSignal<Option<TreeSnapshot>>,
        query: LocalSignal<String>,
        collapsed: LocalSignal<BTreeSet<u32>>,
    ) -> Self {
        let order = Memo::new(move || {
            let tree = tree.read();
            let Some(tree) = tree.as_ref() else {
                return Rc::default();
            };
            let query = query.read();
            let needle = query.trim();
            let collapsed = collapsed.read();
            let mut keep = BTreeSet::new();
            if !needle.is_empty() {
                // In reverse preorder each matching subtree marks its parent before
                // we visit it. No depth limit or separate parent lookup table.
                for node in tree.nodes.iter().rev() {
                    if keep.contains(&node.node_id.raw()) || matches_query(node, needle) {
                        keep.insert(node.node_id.raw());
                        keep.insert(node.parent_id.raw());
                    }
                }
            }
            let mut skip = None;
            tree.nodes
                .iter()
                .enumerate()
                .filter_map(|(index, node)| {
                    let id = node.node_id.raw();
                    if needle.is_empty() {
                        if skip.is_some_and(|depth| node.depth > depth) {
                            return None;
                        }
                        skip =
                            (node.child_count > 0 && collapsed.contains(&id)).then_some(node.depth);
                    } else if !keep.contains(&id) {
                        return None;
                    }
                    Some(Row { index, id })
                })
                .collect()
        });
        let rendered = LocalSignal::<Rc<[Row]>>::new(Rc::default());
        let column = LocalSignal::new((0., 0.));
        let heights = LocalSignal::new(BTreeMap::<u32, f32>::new());
        // Compute lazily on the first geometry query after an order/size change.
        // Partial layout batches cannot publish a mixture of old and new rows.
        let bounds = Memo::new(move || {
            let rows = rendered.read();
            let sizes = heights.read();
            let (origin, extent) = column.get();
            if extent <= 0. || sizes.len() != rows.len() {
                return Vec::new();
            }
            let mut top = origin;
            let mut bounds = Vec::with_capacity(rows.len());
            for row in rows.iter() {
                let Some(&height) = sizes.get(&row.id) else {
                    return Vec::new();
                };
                bounds.push(RowBounds {
                    id: row.id,
                    top,
                    height,
                });
                top += height + ROW_GAP;
            }
            // The host can round the edges of the column to whole pixels.
            if (top - ROW_GAP - origin - extent).abs() > 1. {
                return Vec::new();
            }
            bounds
        });
        Self {
            order,
            rendered,
            column,
            heights,
            bounds,
        }
    }

    pub(super) fn track(self, id: u32) {
        on_cleanup(move || {
            let _ = self.heights.try_write(|rows| rows.remove(&id));
        });
    }

    pub(super) fn measure(self, id: u32, height: f32) {
        if height.is_finite()
            && height > 0.
            && self.heights.with_untracked(|rows| rows.get(&id).copied()) != Some(height)
        {
            self.heights.with_mut(|rows| {
                rows.insert(id, height);
            });
        }
    }

    /// The memo pulls the latest snapshot/filter/disclosure state even when the
    /// parent's effect runs before the keyed list. Wait for that list to catch up.
    pub(super) fn current(self) -> Option<Rc<[Row]>> {
        let rendered = self.rendered.get();
        (rendered == self.order.get()).then_some(rendered)
    }

    pub(crate) fn bounds(self, id: u32) -> Option<RowBounds> {
        self.current()?;
        self.bounds
            .with(|rows| rows.iter().find(|r| r.id == id).copied())
    }

    pub(crate) fn hit(self, y: f32) -> Option<(u32, Option<f32>)> {
        self.current()?;
        self.bounds.with(|rows| {
            let row = rows.get(rows.partition_point(|r| r.top + r.height < y))?;
            (y >= row.top).then_some((row.id, Some((y - row.top) / row.height)))
        })
    }

    pub(super) fn page_size(self, height: f32) -> isize {
        let bottom = self.column.get().0 + height;
        self.bounds
            .with(|rows| rows.partition_point(|r| r.top + r.height <= bottom).max(1) as isize)
    }
}

impl DevToolsState {
    /// Visible rows in snapshot order, retaining the ancestors of search matches.
    pub fn visible_tree_rows(&self) -> Vec<TreeNodeInfo> {
        let tree = self.tree.read();
        let Some(tree) = tree.as_ref() else {
            return Vec::new();
        };
        self.rows
            .order
            .with(|rows| rows.iter().map(|r| tree.nodes[r.index].clone()).collect())
    }

    /// Follow parent IDs backwards through the preorder. Each step consumes at
    /// least one node, even for malformed or cyclic parent references.
    pub(super) fn ancestors(&self, id: u32) -> Vec<u32> {
        self.tree.with_untracked(|tree| {
            let Some(tree) = tree else { return Vec::new() };
            let mut ancestors = Vec::new();
            let mut next = id;
            for node in tree.nodes.iter().rev() {
                if node.node_id.raw() == next {
                    if node.parent_id.is_null() || node.parent_id == node.node_id {
                        break;
                    }
                    next = node.parent_id.raw();
                    ancestors.push(next);
                }
            }
            ancestors
        })
    }

    /// Ensures every ancestor of `node_id` is expanded so it is visible in the tree.
    pub fn expand_ancestors(&self, node_id: u32) {
        if !self.collapsed.with_untracked(BTreeSet::is_empty) {
            let mut collapsed = self.collapsed.peek();
            for id in self.ancestors(node_id) {
                collapsed.remove(&id);
            }
            self.collapsed.set_if_changed(collapsed);
        }
    }
}
