//! Persistent [`ElementId`] assignment and 3-phase identity transfer across edits.

use std::collections::HashMap;

use nativeview_view_syntax::ByteSpan;

use crate::change::Patch;

use super::tree::{TreeNode, TreeNodeId, ViewForest, ViewNodeKind};

/// Persistent monotonic identity assigned to one `view!` node for the lifetime of a
/// [`Document`](crate::Document) (never written into source).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ElementId(pub u64);

/// Explicit source range moved by a structural edit (`old_start..old_end` in pre-edit source
/// became `new_start..new_end` in post-edit source), carried alongside [`Patch`] so identity
/// transfer needs zero guessing even across identical duplicate subtrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovedRange {
    /// Start byte offset in pre-edit text.
    pub old_start: usize,
    /// End byte offset in pre-edit text.
    pub old_end: usize,
    /// Start byte offset in post-edit text.
    pub new_start: usize,
    /// End byte offset in post-edit text.
    pub new_end: usize,
}

impl MovedRange {
    /// Returns the inverse moved range (swapping old and new spans) for undo/redo replay.
    #[inline]
    pub const fn inverse(self) -> Self {
        Self {
            old_start: self.new_start,
            old_end: self.new_end,
            new_start: self.old_start,
            new_end: self.old_end,
        }
    }
}

/// Persistent mapping between a parsed [`ViewForest`] and monotonic [`ElementId`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ElementMap {
    forest: ViewForest,
    node_to_id: Vec<ElementId>,
    id_to_node: HashMap<ElementId, TreeNodeId>,
    next_id: u64,
}

impl ElementMap {
    /// Parses `src` and assigns fresh monotonic [`ElementId`]s starting at `ElementId(1)`.
    pub fn new(src: &str) -> Self {
        let forest = ViewForest::parse(src);
        let mut node_to_id = Vec::with_capacity(forest.nodes().len());
        let mut id_to_node = HashMap::with_capacity(forest.nodes().len());
        let mut next_id = 1u64;
        for node in forest.nodes() {
            let eid = ElementId(next_id);
            next_id += 1;
            node_to_id.push(eid);
            id_to_node.insert(eid, node.id);
        }
        Self {
            forest,
            node_to_id,
            id_to_node,
            next_id,
        }
    }

    /// Borrows the retained [`ViewForest`].
    #[inline]
    pub fn forest(&self) -> &ViewForest {
        &self.forest
    }

    /// Returns the [`ElementId`] of `node`.
    #[inline]
    pub fn id_of(&self, node: TreeNodeId) -> Option<ElementId> {
        self.node_to_id.get(node.0).copied()
    }

    /// Returns the [`TreeNodeId`] currently holding `id`.
    #[inline]
    pub fn node_of(&self, id: ElementId) -> Option<TreeNodeId> {
        self.id_to_node.get(&id).copied()
    }

    /// Returns the current [`ByteSpan`] of `id`, if it still exists in this document.
    #[inline]
    pub fn span_of(&self, id: ElementId) -> Option<ByteSpan> {
        let tid = self.node_of(id)?;
        self.forest.get(tid).map(|n| n.span)
    }

    /// Returns the [`ElementId`] of the node whose exact span equals `span`.
    #[inline]
    pub fn id_by_span(&self, span: ByteSpan) -> Option<ElementId> {
        self.forest.node_by_span(span).and_then(|t| self.id_of(t))
    }

    /// Returns the [`ElementId`] of the innermost node covering `offset`.
    #[inline]
    pub fn id_at_offset(&self, offset: usize) -> Option<ElementId> {
        self.forest
            .innermost_at_offset(offset)
            .and_then(|t| self.id_of(t))
    }

