//! Attached gesture nodes and their recognizer instances: a node attaches when a contact lands
//! on it (or on a descendant), caching its graph's groups and relations and creating one
//! instance per leaf in the fixed pool; it detaches when idle, removed, or stripped of gestures.

use nativeview_abi::{EventFlags, NodeId, TimestampUs};
use nativeview_engine::ext::gesture::GestureState;
use nativeview_store::{NodeStore, ResourceId};

use super::host::{Cx, GestureHost};
use super::recognize::Rec;
use super::{GestureEngineState, MAX_ATTACHED_NODES, MAX_INSTANCES, NODE_DEADLINE};
use crate::compose::{Composition, RelationKind, TreePriority};
use crate::config::PointerFilter;
use crate::graph::{
    GestureGraphRes, GroupDesc, MAX_GRAPH_GROUPS, MAX_GRAPH_RELATIONS, RelationDesc,
};
use crate::handle::GestureHandle;
use crate::table::GestureTable;

/// A recognizer waiting to activate because another gesture it yields to is still deciding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Pending {
    #[default]
    None,
    Activate,
    /// A discrete gesture completed and activates + ends once unblocked.
    Finish,
}

/// One leaf of an attached node.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Instance {
    pub(crate) node: u8,
    pub(crate) slot: u8,
    pub(crate) parent: u8,
    pub(crate) position: u8,
    pub(crate) priority: TreePriority,
    pub(crate) handle: GestureHandle,
    pub(crate) filter: PointerFilter,
    pub(crate) state: GestureState,
    pub(crate) pending: Pending,
    /// Tracked contacts (bit = pointer table index) and trackpad streams.
    pub(crate) ptrs: u16,
    /// Finished while contacts it tracked stay down: it begins again only once they all lift.
    pub(crate) spent: bool,
    pub(crate) modifiers: EventFlags,
    pub(crate) ts: TimestampUs,
    pub(crate) deadline_ts: TimestampUs,
    pub(crate) rec: Rec,
}

/// A node with live or pending gestures.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AttachedNode {
    pub(crate) id: NodeId,
    /// The graph the instances were built from.
    pub(crate) graph: ResourceId,
    /// Distance from the root (ancestors have smaller depths).
    pub(crate) depth: u16,
    /// Connected to the store's root when it attached: leaving the tree then detaches it (a
    /// host's partial replica store never connects its nodes; only their removal counts there).
    pub(crate) connected: bool,
    /// Contacts (and trackpad streams) over the node.
    pub(crate) mask: u16,
    /// In the hit chain of the current `Down`.
    pub(crate) in_chain: bool,
    pub(crate) groups: [GroupDesc; MAX_GRAPH_GROUPS],
    pub(crate) group_count: u8,
    pub(crate) relations: [RelationDesc; MAX_GRAPH_RELATIONS],
    pub(crate) relation_count: u8,
    /// Per `Sequenced` group: the steps that succeeded.
    pub(crate) seq_done: [u16; MAX_GRAPH_GROUPS],
    /// Per `Sequenced` group: the steps that completed (taps): they stay unlocked after release.
    pub(crate) seq_sticky: [u16; MAX_GRAPH_GROUPS],
}

const NO_GROUP: GroupDesc = GroupDesc {
    op: Composition::Simultaneous,
    parent: crate::graph::GestureGroupIndex::NONE,
    position: 0,
    implicit: false,
};
const NO_RELATION: RelationDesc = RelationDesc {
    source: 0,
    kind: RelationKind::SimultaneousWith,
    target: GestureHandle::NONE,
};

impl AttachedNode {
    #[inline]
    pub(crate) fn groups(&self) -> &[GroupDesc] {
        &self.groups[..self.group_count as usize]
    }

    #[inline]
    pub(crate) fn relations(&self) -> &[RelationDesc] {
        &self.relations[..self.relation_count as usize]
    }

