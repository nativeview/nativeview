//! Ergonomic WAI-ARIA semantic UI query API (`find_by_role`, `find_all_by_role`, `get_by_role`,
//! `find_by_label`, `find_by_text`, zero-alloc `visit_by_role`) plus structural
//! `find_by_test_id` / `get_by_test_id` / `visit_by_test_id` over
//! `&NodeStore`.

use core::fmt::Write as _;
use core::ops::ControlFlow;

use nve_abi::NodeId;
use nve_store::NodeStore;

pub use crate::semantics_types::{RoleQuery, SemanticQueryError, TextMatch};

use crate::semantics::{
    MAX_SEMANTIC_TREE_DEPTH, ResolvedRole, SemanticScratch, SemanticStyleOracle,
    StaticSemanticOracle, append_normalized, compute_accessible_name_cached_into,
    has_non_ascii_whitespace, is_subtree_pruned, node_matches_role, resolve_effective_disabled,
    resolve_effective_visibility_hidden, resolve_node_role, resolve_semantic_role,
    topmost_open_modal,
};
use crate::tables::{
    Accessibility, AriaRelations, AriaRole, DebugId, Image, TextContent, TextInput,
};

const FLAG_VIS_HIDDEN: u8 = 1 << 0;
const FLAG_DISABLED: u8 = 1 << 1;
const MAX_SUMMARY_NODES: usize = 64;

fn visit_semantic_nodes<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    include_hidden: bool,
    scratch: &mut SemanticScratch,
    mut on_node: impl FnMut(NodeId, bool, &mut SemanticScratch) -> ControlFlow<()>,
) {
    scratch.begin_query_pass();
    let root = if include_hidden {
        NodeId::ROOT
    } else {
        topmost_open_modal(store, oracle, &mut scratch.modal_dfs).unwrap_or(NodeId::ROOT)
    };
    if is_subtree_pruned(store, oracle, root, include_hidden) {
        return;
    }

    let mut initial_flags = 0u8;
    if root != NodeId::ROOT
        && let Some(parent) = store.parent(root)
    {
        if resolve_effective_visibility_hidden(store, oracle, parent) {
            initial_flags |= FLAG_VIS_HIDDEN;
        }
        if resolve_effective_disabled(store, oracle, parent) {
            initial_flags |= FLAG_DISABLED;
        }
    }

    scratch.tree_dfs.clear();
    scratch.tree_dfs.push((root, initial_flags));

    while let Some((cur, parent_flags)) = scratch.tree_dfs.pop() {
        if cur != root && is_subtree_pruned(store, oracle, cur, include_hidden) {
            continue;
        }
        let parent_vis_hidden = (parent_flags & FLAG_VIS_HIDDEN) != 0;
        let parent_disabled = (parent_flags & FLAG_DISABLED) != 0;
        let eff_vis_hidden = oracle.visibility(store, cur).resolve(parent_vis_hidden);
        let eff_disabled = parent_disabled || oracle.is_node_disabled(store, cur);
        let child_flags =
            (u8::from(eff_vis_hidden) * FLAG_VIS_HIDDEN) | (u8::from(eff_disabled) * FLAG_DISABLED);

        for &child in store.children(cur).iter().rev() {
            scratch.tree_dfs.push((child, child_flags));
        }
        if eff_vis_hidden && !include_hidden {
            continue;
        }
        if on_node(cur, eff_disabled, scratch).is_break() {
            break;
        }
    }
}

#[inline]
fn matches_role_attributes(
    store: &NodeStore,
    id: NodeId,
    eff_disabled: bool,
    query: &RoleQuery<'_>,
) -> bool {
    if let Some(expected_disabled) = query.disabled
        && eff_disabled != expected_disabled
    {
        return false;
    }
    if query.level.is_none()
        && query.checked.is_none()
        && query.pressed.is_none()
        && query.selected.is_none()
        && query.expanded.is_none()
    {
        return true;
    }
    let a11y = store.try_row::<Accessibility>(id);
    if let Some(level) = query.level
        && a11y.and_then(|a| a.level()) != Some(level)
    {
        return false;
    }
    if let Some(checked) = query.checked
        && a11y.and_then(|a| a.checked()) != Some(checked)
    {
        return false;
    }
    if let Some(pressed) = query.pressed
        && a11y.and_then(|a| a.pressed()) != Some(pressed)
    {
        return false;
    }
    if let Some(selected) = query.selected
        && a11y.and_then(|a| a.selected()) != Some(selected)
    {
        return false;
    }
    if let Some(expanded) = query.expanded
        && a11y.and_then(|a| a.expanded()) != Some(expanded)
    {
        return false;
    }
    true
}