    /// Iterates over every `(ElementId, ByteSpan)` in pre-order.
    pub fn iter(&self) -> impl Iterator<Item = (ElementId, ByteSpan)> + '_ {
        self.forest
            .nodes()
            .iter()
            .zip(self.node_to_id.iter())
            .map(|(n, &id)| (id, n.span))
    }

    /// Returns matched `(old_span, new_span)` pairs for every [`ElementId`] present in both
    /// `older` and `self`.
    pub fn matched_span_pairs(&self, older: &ElementMap) -> Vec<(ByteSpan, ByteSpan)> {
        self.iter()
            .filter_map(|(eid, new_span)| older.span_of(eid).map(|old_span| (old_span, new_span)))
            .collect()
    }

    /// Returns `(span, ElementId)` for every node whose span is deleted or modified by `patch`
    /// (used to restore exact `ElementId`s on undo/redo of structural deletes).
    pub(crate) fn affected_identities(&self, patch: &Patch) -> Vec<(ByteSpan, ElementId)> {
        if patch.is_empty() {
            return Vec::new();
        }
        self.iter()
            .filter(|&(_, span)| {
                patch.changes().iter().any(|c| {
                    if c.range.start == c.range.end {
                        c.range.start > span.start && c.range.start < span.end
                    } else {
                        c.range.start < span.end && c.range.end > span.start
                    }
                })
            })
            .map(|(id, span)| (span, id))
            .collect()
    }

    /// Carries [`ElementId`]s forward from `self` to `new_src` after `patch` and any explicit
    /// Studio [`MovedRange`]s:
    ///
    /// - **Phase 0**: explicit [`MovedRange`]s map exact moved subtrees with zero guessing.
    /// - **Phase 1**: exact [`Patch::map`] offset match with matching `(kind, tag)`.
    /// - **Phase 2**: strictly unique structural fingerprint match within the same component/file
    ///   (never guessing across ambiguous duplicate siblings per `studio.md` §4.1).
    /// - **Phase 3**: fresh monotonic [`ElementId`] for every unmatched new node.
    pub fn update(&self, new_src: &str, patch: &Patch, moves: &[MovedRange]) -> Self {
        self.update_with_restored(new_src, patch, moves, &[])
    }

    /// Like [`Self::update`], additionally restoring exact `(ByteSpan, ElementId)` identities for
    /// deleted elements resurrected by undo/redo.
    pub(crate) fn update_with_restored(
        &self,
        new_src: &str,
        patch: &Patch,
        moves: &[MovedRange],
        restored: &[(ByteSpan, ElementId)],
    ) -> Self {
        let new_forest = ViewForest::parse(new_src);
        let old_nodes = self.forest.nodes();
        let new_nodes = new_forest.nodes();
        let mut st = MatchState {
            old_nodes,
            new_nodes,
            old_ids: &self.node_to_id,
            assigned: vec![None; new_nodes.len()],
            used_old: vec![false; old_nodes.len()],
        };

        st.phase0_moved_ranges(moves);
        st.phase0_restored_spans(restored);
        // Phase 1a: exact shifted offsets whose header fingerprint did not change (preserves
        // unchanged elements and untouched duplicate siblings).
        st.phase1_patch_offsets(patch, true);
        // Phase 1b: unique structural fingerprint matches BEFORE fuzzy offset matching so byte-diff
        // prefix collisions on swapped siblings (e.g. `Counter(test_id: "a")` vs `"b"` or
        // `Text("a")` vs `Text("b")`) never cross-pair identities.
        st.phase2_unique_fingerprints();
        // Phase 1c: unique explicit `test_id` anchor match (survives simultaneous move + prop edit).
        st.phase2_unique_test_ids();
        // Phase 1d: in-place edited nodes whose span start maps through `patch` with same (kind, tag).
        st.phase1_patch_offsets(patch, false);
        st.phase2_refine_containers_and_children();

        // Phase 3: Fresh monotonic `ElementId` for every still-unmatched new node.
        let mut next_id = self.next_id;
        for id in st.assigned.iter().flatten() {
            next_id = next_id.max(id.0.saturating_add(1));
        }
        let mut node_to_id = Vec::with_capacity(new_nodes.len());
        let mut id_to_node = HashMap::with_capacity(new_nodes.len());
        for (j, maybe_id) in st.assigned.into_iter().enumerate() {
            let eid = maybe_id.unwrap_or_else(|| {
                let fresh = ElementId(next_id);
                next_id += 1;
                fresh
            });
            node_to_id.push(eid);
            id_to_node.insert(eid, TreeNodeId(j));
        }
        Self {
            forest: new_forest,
            node_to_id,
            id_to_node,
            next_id,
        }
    }
}