    /// `(group, position)` pairs from leaf `(parent, position)` up to the root.
    pub(crate) fn ancestors(
        &self,
        parent: u8,
        position: u8,
    ) -> impl Iterator<Item = (u8, u8)> + '_ {
        let mut cur = (parent, position);
        core::iter::from_fn(move || {
            let (g, pos) = cur;
            let grp = self.groups().get(g as usize)?;
            cur = (grp.parent.raw(), grp.position);
            Some((g, pos))
        })
    }

    /// The last child position of group `g` among `leaves` and nested groups.
    pub(crate) fn last_position(&self, g: u8, leaves: impl Iterator<Item = (u8, u8)>) -> u8 {
        let groups = self
            .groups()
            .iter()
            .filter(|x| x.parent.raw() == g)
            .map(|x| x.position);
        groups
            .chain(leaves.filter(|&(p, _)| p == g).map(|(_, pos)| pos))
            .max()
            .unwrap_or(0)
    }
}

/// Gesture nodes on the path from `hit` to the root, innermost first, with their depths.
pub(crate) fn hit_chain(
    store: &NodeStore,
    hit: Option<NodeId>,
) -> ([(NodeId, u16); MAX_ATTACHED_NODES], usize) {
    let mut chain = [(NodeId::NULL, 0u16); MAX_ATTACHED_NODES];
    let (mut n, mut steps) = (0usize, 0u16);
    let Some(mut cur) = hit else {
        return (chain, 0);
    };
    loop {
        let gesture = store
            .try_row::<GestureTable>(cur)
            .is_some_and(|r| !r.graph().is_none());
        if gesture && n < MAX_ATTACHED_NODES {
            chain[n] = (cur, steps);
            n += 1;
        }
        match store.parent(cur) {
            Some(p) if p != cur && steps < u16::MAX => {
                cur = p;
                steps += 1;
            }
            _ => break,
        }
    }
    for c in &mut chain[..n] {
        c.1 = steps - c.1;
    }
    (chain, n)
}

impl GestureEngineState {
    pub(crate) fn node_index(&self, id: NodeId) -> Option<usize> {
        self.nodes
            .iter()
            .position(|n| n.is_some_and(|n| n.id == id))
    }

    /// Attaches `id` (or refreshes its depth), creating its instances; `None` without a readable
    /// graph or a free node slot.
    pub(crate) fn attach(&mut self, store: &NodeStore, id: NodeId, depth: u16) -> Option<usize> {
        if let Some(n) = self.node_index(id) {
            if let Some(node) = self.nodes[n].as_mut() {
                node.depth = depth;
            }
            let _ = self.deadlines.cancel(NODE_DEADLINE + n as u32);
            return Some(n);
        }
        let row = store.try_row::<GestureTable>(id)?;
        let graph = store.resource::<GestureGraphRes>(row.graph())?;
        let n = self.nodes.iter().position(Option::is_none)?;
        // All of the node's recognizers fit, or the node does not attach (a partial graph would
        // break its composition).
        if self.pool.iter().filter(|x| x.is_none()).count() < graph.leaf_count() {
            return None;
        }
        let mut node = AttachedNode {
            id,
            graph: row.graph(),
            depth,
            connected: store.is_connected(id),
            mask: 0,
            in_chain: false,
            groups: [NO_GROUP; MAX_GRAPH_GROUPS],
            group_count: graph.group_count() as u8,
            relations: [NO_RELATION; MAX_GRAPH_RELATIONS],
            relation_count: graph.relation_count() as u8,
            seq_done: [0; MAX_GRAPH_GROUPS],
            seq_sticky: [0; MAX_GRAPH_GROUPS],
        };
        for (i, slot) in node.groups[..graph.group_count()].iter_mut().enumerate() {
            *slot = graph.group(i)?;
        }
        for (dst, r) in node.relations.iter_mut().zip(graph.relations()) {
            *dst = r;
        }
        self.nodes[n] = Some(node);
        for (slot, leaf) in graph.leaves().enumerate() {
            let Some(i) = self.pool.iter().position(Option::is_none) else {
                break; // never: the free slots were counted
            };
            let mut rec = Rec::new(leaf.recognizer);
            if let Rec::Custom(c) = &mut rec {
                c.object = self.registry.acquire(c.cfg.kind_id);
            }
            self.pool[i] = Some(Instance {
                node: n as u8,
                slot: slot as u8,
                parent: leaf.parent.raw(),
                position: leaf.position,
                priority: leaf.priority,
                handle: leaf.handle,
                filter: leaf.recognizer.pointers(),
                state: GestureState::Undetermined,
                pending: Pending::None,
                ptrs: 0,
                spent: false,
                modifiers: EventFlags::EMPTY,
                ts: TimestampUs(0),
                deadline_ts: TimestampUs(0),
                rec,
            });
        }
        self.order_dirty = true;
        Some(n)
    }