fn visit_by_role_with_oracle<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    query: RoleQuery<'_>,
    scratch: &mut SemanticScratch,
    mut on_match: impl FnMut(NodeId) -> ControlFlow<()>,
) {
    let needs_name = query.name != TextMatch::Any;
    visit_semantic_nodes(
        store,
        oracle,
        query.include_hidden,
        scratch,
        |cur, eff_disabled, scratch| {
            if !node_matches_role(store, cur, query.role) {
                return ControlFlow::Continue(());
            }
            if !matches_role_attributes(store, cur, eff_disabled, &query) {
                return ControlFlow::Continue(());
            }
            if needs_name {
                let mut name_buf = core::mem::take(&mut scratch.name_buf);
                compute_accessible_name_cached_into(store, oracle, cur, scratch, &mut name_buf);
                let matched = query.name.matches(&name_buf);
                scratch.name_buf = name_buf;
                if !matched {
                    return ControlFlow::Continue(());
                }
            }
            on_match(cur)
        },
    );
}

fn is_label_query_candidate(store: &NodeStore, id: NodeId) -> bool {
    if let Some(role) = resolve_semantic_role(store, id)
        && matches!(
            role,
            AriaRole::TextBox
                | AriaRole::SearchBox
                | AriaRole::Checkbox
                | AriaRole::Switch
                | AriaRole::Radio
                | AriaRole::Slider
                | AriaRole::ComboBox
                | AriaRole::ListBox
                | AriaRole::Button
                | AriaRole::Link
        )
    {
        return true;
    }
    if let Some(a11y) = store.try_row::<Accessibility>(id) {
        if has_non_ascii_whitespace(a11y.label()) {
            return true;
        }
        let rel_id = a11y.relations();
        if !rel_id.is_none()
            && store
                .resource::<AriaRelations>(rel_id)
                .is_some_and(|r| has_non_ascii_whitespace(r.labelled_by()))
        {
            return true;
        }
    }
    if store
        .try_row::<Image>(id)
        .is_some_and(|img| has_non_ascii_whitespace(img.alt()))
    {
        return true;
    }
    store
        .try_row::<TextInput>(id)
        .is_some_and(|ti| has_non_ascii_whitespace(ti.placeholder()))
}

fn collect_direct_or_paragraph_text<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    scratch: &mut SemanticScratch,
    out: &mut String,
) {
    out.clear();
    let mut pending_space = false;
    if let Some(tc) = store.try_row::<TextContent>(id) {
        let txt = tc.text();
        if !txt.is_empty() {
            append_normalized(out, &mut pending_space, txt, !store.is_inline(id));
        }
    }
    if !store.is_inline_context_root(id) || store.children(id).is_empty() {
        return;
    }
    scratch.content_dfs.clear();
    for &child in store.children(id).iter().rev() {
        scratch.content_dfs.push((child, 1, false));
    }
    while let Some((cur, depth, parent_vis_hidden)) = scratch.content_dfs.pop() {
        if usize::from(depth) > MAX_SEMANTIC_TREE_DEPTH
            || is_subtree_pruned(store, oracle, cur, false)
        {
            continue;
        }
        let cur_vis_hidden = oracle.visibility(store, cur).resolve(parent_vis_hidden);
        if !cur_vis_hidden && let Some(tc) = store.try_row::<TextContent>(cur) {
            let txt = tc.text();
            if !txt.is_empty() {
                append_normalized(out, &mut pending_space, txt, !store.is_inline(cur));
            }
        }
        for &child in store.children(cur).iter().rev() {
            scratch
                .content_dfs
                .push((child, depth.saturating_add(1), cur_vis_hidden));
        }
    }
}

/// Borrowed semantic query facade over `&NodeStore` parameterized by [`SemanticStyleOracle`].
///
/// The single query API: `HeadlessBackend::semantic_tree` (live `StateRules` oracle) and
/// `DioxusSurface::semantic_tree` (static table reads) both hand out this type.
#[derive(Clone, Copy)]
pub struct SemanticTree<'a, O: SemanticStyleOracle = StaticSemanticOracle> {
    store: &'a NodeStore,
    oracle: O,
}

impl<'a> SemanticTree<'a, StaticSemanticOracle> {
    #[inline]
    pub const fn new(store: &'a NodeStore) -> Self {
        Self {
            store,
            oracle: StaticSemanticOracle,
        }
    }
}

impl<'a, O: SemanticStyleOracle> SemanticTree<'a, O> {
    #[inline]
    pub const fn with_oracle(store: &'a NodeStore, oracle: O) -> Self {
        Self { store, oracle }
    }