struct MatchState<'a> {
    old_nodes: &'a [TreeNode],
    new_nodes: &'a [TreeNode],
    old_ids: &'a [ElementId],
    assigned: Vec<Option<ElementId>>,
    used_old: Vec<bool>,
}

impl MatchState<'_> {
    #[inline]
    fn assign(&mut self, oi: usize, ni: usize) {
        self.assigned[ni] = Some(self.old_ids[oi]);
        self.used_old[oi] = true;
    }

    fn phase0_moved_ranges(&mut self, moves: &[MovedRange]) {
        let mut sorted: Vec<MovedRange> = moves.to_vec();
        sorted.sort_by_key(|m| m.new_end.saturating_sub(m.new_start));
        for m in sorted {
            let old_in: Vec<usize> = self
                .old_nodes
                .iter()
                .enumerate()
                .filter(|&(i, n)| {
                    !self.used_old[i] && n.span.start >= m.old_start && n.span.end <= m.old_end
                })
                .map(|(i, _)| i)
                .collect();
            let new_in: Vec<usize> = self
                .new_nodes
                .iter()
                .enumerate()
                .filter(|&(j, n)| {
                    self.assigned[j].is_none()
                        && n.span.start >= m.new_start
                        && n.span.end <= m.new_end
                })
                .map(|(j, _)| j)
                .collect();
            if !old_in.is_empty()
                && old_in.len() == new_in.len()
                && old_in.iter().zip(&new_in).all(|(&oi, &ni)| {
                    self.old_nodes[oi].kind == self.new_nodes[ni].kind
                        && self.old_nodes[oi].tag == self.new_nodes[ni].tag
                })
            {
                for (&oi, &ni) in old_in.iter().zip(&new_in) {
                    self.assign(oi, ni);
                }
            } else if let (Some(oi), Some(ni)) = (
                old_in.iter().copied().find(|&i| {
                    self.old_nodes[i].span.start == m.old_start
                        && self.old_nodes[i].span.end == m.old_end
                }),
                new_in.iter().copied().find(|&j| {
                    self.new_nodes[j].span.start == m.new_start
                        && self.new_nodes[j].span.end == m.new_end
                }),
            ) && self.old_nodes[oi].kind == self.new_nodes[ni].kind
                && self.old_nodes[oi].tag == self.new_nodes[ni].tag
            {
                self.assign(oi, ni);
            }
        }
    }

    fn phase0_restored_spans(&mut self, restored: &[(ByteSpan, ElementId)]) {
        if restored.is_empty() {
            return;
        }
        for &(span, eid) in restored {
            // Never duplicate an ID already carried onto a surviving node.
            if self.assigned.iter().any(|a| *a == Some(eid)) {
                continue;
            }
            if let Some(ni) = self
                .new_nodes
                .iter()
                .position(|n| n.span == span && self.assigned[n.id.0].is_none())
            {
                self.assigned[ni] = Some(eid);
                if let Some(oi) = self.old_ids.iter().position(|&id| id == eid) {
                    self.used_old[oi] = true;
                }
            }
        }
    }

    fn phase1_patch_offsets(&mut self, patch: &Patch, require_same_fp: bool) {
        let mut new_by_start: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut new_by_tag: HashMap<usize, Vec<usize>> = HashMap::new();
        for (j, n) in self.new_nodes.iter().enumerate() {
            if self.assigned[j].is_none() {
                new_by_start.entry(n.span.start).or_default().push(j);
                new_by_tag.entry(n.tag_span.start).or_default().push(j);
            }
        }
        let matches_node = |o: &TreeNode, n: &TreeNode| -> bool {
            o.kind == n.kind
                && o.tag == n.tag
                && (!require_same_fp || node_fingerprint(o) == node_fingerprint(n))
        };
        let mut mapped_by_new: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, o) in self.old_nodes.iter().enumerate() {
            if self.used_old[i] {
                continue;
            }
            let mut candidates = Vec::new();
            if let Some(ms) = patch.map(o.span.start)
                && let Some(js) = new_by_start.get(&ms)
            {
                candidates.extend(
                    js.iter()
                        .copied()
                        .filter(|&j| matches_node(o, &self.new_nodes[j])),
                );
            }
            if candidates.is_empty()
                && o.span.start != o.tag_span.start
                && let Some(mt) = patch.map(o.tag_span.start)
                && let Some(js) = new_by_tag.get(&mt)
            {
                candidates.extend(
                    js.iter()
                        .copied()
                        .filter(|&j| matches_node(o, &self.new_nodes[j])),
                );
            }
            if candidates.len() == 1 {
                mapped_by_new.entry(candidates[0]).or_default().push(i);
            }
        }
        for (ni, ois) in mapped_by_new {
            if ois.len() == 1 && !self.used_old[ois[0]] && self.assigned[ni].is_none() {
                self.assign(ois[0], ni);
            }
        }
    }

    fn phase2_unique_fingerprints(&mut self) {
        let mut old_fps: HashMap<NodeFp<'_>, Vec<usize>> = HashMap::new();
        for (i, o) in self.old_nodes.iter().enumerate() {
            if !self.used_old[i] {
                old_fps.entry(node_fingerprint(o)).or_default().push(i);
            }
        }
        let mut new_fps: HashMap<NodeFp<'_>, Vec<usize>> = HashMap::new();
        for (j, n) in self.new_nodes.iter().enumerate() {
            if self.assigned[j].is_none() {
                new_fps.entry(node_fingerprint(n)).or_default().push(j);
            }
        }
        for (k, ois) in old_fps {
            if ois.len() == 1
                && let Some(nis) = new_fps.get(&k)
                && nis.len() == 1
            {
                self.assign(ois[0], nis[0]);
            }
        }
    }

    fn phase2_unique_test_ids(&mut self) {
        #[derive(Hash, PartialEq, Eq)]
        struct TestIdKey<'a>(Option<&'a str>, ViewNodeKind, Option<&'a str>, &'a str);
        let mut old_ids: HashMap<TestIdKey<'_>, Vec<usize>> = HashMap::new();
        for (i, o) in self.old_nodes.iter().enumerate() {
            if !self.used_old[i]
                && let Some(tid) = o.test_id.as_deref()
            {
                old_ids
                    .entry(TestIdKey(
                        o.enclosing_fn.as_deref(),
                        o.kind,
                        o.tag.as_deref(),
                        tid,
                    ))
                    .or_default()
                    .push(i);
            }
        }
        let mut new_ids: HashMap<TestIdKey<'_>, Vec<usize>> = HashMap::new();
        for (j, n) in self.new_nodes.iter().enumerate() {
            if self.assigned[j].is_none()
                && let Some(tid) = n.test_id.as_deref()
            {
                new_ids
                    .entry(TestIdKey(
                        n.enclosing_fn.as_deref(),
                        n.kind,
                        n.tag.as_deref(),
                        tid,
                    ))
                    .or_default()
                    .push(j);
            }
        }
        for (k, ois) in old_ids {
            if ois.len() == 1
                && let Some(nis) = new_ids.get(&k)
                && nis.len() == 1
            {
                self.assign(ois[0], nis[0]);
            }
        }
    }

    fn phase2_refine_containers_and_children(&mut self) {
        loop {
            let mut matched_any = false;
            #[derive(Hash, PartialEq, Eq)]
            struct CKey<'a>(
                Option<&'a str>,
                ViewNodeKind,
                Option<&'a str>,
                &'a str,
                Vec<ElementId>,
            );
            let mut old_c: HashMap<CKey<'_>, Vec<usize>> = HashMap::new();
            for (i, o) in self.old_nodes.iter().enumerate() {
                if !self.used_old[i] && !o.children.is_empty() {
                    let cids = o.children.iter().map(|c| self.old_ids[c.0]).collect();
                    old_c
                        .entry(CKey(
                            o.enclosing_fn.as_deref(),
                            o.kind,
                            o.tag.as_deref(),
                            &o.normalized_args,
                            cids,
                        ))
                        .or_default()
                        .push(i);
                }
            }
            let mut new_c: HashMap<CKey<'_>, Vec<usize>> = HashMap::new();
            for (j, n) in self.new_nodes.iter().enumerate() {
                if self.assigned[j].is_none()
                    && !n.children.is_empty()
                    && let Some(cids) = n
                        .children
                        .iter()
                        .map(|c| self.assigned[c.0])
                        .collect::<Option<Vec<_>>>()
                {
                    new_c
                        .entry(CKey(
                            n.enclosing_fn.as_deref(),
                            n.kind,
                            n.tag.as_deref(),
                            &n.normalized_args,
                            cids,
                        ))
                        .or_default()
                        .push(j);
                }
            }
            for (k, ois) in old_c {
                if ois.len() == 1
                    && let Some(nis) = new_c.get(&k)
                    && nis.len() == 1
                {
                    self.assign(ois[0], nis[0]);
                    matched_any = true;
                }
            }

            #[derive(Hash, PartialEq, Eq)]
            struct PKey<'a>(
                ElementId,
                ViewNodeKind,
                Option<&'a str>,
                Option<&'a str>,
                Option<&'a str>,
                &'a str,
            );
            let mut old_ch: HashMap<PKey<'_>, Vec<usize>> = HashMap::new();
            for (i, o) in self.old_nodes.iter().enumerate() {
                if !self.used_old[i]
                    && let Some(p) = o.parent
                    && self.used_old[p.0]
                {
                    old_ch
                        .entry(PKey(
                            self.old_ids[p.0],
                            o.kind,
                            o.tag.as_deref(),
                            o.test_id.as_deref(),
                            o.static_text.as_deref(),
                            &o.normalized_args,
                        ))
                        .or_default()
                        .push(i);
                }
            }
            let mut new_ch: HashMap<PKey<'_>, Vec<usize>> = HashMap::new();
            for (j, n) in self.new_nodes.iter().enumerate() {
                if self.assigned[j].is_none()
                    && let Some(p) = n.parent
                    && let Some(pid) = self.assigned[p.0]
                {
                    new_ch
                        .entry(PKey(
                            pid,
                            n.kind,
                            n.tag.as_deref(),
                            n.test_id.as_deref(),
                            n.static_text.as_deref(),
                            &n.normalized_args,
                        ))
                        .or_default()
                        .push(j);
                }
            }
            for (k, ois) in old_ch {
                if ois.len() == 1
                    && let Some(nis) = new_ch.get(&k)
                    && nis.len() == 1
                {
                    self.assign(ois[0], nis[0]);
                    matched_any = true;
                }
            }
            if !matched_any {
                break;
            }
        }
    }
}

#[derive(Hash, PartialEq, Eq)]
struct NodeFp<'a>(
    Option<&'a str>,
    ViewNodeKind,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    &'a str,
);

#[inline]
fn node_fingerprint(n: &TreeNode) -> NodeFp<'_> {
    NodeFp(
        n.enclosing_fn.as_deref(),
        n.kind,
        n.tag.as_deref(),
        n.test_id.as_deref(),
        n.static_text.as_deref(),
        n.normalized_args.as_str(),
    )
}