    /// Frees node `n` and its instances (no events).
    pub(crate) fn detach(&mut self, n: usize) {
        for i in 0..MAX_INSTANCES {
            if self.pool[i].is_some_and(|x| x.node as usize == n) {
                self.free_instance(i);
            }
        }
        self.nodes[n] = None;
        let _ = self.deadlines.cancel(NODE_DEADLINE + n as u32);
        self.order_dirty = true;
    }

    fn free_instance(&mut self, i: usize) {
        if let Some(Instance {
            rec: Rec::Custom(c),
            ..
        }) = self.pool[i]
            && let Some(o) = c.object
        {
            self.registry.release(o);
        }
        self.pool[i] = None;
        let _ = self.deadlines.cancel(i as u32);
    }

    /// Cancels and frees nodes that left the store or the tree they attached in (a detached
    /// subtree stays live but disconnected), lost their gestures or got different ones (a detach
    /// mid-gesture ends cleanly: `Cancelled`, then `on_finalize(false)`; the next contact attaches
    /// the new graph).
    pub(crate) fn sweep_removed<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        for n in 0..MAX_ATTACHED_NODES {
            let Some(node) = self.nodes[n] else { continue };
            let store = cx.host.store();
            let present = if node.connected {
                store.is_connected(node.id)
            } else {
                store.is_live(node.id)
            };
            if present
                && store
                    .try_row::<GestureTable>(node.id)
                    .is_some_and(|r| r.graph() == node.graph)
            {
                continue;
            }
            for i in 0..MAX_INSTANCES {
                if self.pool[i].is_some_and(|x| x.node as usize == n && x.state.is_live()) {
                    self.terminate(cx, i, GestureState::Cancelled);
                }
            }
            self.detach(n);
        }
    }

    /// Detaches idle nodes; a node whose completed sequence step (a tap) waits for the next step
    /// stays attached for the double-tap window.
    pub(crate) fn collect(&mut self) {
        for n in 0..MAX_ATTACHED_NODES {
            let Some(node) = self.nodes[n].as_mut() else {
                continue;
            };
            if node.mask != 0 {
                continue;
            }
            for g in 0..MAX_GRAPH_GROUPS {
                node.seq_done[g] &= node.seq_sticky[g];
            }
            let waiting = node.seq_done.iter().any(|&b| b != 0);
            let live = self
                .pool
                .iter()
                .flatten()
                .any(|x| x.node as usize == n && x.state.is_live());
            if live {
                continue;
            }
            if !waiting {
                self.detach(n);
            } else if self.deadlines.get(NODE_DEADLINE + n as u32).is_none() {
                let _ = self
                    .deadlines
                    .set(NODE_DEADLINE + n as u32, self.settings.double_tap_ms.0);
            }
        }
    }

    /// Recomputes the evaluation order: high-priority gestures outermost first, then the rest
    /// innermost first, then by slot.
    pub(crate) fn refresh_order(&mut self) {
        if !self.order_dirty {
            return;
        }
        self.order_dirty = false;
        let key = |x: &Instance, nodes: &[Option<AttachedNode>; MAX_ATTACHED_NODES]| {
            let depth = nodes[x.node as usize].map_or(0, |n| n.depth) as u32;
            let tier = if x.priority == TreePriority::High {
                depth
            } else {
                0x1_0000 + (0xFFFF - depth)
            };
            (tier << 8) | x.slot as u32
        };
        let mut len = 0;
        for i in 0..MAX_INSTANCES {
            let Some(x) = self.pool[i] else { continue };
            let k = key(&x, &self.nodes);
            let mut at = len;
            while at > 0
                && self.pool[self.order[at - 1] as usize].is_some_and(|y| key(&y, &self.nodes) > k)
            {
                self.order[at] = self.order[at - 1];
                at -= 1;
            }
            self.order[at] = i as u8;
            len += 1;
        }
        self.order_len = super::InstanceOrderLen(len as u8);
    }
}
