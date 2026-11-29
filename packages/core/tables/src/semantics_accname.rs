//! Zero-allocation [`SemanticScratch`] and W3C AccName 1.2 accessible-name computation over
//! `&NodeStore`.

use nve_abi::{NodeId, xxh64};
use nve_store::{NodeStore, NveTable, TableStorage};

use crate::semantics::{MAX_SEMANTIC_TREE_DEPTH, SemanticStyleOracle, is_subtree_pruned};
use crate::semantics_role::resolve_node_role;
use crate::tables::{Accessibility, AriaRelations, DebugId, Image, TextContent, TextInput};

const LABELLED_BY_VISITED_INLINE: usize = 16;

/// Capacity-retaining scratch buffers for zero-allocation semantic queries (`visit_by_role`,
/// `aria-labelledby` resolution, and AccName 1.2 computation).
#[derive(Debug, Default)]
pub struct SemanticScratch {
    pub(crate) modal_dfs: Vec<NodeId>,
    /// DFS stack `(node, flags)`: bit 0 = parent visibility hidden, bit 1 = parent disabled.
    pub(crate) tree_dfs: Vec<(NodeId, u8)>,
    /// Content-walk DFS stack `(node, depth, parent_vis_hidden)`.
    pub(crate) content_dfs: Vec<(NodeId, u16, bool)>,
    /// Sorted `(xxh64(dom_id, 0), NodeId)` index for zero-alloc O(log N) `aria-labelledby` lookup.
    pub(crate) dom_id_index: Vec<(u64, NodeId)>,
    /// Reusable buffer for normalized accessible names.
    pub(crate) name_buf: String,
    /// Spill storage if an `aria-labelledby` token list exceeds 16 unique targets.
    pub(crate) visited_spill: Vec<NodeId>,
    dom_id_indexed: bool,
}

impl SemanticScratch {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pre-sizes scratch buffers for a tree of approximately `node_cap` nodes.
    pub fn with_capacity(node_cap: usize) -> Self {
        Self {
            modal_dfs: Vec::with_capacity(node_cap.min(64)),
            tree_dfs: Vec::with_capacity(node_cap.min(256)),
            content_dfs: Vec::with_capacity(64),
            dom_id_index: Vec::with_capacity(node_cap.min(256)),
            name_buf: String::with_capacity(128),
            visited_spill: Vec::new(),
            dom_id_indexed: false,
        }
    }

    #[inline]
    pub(crate) fn begin_query_pass(&mut self) {
        self.dom_id_indexed = false;
    }

    fn ensure_dom_id_index(&mut self, store: &NodeStore) {
        if self.dom_id_indexed {
            return;
        }
        self.dom_id_index.clear();
        if let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(DebugId::slot())
        {
            for &nid in owners.iter().take(row_count) {
                if !store.is_live(nid) {
                    continue;
                }
                let dom_id = store.row::<DebugId>(nid).id();
                if !dom_id.is_empty() {
                    self.dom_id_index.push((xxh64(dom_id.as_bytes(), 0), nid));
                }
            }
        }
        // `sort_unstable_by` is in-place (O(1) stack, 0 heap allocs).
        self.dom_id_index
            .sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.raw().cmp(&b.1.raw())));
        self.dom_id_indexed = true;
    }

    /// Resolves a DOM `id` token using the sorted `(xxh64(dom_id, 0), NodeId)` index with exact
    /// string verification on hash hit (zero heap allocations on warm scratch).
    pub(crate) fn lookup_dom_id(&mut self, store: &NodeStore, token: &str) -> Option<NodeId> {
        if token.is_empty() {
            return None;
        }
        self.ensure_dom_id_index(store);
        let target_hash = xxh64(token.as_bytes(), 0);
        let start = self.dom_id_index.partition_point(|&(h, _)| h < target_hash);
        for &(h, nid) in &self.dom_id_index[start..] {
            if h != target_hash {
                break;
            }
            if store
                .try_row::<DebugId>(nid)
                .is_some_and(|d| d.id() == token)
            {
                return Some(nid);
            }
        }
        None
    }
}

#[inline]
pub(crate) fn has_non_ascii_whitespace(s: &str) -> bool {
    s.bytes().any(|b| !b.is_ascii_whitespace())
}

#[inline]
pub(crate) fn append_normalized(
    out: &mut String,
    pending_space: &mut bool,
    seg: &str,
    word_boundary: bool,
) {
    if seg.is_empty() {
        return;
    }
    if word_boundary && !out.is_empty() {
        *pending_space = true;
    }
    let mut emitted_any = false;
    for ch in seg.chars() {
        if ch.is_ascii_whitespace() {
            if !out.is_empty() {
                *pending_space = true;
            }
        } else {
            if *pending_space {
                out.push(' ');
                *pending_space = false;
            }
            out.push(ch);
            emitted_any = true;
        }
    }
    if word_boundary && emitted_any {
        *pending_space = true;
    }
}

fn visited_insert(
    inline: &mut [NodeId; LABELLED_BY_VISITED_INLINE],
    inline_len: &mut usize,
    spill: &mut Vec<NodeId>,
    id: NodeId,
) -> bool {
    if inline[..*inline_len].contains(&id) || spill.contains(&id) {
        return false;
    }
    if *inline_len < LABELLED_BY_VISITED_INLINE {
        inline[*inline_len] = id;
        *inline_len += 1;
    } else {
        spill.push(id);
    }
    true
}

