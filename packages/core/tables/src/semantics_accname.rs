//! Zero-allocation [`SemanticScratch`] and W3C AccName 1.2 accessible-name computation over
//! `&NodeStore`.

use nve_abi::{NodeId, xxh64};
use nve_store::{MAX_TREE_DEPTH, NodeStore, NveTable, TableStorage};

use crate::semantics::{
    SemanticStyleOracle, is_subtree_pruned, is_within_subtree,
    precedes_in_document,
};
use crate::semantics_role::resolve_node_role;
use crate::tables::{
    Accessibility, AriaRelations, DebugId, Image, TextContent, TextInput, is_password_input,
};

const LABELLED_BY_VISITED_INLINE: usize = 16;

/// Capacity-retaining scratch buffers for zero-allocation semantic queries (`visit_by_role`,
/// `aria-labelledby` resolution, and AccName 1.2 computation).
#[derive(Debug, Default)]
pub struct SemanticScratch {
    pub(crate) modal_dfs: Vec<NodeId>,
    /// DFS stack `(node, flags)`: bit 0 = parent visibility hidden, bit 1 = parent disabled.
    pub(crate) tree_dfs: Vec<(NodeId, u8)>,
    /// Name-from-content DFS stack `(node, depth, parent_vis_hidden)`.
    pub(crate) content_dfs: Vec<(NodeId, u16, bool)>,
    /// Second content stack for `aria-labelledby` targets reached from inside a content walk.
    labelledby_dfs: Vec<(NodeId, u16, bool)>,
    /// `(xxh64(dom_id, 0), NodeId)` over the `DebugId` rows, sorted for O(log N) lookup.
    dom_id_index: Vec<(u64, NodeId)>,
    /// Reusable buffer for normalized accessible names.
    pub(crate) name_buf: String,
    /// Spill storage if an `aria-labelledby` token list exceeds 16 unique targets.
    visited_spill: Vec<NodeId>,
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
            labelledby_dfs: Vec::with_capacity(64),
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

    /// Indexes every live `DebugId` row carrying a DOM `id` (O(rows), not O(tree)).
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
                if store.is_live(nid)
                    && let Some(dbg) = store.try_row::<DebugId>(nid)
                    && !dbg.id().is_empty()
                {
                    self.dom_id_index.push((xxh64(dbg.id().as_bytes(), 0), nid));
                }
            }
        }
        // In-place sort (0 heap allocs).
        self.dom_id_index
            .sort_unstable_by_key(|&(hash, nid)| (hash, nid.raw()));
        self.dom_id_indexed = true;
    }

    /// Resolves a DOM `id` token like `getElementById`: the first connected element in document
    /// order whose id equals `token`. Cost: O(log rows) search, then per exact-string hit one
    /// O(depth) connectivity walk; duplicated ids add an O(depth + siblings) tree-order comparison.
    /// Zero heap allocations on warm scratch.
    fn lookup_dom_id(&mut self, store: &NodeStore, token: &str) -> Option<NodeId> {
        if token.is_empty() {
            return None;
        }
        self.ensure_dom_id_index(store);
        let target_hash = xxh64(token.as_bytes(), 0);
        let start = self.dom_id_index.partition_point(|&(h, _)| h < target_hash);
        self.dom_id_index[start..]
            .iter()
            .take_while(|&&(h, _)| h == target_hash)
            .map(|&(_, nid)| nid)
            .filter(|&nid| {
                store
                    .try_row::<DebugId>(nid)
                    .is_some_and(|d| d.id() == token)
                    && is_within_subtree(store, nid, NodeId::ROOT)
            })
            .reduce(|first, nid| {
                if precedes_in_document(store, nid, first) {
                    nid
                } else {
                    first
                }
            })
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

/// Non-blank `aria-labelledby` IDREF list of `id`, if any.
#[inline]
fn labelled_by_of(store: &NodeStore, id: NodeId) -> Option<&str> {
    let rel_id = store.try_row::<Accessibility>(id)?.relations();
    if rel_id.is_none() {
        return None;
    }
    let labelled_by = store.resource::<AriaRelations>(rel_id)?.labelled_by();
    has_non_ascii_whitespace(labelled_by).then_some(labelled_by)
}

/// AccName step 2B: appends the names of every distinct `aria-labelledby` target (each computed
/// in labelledby-traversal mode, so references are never followed twice).
fn append_labelled_by<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    labelled_by: &str,
    scratch: &mut SemanticScratch,
    out: &mut String,
    pending_space: &mut bool,
) {
    let mut visited_inline = [NodeId::NULL; LABELLED_BY_VISITED_INLINE];
    let mut visited_len = 0usize;
    scratch.visited_spill.clear();
    for token in labelled_by.split_ascii_whitespace() {
        let Some(target) = scratch.lookup_dom_id(store, token) else {
            continue;
        };
        if visited_inline[..visited_len].contains(&target)
            || scratch.visited_spill.contains(&target)
        {
            continue;
        }
        if visited_len < LABELLED_BY_VISITED_INLINE {
            visited_inline[visited_len] = target;
            visited_len += 1;
        } else {
            scratch.visited_spill.push(target);
        }
        if !out.is_empty() {
            *pending_space = true;
        }
        collect_name(store, oracle, target, true, scratch, out, pending_space);
    }
}

