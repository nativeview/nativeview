//! Use the host's snapped row edges for paging, reveal and drag. A fresh
//! measurement of the trailing gutter ties the batch to its rendered order.
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use nativeview_engine::devtools::{TreeNodeInfo, TreeSnapshot};
use nativeview_reactive::{LocalSignal, Memo, on_cleanup};

use nativeview_style::TypedStyle;
use nativeview_view::{Match, Node, View};

use super::{DevToolsState, TREE_BOTTOM, matches_query};

pub(super) const ROW_GAP: f32 = 1.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) index: usize,
    pub(super) id: u32,
}

/// Even equal keys can have different heights after a snapshot update.
/// Give each projection its own identity without duplicating its row data.
#[derive(Clone, Default)]
pub(super) struct Projection(pub(super) Rc<[Row]>);

impl PartialEq for Projection {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct RowBounds {
    pub(crate) top: f32,
    pub(crate) height: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct TreeRows {
    order: Memo<Projection>,
    measured: LocalSignal<Option<(Projection, f32)>>,
    positions: LocalSignal<BTreeMap<u32, RowBounds>>,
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
                return Projection::default();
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
            let rows = tree
                .nodes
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
                .collect();
            Projection(rows)
        });
        Self {
            order,
            measured: LocalSignal::new(None),
            positions: LocalSignal::new(BTreeMap::new()),
        }
    }

    pub(super) fn visible(self) -> Rc<[Row]> {
        self.order.get().0
    }

    /// The gutter is real content so the last row can scroll clear of overlay
    /// scrollbars. Remount just this box with each projection. Its first layout
    /// also causes the Web observer to sample positioned rows on size-neutral
    /// reorders. Keyboard steps in an unchanged projection reuse the same box.
    pub(super) fn gutter(self) -> impl View {
        Match::new(
            move || self.order.get(),
            move |projection: &Projection| {
                let projection = projection.clone();
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_shrink(0.)
                            .height_px(TREE_BOTTOM - ROW_GAP),
                    )
                    .on_layout(move |cx| {
                        let event = cx.event();
                        self.measured
                            .set_if_changed(Some((projection.clone(), event.y() + event.height())));
                    })
            },
        )
    }

    pub(super) fn track(self, id: u32) {
        on_cleanup(move || {
            let _ = self.positions.try_write(|rows| rows.remove(&id));
        });
    }

    pub(super) fn measure(self, id: u32, top: f32, height: f32) {
        let rect = RowBounds { top, height };
        if top.is_finite()
            && height.is_finite()
            && height > 0.
            && self.positions.with_untracked(|rows| rows.get(&id).copied()) != Some(rect)
        {
            self.positions.with_mut(|rows| {
                rows.insert(id, rect);
            });
        }
    }

    /// A parent effect can run before the list has reconciled. Only the host
    /// layout batch for this projection may finish its pending reveal.
    pub(super) fn measured_bottom(self) -> Option<f32> {
        let order = self.order.get();
        self.measured.with(|measured| {
            let (projection, bottom) = measured.as_ref()?;
            (*projection == order).then_some(*bottom)
        })
    }

    pub(crate) fn bounds(self, id: u32) -> Option<RowBounds> {
        self.measured_bottom()?;
        self.positions.with(|rows| rows.get(&id).copied())
    }

    pub(crate) fn hit(self, y: f32) -> Option<(u32, Option<f32>)> {
        self.measured_bottom()?;
        let rows = self.visible();
        let positions = self.positions.read();
        let row = rows.get(
            rows.partition_point(|r| positions.get(&r.id).is_some_and(|b| b.top + b.height < y)),
        )?;
        let rect = positions.get(&row.id)?;
        (y >= rect.top).then_some((row.id, Some((y - rect.top) / rect.height)))
    }

    pub(super) fn page_size(self, bottom: f32) -> isize {
        let positions = self.positions.read();
        self.visible()
            .partition_point(|row| {
                positions
                    .get(&row.id)
                    .is_some_and(|b| b.top + b.height <= bottom)
            })
            .max(1) as isize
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
            .visible()
            .iter()
            .map(|r| tree.nodes[r.index].clone())
            .collect()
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