    #[inline]
    pub fn store(&self) -> &'a NodeStore {
        self.store
    }

    /// Zero-allocation role visitor: steady-state calls with a warm [`SemanticScratch`] perform
    /// **0 heap allocations**, even when nodes use `aria-labelledby`.
    #[inline]
    pub fn visit_by_role(
        &self,
        query: RoleQuery<'_>,
        scratch: &mut SemanticScratch,
        on_match: impl FnMut(NodeId) -> ControlFlow<()>,
    ) {
        visit_by_role_with_oracle(self.store, &self.oracle, query, scratch, on_match);
    }

    pub fn find_by_role<'q>(
        &self,
        role: AriaRole,
        label: impl Into<TextMatch<'q>>,
    ) -> Option<NodeId> {
        let mut scratch = SemanticScratch::new();
        let mut found = None;
        self.visit_by_role(RoleQuery::new(role).name(label), &mut scratch, |id| {
            found = Some(id);
            ControlFlow::Break(())
        });
        found
    }

    pub fn find_all_by_role(&self, query: RoleQuery<'_>) -> Vec<NodeId> {
        let mut scratch = SemanticScratch::new();
        let mut out = Vec::new();
        self.visit_by_role(query, &mut scratch, |id| {
            out.push(id);
            ControlFlow::Continue(())
        });
        out
    }

    pub fn get_by_role<'q>(
        &self,
        role: AriaRole,
        label: impl Into<TextMatch<'q>>,
    ) -> Result<NodeId, SemanticQueryError> {
        self.get_by_role_query(RoleQuery::new(role).name(label))
    }

    pub fn get_by_role_query(&self, query: RoleQuery<'_>) -> Result<NodeId, SemanticQueryError> {
        let matches = self.find_all_by_role(query);
        match matches.len() {
            1 => Ok(matches[0]),
            0 => Err(SemanticQueryError::NotFound {
                query: query.to_string(),
                tree_summary: self.format_tree_summary(),
            }),
            _ => Err(SemanticQueryError::MultipleMatches {
                query: query.to_string(),
                matches,
                tree_summary: self.format_tree_summary(),
            }),
        }
    }

    pub fn find_by_label<'q>(&self, label: impl Into<TextMatch<'q>>) -> Option<NodeId> {
        let matcher = label.into();
        let mut scratch = SemanticScratch::new();
        let mut found = None;
        visit_semantic_nodes(
            self.store,
            &self.oracle,
            false,
            &mut scratch,
            |cur, _, scratch| {
                if !is_label_query_candidate(self.store, cur) {
                    return ControlFlow::Continue(());
                }
                let mut name_buf = core::mem::take(&mut scratch.name_buf);
                compute_accessible_name_cached_into(
                    self.store,
                    &self.oracle,
                    cur,
                    scratch,
                    &mut name_buf,
                );
                let matched = !name_buf.is_empty() && matcher.matches(&name_buf);
                scratch.name_buf = name_buf;
                if matched {
                    found = Some(cur);
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );
        found
    }

    /// Structural `data-testid` lookup: the first live node in document order whose
    /// `DebugId::test_id` equals `test_id`, regardless of `aria-hidden`, visibility, or modal
    /// inertness (like Testing Library's `getByTestId`).
    pub fn find_by_test_id(&self, test_id: &str) -> Option<NodeId> {
        let mut found = None;
        visit_by_test_id(self.store, test_id, &mut Vec::new(), |id| {
            found = Some(id);
            ControlFlow::Break(())
        });
        found
    }

    /// First node in document order whose non-empty `DebugId::test_id` satisfies `is_match`
    /// (structural, like [`Self::find_by_test_id`]).
    pub fn find_by_test_id_where(&self, is_match: impl FnMut(&str) -> bool) -> Option<NodeId> {
        let mut found = None;
        visit_test_ids_where(self.store, is_match, &mut Vec::new(), |id| {
            found = Some(id);
            ControlFlow::Break(())
        });
        found
    }

    /// Strict structural single-match `data-testid` lookup with a diagnostic error on 0 or >1 hits.
    pub fn get_by_test_id(&self, test_id: &str) -> Result<NodeId, SemanticQueryError> {
        let mut matches = Vec::new();
        visit_by_test_id(self.store, test_id, &mut Vec::new(), |id| {
            matches.push(id);
            ControlFlow::Continue(())
        });
        match matches.len() {
            1 => Ok(matches[0]),
            0 => Err(SemanticQueryError::NotFound {
                query: format!("test_id={test_id:?}"),
                tree_summary: self.format_tree_summary(),
            }),
            _ => Err(SemanticQueryError::MultipleMatches {
                query: format!("test_id={test_id:?}"),
                matches,
                tree_summary: self.format_tree_summary(),
            }),
        }
    }

    pub fn find_by_text<'q>(&self, text: impl Into<TextMatch<'q>>) -> Option<NodeId> {
        let matcher = text.into();
        let mut scratch = SemanticScratch::new();
        let mut found = None;
        visit_semantic_nodes(
            self.store,
            &self.oracle,
            false,
            &mut scratch,
            |cur, _, scratch| {
                if !self.store.has::<TextContent>(cur) && !self.store.is_inline_context_root(cur) {
                    return ControlFlow::Continue(());
                }
                let mut buf = core::mem::take(&mut scratch.name_buf);
                collect_direct_or_paragraph_text(self.store, &self.oracle, cur, scratch, &mut buf);
                let matched = !buf.is_empty() && matcher.matches(&buf);
                scratch.name_buf = buf;
                if matched {
                    found = Some(cur);
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );
        found
    }

    pub fn accessible_name(&self, id: NodeId) -> String {
        let mut scratch = SemanticScratch::new();
        let mut out = String::new();
        scratch.begin_query_pass();
        compute_accessible_name_cached_into(self.store, &self.oracle, id, &mut scratch, &mut out);
        out
    }

    #[inline]
    pub fn semantic_role(&self, id: NodeId) -> Option<AriaRole> {
        resolve_semantic_role(self.store, id)
    }

    #[inline]
    pub fn resolved_role(&self, id: NodeId) -> ResolvedRole {
        resolve_node_role(self.store, id)
    }

    pub fn format_tree_summary(&self) -> String {
        let mut scratch = SemanticScratch::new();
        let mut out = String::new();
        let mut count = 0usize;
        visit_semantic_nodes(
            self.store,
            &self.oracle,
            false,
            &mut scratch,
            |cur, _, scratch| {
                let Some(role) = resolve_node_role(self.store, cur).aria else {
                    return ControlFlow::Continue(());
                };
                if count >= MAX_SUMMARY_NODES {
                    let _ = writeln!(
                        out,
                        "  ... (truncated after {MAX_SUMMARY_NODES} semantic nodes)"
                    );
                    return ControlFlow::Break(());
                }
                let mut name_buf = core::mem::take(&mut scratch.name_buf);
                compute_accessible_name_cached_into(
                    self.store,
                    &self.oracle,
                    cur,
                    scratch,
                    &mut name_buf,
                );
                let _ = write!(out, "  {} (Node#{})", role.as_aria_str(), cur.raw());
                if !name_buf.is_empty() {
                    let _ = write!(out, ": name={:?}", name_buf.as_str());
                }
                if let Some(dbg) = self.store.try_row::<DebugId>(cur)
                    && !dbg.test_id().is_empty()
                {
                    let _ = write!(out, " [test_id={:?}]", dbg.test_id());
                }
                out.push('\n');
                scratch.name_buf = name_buf;
                count += 1;
                ControlFlow::Continue(())
            },
        );
        if out.is_empty() {
            out.push_str("  (no visible semantic nodes)\n");
        }
        out
    }
}

/// Visits every live node connected to the root whose `DebugId::test_id` equals `test_id`, in
/// document pre-order, until `on_match` breaks. Purely structural (no accessibility exclusion);
/// zero heap allocations once `stack` has capacity.
pub fn visit_by_test_id(
    store: &NodeStore,
    test_id: &str,
    stack: &mut Vec<NodeId>,
    on_match: impl FnMut(NodeId) -> ControlFlow<()>,
) {
    if !test_id.is_empty() {
        visit_test_ids_where(store, |tid| tid == test_id, stack, on_match);
    }
}

/// [`visit_by_test_id`] for an arbitrary predicate over non-empty `DebugId::test_id`s (prefix
/// families such as `nav-item-*`).
pub fn visit_test_ids_where(
    store: &NodeStore,
    mut is_match: impl FnMut(&str) -> bool,
    stack: &mut Vec<NodeId>,
    mut on_match: impl FnMut(NodeId) -> ControlFlow<()>,
) {
    stack.clear();
    stack.push(NodeId::ROOT);
    while let Some(cur) = stack.pop() {
        if !store.is_live(cur) {
            continue;
        }
        if store
            .try_row::<DebugId>(cur)
            .is_some_and(|dbg| !dbg.test_id().is_empty() && is_match(dbg.test_id()))
            && on_match(cur).is_break()
        {
            return;
        }
        for &child in store.children(cur).iter().rev() {
            stack.push(child);
        }
    }
}