/// AccName steps 2C–2F for `id` (`aria-label`, `alt`, embedded text-field value, name from
/// content, placeholder). Inside a content walk, descendants with `aria-labelledby` contribute
/// their referenced names (step 2B) unless already in a labelledby traversal.
fn collect_name<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    in_labelledby: bool,
    scratch: &mut SemanticScratch,
    out: &mut String,
    pending_space: &mut bool,
) {
    if append_own_label(store, id, out, pending_space) {
        return;
    }
    let start_len = out.len();
    if in_labelledby || resolve_node_role(store, id).supports_name_from_content() {
        if let Some(tc) = store.try_row::<TextContent>(id) {
            append_normalized(out, pending_space, tc.text(), !store.is_inline(id));
        }
        let mut stack = core::mem::take(if in_labelledby {
            &mut scratch.labelledby_dfs
        } else {
            &mut scratch.content_dfs
        });
        stack.clear();
        for &child in store.children(id).iter().rev() {
            stack.push((child, 1, false));
        }
        while let Some((cur, depth, parent_vis_hidden)) = stack.pop() {
            if usize::from(depth) > MAX_TREE_DEPTH
                || is_subtree_pruned(store, oracle, cur, false)
            {
                continue;
            }
            let cur_vis_hidden = oracle.visibility(store, cur).resolve(parent_vis_hidden);
            if !cur_vis_hidden {
                if !in_labelledby && let Some(labelled_by) = labelled_by_of(store, cur) {
                    append_labelled_by(store, oracle, labelled_by, scratch, out, pending_space);
                    continue;
                }
                if append_own_label(store, cur, out, pending_space)
                    || append_embedded_value(store, cur, out, pending_space)
                {
                    continue;
                }
                if let Some(tc) = store.try_row::<TextContent>(cur) {
                    append_normalized(out, pending_space, tc.text(), !store.is_inline(cur));
                }
            }
            for &child in store.children(cur).iter().rev() {
                stack.push((child, depth.saturating_add(1), cur_vis_hidden));
            }
        }
        if in_labelledby {
            scratch.labelledby_dfs = stack;
        } else {
            scratch.content_dfs = stack;
        }
    }
    // HTML-AAM §4.1.1 fallback: `TextInput::placeholder`.
    if out.len() == start_len
        && let Some(ti) = store.try_row::<TextInput>(id)
        && has_non_ascii_whitespace(ti.placeholder())
    {
        append_normalized(out, pending_space, ti.placeholder(), true);
    }
}

/// Steps 2C/2D: explicit `aria-label`, then host-native `Image::alt`. Returns `true` if used.
#[inline]
fn append_own_label(
    store: &NodeStore,
    id: NodeId,
    out: &mut String,
    pending_space: &mut bool,
) -> bool {
    let label = store
        .try_row::<Accessibility>(id)
        .map(|a| a.label())
        .filter(|l| has_non_ascii_whitespace(l))
        .or_else(|| {
            store
                .try_row::<Image>(id)
                .map(|img| img.alt())
                .filter(|alt| has_non_ascii_whitespace(alt))
        });
    if let Some(label) = label {
        append_normalized(out, pending_space, label, true);
    }
    label.is_some()
}

/// Step 2E: an embedded non-secret text field contributes its current value. Returns `true` for
/// every text field (its subtree never adds content).
#[inline]
fn append_embedded_value(
    store: &NodeStore,
    id: NodeId,
    out: &mut String,
    pending_space: &mut bool,
) -> bool {
    let Some(ti) = store.try_row::<TextInput>(id) else {
        return false;
    };
    if !is_password_input(ti) {
        append_normalized(out, pending_space, ti.value(), true);
    }
    true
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
    if let Some(labelled_by) = labelled_by_of(store, id) {
        append_labelled_by(store, oracle, labelled_by, scratch, out, &mut pending_space);
        if !out.is_empty() {
            return;
        }
    }
    collect_name(store, oracle, id, false, scratch, out, &mut pending_space);
}

/// Computes the W3C AccName 1.2 accessible name for `id` into `out` (rebuilding `scratch`'s DOM ID
/// index lazily if `aria-labelledby` is involved). Zero heap allocations once `scratch` and `out`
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