fn collect_name_without_labelledby<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    in_labelledby_traversal: bool,
    content_dfs: &mut Vec<(NodeId, u16, bool)>,
    out: &mut String,
    pending_space: &mut bool,
) {
    // Step 2C: explicit `aria-label`.
    if let Some(a11y) = store.try_row::<Accessibility>(id) {
        let lbl = a11y.label();
        if has_non_ascii_whitespace(lbl) {
            append_normalized(out, pending_space, lbl, true);
            return;
        }
    }
    // Step 2D: host native `Image::alt`.
    if let Some(img) = store.try_row::<Image>(id) {
        let alt = img.alt();
        if has_non_ascii_whitespace(alt) {
            append_normalized(out, pending_space, alt, true);
            return;
        }
    }
    // Step 2F: name from content (always allowed inside `aria-labelledby` targets, otherwise gated
    // by `ResolvedRole::supports_name_from_content`).
    let start_len = out.len();
    if in_labelledby_traversal || resolve_node_role(store, id).supports_name_from_content() {
        if let Some(tc) = store.try_row::<TextContent>(id) {
            let txt = tc.text();
            if !txt.is_empty() {
                append_normalized(out, pending_space, txt, !store.is_inline(id));
            }
        }
        content_dfs.clear();
        for &child in store.children(id).iter().rev() {
            content_dfs.push((child, 1, false));
        }
        while let Some((cur, depth, parent_vis_hidden)) = content_dfs.pop() {
            if usize::from(depth) > MAX_SEMANTIC_TREE_DEPTH
                || is_subtree_pruned(store, oracle, cur, false)
            {
                continue;
            }
            let cur_vis_hidden = oracle.visibility(store, cur).resolve(parent_vis_hidden);
            if cur_vis_hidden {
                for &child in store.children(cur).iter().rev() {
                    content_dfs.push((child, depth.saturating_add(1), true));
                }
                continue;
            }
            if let Some(a11y) = store.try_row::<Accessibility>(cur) {
                let lbl = a11y.label();
                if has_non_ascii_whitespace(lbl) {
                    append_normalized(out, pending_space, lbl, true);
                    continue;
                }
            }
            if let Some(img) = store.try_row::<Image>(cur) {
                let alt = img.alt();
                if has_non_ascii_whitespace(alt) {
                    append_normalized(out, pending_space, alt, true);
                    continue;
                }
            }
            if let Some(tc) = store.try_row::<TextContent>(cur) {
                let txt = tc.text();
                if !txt.is_empty() {
                    append_normalized(out, pending_space, txt, !store.is_inline(cur));
                }
            }
            for &child in store.children(cur).iter().rev() {
                content_dfs.push((child, depth.saturating_add(1), false));
            }
        }
    }
    // Step 2D / HTML-AAM §4.1.1 fallback: `TextInput::placeholder`.
    if out.len() == start_len
        && let Some(ti) = store.try_row::<TextInput>(id)
    {
        let ph = ti.placeholder();
        if has_non_ascii_whitespace(ph) {
            append_normalized(out, pending_space, ph, true);
        }
    }
}

/// Computes the W3C AccName 1.2 accessible name for `id` into `out` using a caller-reused
/// [`SemanticScratch`] (assuming `scratch.begin_query_pass()` was already called for this pass).
pub(crate) fn compute_accessible_name_cached_into<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    scratch: &mut SemanticScratch,
    out: &mut String,
) {
    out.clear();
    if !store.is_live(id) {
        return;
    }
    let mut pending_space = false;

    if let Some(a11y) = store.try_row::<Accessibility>(id) {
        let rel_id = a11y.relations();
        if !rel_id.is_none()
            && let Some(rel) = store.resource::<AriaRelations>(rel_id)
        {
            let labelled_by = rel.labelled_by();
            if has_non_ascii_whitespace(labelled_by) {
                let mut visited_inline = [NodeId::NULL; LABELLED_BY_VISITED_INLINE];
                let mut visited_len = 0usize;
                scratch.visited_spill.clear();
                for token in labelled_by.split_ascii_whitespace() {
                    let Some(target) = scratch.lookup_dom_id(store, token) else {
                        continue;
                    };
                    if !visited_insert(
                        &mut visited_inline,
                        &mut visited_len,
                        &mut scratch.visited_spill,
                        target,
                    ) {
                        continue;
                    }
                    if !out.is_empty() {
                        pending_space = true;
                    }
                    collect_name_without_labelledby(
                        store,
                        oracle,
                        target,
                        true,
                        &mut scratch.content_dfs,
                        out,
                        &mut pending_space,
                    );
                }
                if !out.is_empty() {
                    return;
                }
            }
        }
    }

    collect_name_without_labelledby(
        store,
        oracle,
        id,
        false,
        &mut scratch.content_dfs,
        out,
        &mut pending_space,
    );
}

/// Computes the W3C AccName 1.2 accessible name for `id` into `out` (rebuilding `scratch`'s DOM ID
/// index lazily if `id` uses `aria-labelledby`). Zero heap allocations once `scratch` and `out`
/// have capacity.
pub fn compute_accessible_name_into<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    scratch: &mut SemanticScratch,
    out: &mut String,
) {
    scratch.begin_query_pass();
    compute_accessible_name_cached_into(store, oracle, id, scratch, out);
}
