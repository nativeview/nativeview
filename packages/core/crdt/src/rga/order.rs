//! Linear order of an [`RgaList`]: kept up to date on append, rebuilt in one walk otherwise.

use std::collections::BTreeSet;

use super::RgaList;
use crate::hlc::OpId;

/// Reusable flat-index scratch buffers for [`RgaList::rebuild_order`] (zero heap allocations on
/// warm rebuilds; stays empty until a rebuild is actually required).
#[derive(Debug, Clone, Default)]
pub(super) struct RgaRebuildScratch {
    keys: Vec<OpId>,
    deleted_flags: Vec<bool>,
    after_ids: Vec<Option<OpId>>,
    first_child: Vec<usize>,
    next_sibling: Vec<usize>,
    is_root: Vec<bool>,
    visited: Vec<bool>,
    stack: Vec<usize>,
}

impl<T> RgaList<T> {
    pub(super) fn try_find_fast_insert_pos(
        &self,
        after_id: Option<OpId>,
        id: OpId,
        parent_exists: bool,
    ) -> Option<usize> {
        match after_id {
            None => {
                if self.all_order.first().is_none_or(|&first_root| {
                    id > first_root || self.cycle_nodes.contains(&first_root)
                }) {
                    Some(0)
                } else {
                    None
                }
            }
            Some(parent) => {
                if !parent_exists {
                    return None;
                }
                let parent_idx = if self.all_order.last() == Some(&parent) {
                    self.all_order.len() - 1
                } else {
                    self.all_order.iter().rposition(|&x| x == parent)?
                };
                let pos = parent_idx + 1;
                if pos == self.all_order.len() {
                    return Some(pos);
                }
                let next_id = self.all_order[pos];
                let next_after = self.nodes.get(&next_id)?.after_id;
                if next_after != Some(parent) || id > next_id {
                    Some(pos)
                } else {
                    None
                }
            }
        }
    }

    pub(super) fn insert_into_cached_orders(&mut self, insert_pos: usize, id: OpId, deleted: bool) {
        if !deleted {
            if insert_pos == self.all_order.len() {
                self.visible_order.push(id);
            } else if insert_pos == 0 {
                self.visible_order.insert(0, id);
            } else {
                let prev_visible = self.all_order[..insert_pos]
                    .iter()
                    .rev()
                    .copied()
                    .find(|prev_id| self.nodes.get(prev_id).is_some_and(|n| !n.deleted));
                match prev_visible {
                    None => self.visible_order.insert(0, id),
                    Some(prev_id) => {
                        if self.visible_order.last() == Some(&prev_id) {
                            self.visible_order.push(id);
                        } else if let Some(vis_idx) =
                            self.visible_order.iter().rposition(|&x| x == prev_id)
                        {
                            self.visible_order.insert(vis_idx + 1, id);
                        } else {
                            self.visible_order.push(id);
                        }
                    }
                }
            }
        }

        if insert_pos == self.all_order.len() {
            self.all_order.push(id);
        } else {
            self.all_order.insert(insert_pos, id);
        }
    }

    /// Flat-index iterative pre-order DFS over the anchor forest with descending `OpId`
    /// sibling order. Reuses `all_order`, `visible_order`, and `scratch` buffers in place and
    /// guarantees termination even when out-of-order orphan nodes or malformed anchor cycles exist.
    pub(super) fn rebuild_order(&mut self) {
        self.all_order.clear();
        self.visible_order.clear();
        self.orphan_parents.clear();
        self.cycle_nodes.clear();

        let n = self.nodes.len();
        if n == 0 {
            return;
        }

        const NONE: usize = usize::MAX;
        let sc = self
            .scratch
            .get_or_insert_with(|| Box::new(RgaRebuildScratch::default()));
        sc.keys.clear();
        sc.deleted_flags.clear();
        sc.after_ids.clear();
        sc.keys.reserve(n);
        sc.deleted_flags.reserve(n);
        sc.after_ids.reserve(n);
        for (&id, node) in &self.nodes {
            sc.keys.push(id);
            sc.deleted_flags.push(node.deleted);
            sc.after_ids.push(node.after_id);
        }

        sc.first_child.clear();
        sc.first_child.resize(n, NONE);
        sc.next_sibling.clear();
        sc.next_sibling.resize(n, NONE);
        sc.is_root.clear();
        sc.is_root.resize(n, false);
        sc.visited.clear();
        sc.visited.resize(n, false);
        sc.stack.clear();

        // Iterate descending so prepending to each parent's child list stores children in
        // ascending OpId order; pushing onto the LIFO stack pops highest OpId first.
        for i in (0..n).rev() {
            match sc.after_ids[i] {
                Some(parent) => match sc.keys.binary_search(&parent) {
                    Ok(p_idx) => {
                        sc.next_sibling[i] = sc.first_child[p_idx];
                        sc.first_child[p_idx] = i;
                    }
                    Err(_) => {
                        self.orphan_parents.insert(parent);
                        sc.is_root[i] = true;
                    }
                },
                None => {
                    sc.is_root[i] = true;
                }
            }
        }

        let mut visited_count = 0usize;
        for (i, &root) in sc.is_root.iter().enumerate() {
            if root {
                sc.stack.push(i);
            }
        }

        self.all_order.reserve(n);
        let keys = &sc.keys;
        let deleted_flags = &sc.deleted_flags;
        let first_child = &sc.first_child;
        let next_sibling = &sc.next_sibling;
        let stack = &mut sc.stack;
        let visited = &mut sc.visited;

        let drain_stack = |stack: &mut Vec<usize>,
                           visited: &mut [bool],
                           visited_count: &mut usize,
                           all_order: &mut Vec<OpId>,
                           visible_order: &mut Vec<OpId>,
                           mut cycle_sink: Option<&mut BTreeSet<OpId>>| {
            while let Some(idx) = stack.pop() {
                if visited[idx] {
                    continue;
                }
                visited[idx] = true;
                *visited_count += 1;
                let id = keys[idx];
                if let Some(sink) = cycle_sink.as_deref_mut() {
                    sink.insert(id);
                }
                all_order.push(id);
                if !deleted_flags[idx] {
                    visible_order.push(id);
                }
                let mut child = first_child[idx];
                while child != NONE {
                    stack.push(child);
                    child = next_sibling[child];
                }
            }
        };

        drain_stack(
            stack,
            visited,
            &mut visited_count,
            &mut self.all_order,
            &mut self.visible_order,
            None,
        );

        // Defensive fallback: if any cyclic component had no external root, visit remaining
        // nodes deterministically from highest OpId downward.
        if visited_count < n {
            for i in (0..n).rev() {
                if visited[i] {
                    continue;
                }
                stack.push(i);
                drain_stack(
                    stack,
                    visited,
                    &mut visited_count,
                    &mut self.all_order,
                    &mut self.visible_order,
                    Some(&mut self.cycle_nodes),
                );
            }
        }
    }
}
