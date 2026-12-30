//! Canonical single-source role resolution (`ResolvedRole`, `resolve_node_role`,
//! `resolve_semantic_role`) and inline semantic node classification shared between
//! `nativeview-tables::semantics` and `nativeview-accessibility`.

use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_store::NodeStore;

use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, Scroll, TextContent};

use super::{SemanticStyleOracle, StaticSemanticOracle};

const MAX_INLINE_WALK_DEPTH: usize = 512;

/// Returns `true` when an inline descendant `id` carries semantic/interactive meaning (explicit
/// `Accessibility` role/label, or pressable/focusable `Interaction`).
#[inline]
pub fn is_semantic_inline_node(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_inline(id) {
        return false;
    }
    if store
        .try_row::<Accessibility>(id)
        .is_some_and(|a| a.role().is_some() || !a.label().is_empty())
    {
        return true;
    }
    store.try_row::<Interaction>(id).is_some_and(|i| {
        i.listeners().contains(InteractionEvent::Press) || i.focusable() || i.tab_index().is_some()
    })
}

/// Stack-buffered DFS over inline descendants of `id` using `oracle` for display exclusion
/// (zero heap allocations for <= 64 frontier entries, spilling to a `Vec` only for deeper/wider
/// subtrees up to depth 512).
pub fn walk_inline_descendants_with_oracle<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    skip_excluded: bool,
    mut visit: impl FnMut(NodeId) -> bool,
) -> bool {
    const INLINE_STACK_CAP: usize = 64;
    let children = store.children(id);
    if children.is_empty() {
        return false;
    }
    let mut fixed = [(NodeId::NULL, 0usize); INLINE_STACK_CAP];
    let mut fixed_len = 0usize;
    let mut spill: Vec<(NodeId, usize)> = Vec::new();
    let push = |fixed: &mut [(NodeId, usize); INLINE_STACK_CAP],
                fixed_len: &mut usize,
                spill: &mut Vec<(NodeId, usize)>,
                item: (NodeId, usize)| {
        if spill.is_empty() && *fixed_len < INLINE_STACK_CAP {
            fixed[*fixed_len] = item;
            *fixed_len += 1;
        } else {
            spill.push(item);
        }
    };
    for &c in children.iter().rev() {
        push(&mut fixed, &mut fixed_len, &mut spill, (c, 1));
    }
    while let Some((cur, depth)) = if let Some(v) = spill.pop() {
        Some(v)
    } else if fixed_len > 0 {
        fixed_len -= 1;
        Some(fixed[fixed_len])
    } else {
        None
    } {
        if depth > MAX_INLINE_WALK_DEPTH
            || !store.is_live(cur)
            || oracle.is_display_none(store, cur)
        {
            continue;
        }
        if skip_excluded
            && store
                .try_row::<Accessibility>(cur)
                .is_some_and(|a| a.hidden())
        {
            continue;
        }
        if visit(cur) {
            return true;
        }
        for &c in store.children(cur).iter().rev() {
            push(&mut fixed, &mut fixed_len, &mut spill, (c, depth + 1));
        }
    }
    false
}

/// Stack-buffered DFS over inline descendants of `id` using [`StaticSemanticOracle`].
#[inline]
pub fn walk_inline_descendants(
    store: &NodeStore,
    id: NodeId,
    skip_excluded: bool,
    visit: impl FnMut(NodeId) -> bool,
) -> bool {
    walk_inline_descendants_with_oracle(store, &StaticSemanticOracle, id, skip_excluded, visit)
}

/// Returns `true` if paragraph root `id` contains at least one live, visible semantic inline
/// descendant under `oracle` (distinguishing [`NativeRole::Paragraph`] from plain [`AriaRole::Text`]).
pub fn has_semantic_inline_descendant_with_oracle<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    walk_inline_descendants_with_oracle(store, oracle, id, true, |cur| {
        is_semantic_inline_node(store, cur)
    })
}

/// Returns `true` if paragraph root `id` contains at least one live, visible semantic inline
/// descendant (distinguishing [`NativeRole::Paragraph`] from plain [`AriaRole::Text`]).
#[inline]
pub fn has_semantic_inline_descendant(store: &NodeStore, id: NodeId) -> bool {
    has_semantic_inline_descendant_with_oracle(store, &StaticSemanticOracle, id)
}

/// Native platform refinement of a [`ResolvedRole`] beyond its WAI-ARIA role (AccessKit / UIA /
/// NSAccessibility distinguish these; ARIA queries do not).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NativeRole {
    /// No refinement: the ARIA role (or `GenericContainer` when `aria == None`) is the whole story.
    #[default]
    None,
    /// Top-level window container (`NodeId::ROOT`).
    Window,
    /// Rich text paragraph container holding interactive/semantic inline children.
    Paragraph,
}

/// Lossless canonical resolved role of a `NodeStore` node: its WAI-ARIA role (`None` for the root
/// window and generic containers; never [`AriaRole::Presentation`]) plus an optional
/// [`NativeRole`] refinement, both decided once by [`resolve_node_role`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResolvedRole {
    /// Canonical WAI-ARIA role (`None` for root window or generic container).
    pub aria: Option<AriaRole>,
    /// Platform-specific structural role refinement.
    pub native: NativeRole,
}

impl ResolvedRole {
    /// Generic container with no semantic role (`<div>`, non-focusable `role="presentation"`).
    pub const GENERIC: Self = Self {
        aria: None,
        native: NativeRole::None,
    };
    /// Root window.
    pub const WINDOW: Self = Self {
        aria: None,
        native: NativeRole::Window,
    };

    /// Plain WAI-ARIA role without native refinement.
    #[inline]
    pub const fn aria(role: AriaRole) -> Self {
        Self {
            aria: Some(role),
            native: NativeRole::None,
        }
    }

    /// WAI-ARIA role refined by a native platform role.
    #[inline]
    pub const fn refined(role: AriaRole, native: NativeRole) -> Self {
        Self {
            aria: Some(role),
            native,
        }
    }

    /// Returns `true` when W3C AccName 1.2 permits computing an accessible name from descendant
    /// content for `aria` (O(1), avoiding inline-subtree refinement).
    #[inline]
    pub const fn aria_supports_name_from_content(aria: Option<AriaRole>) -> bool {
        matches!(
            aria,
            Some(
                AriaRole::Button
                    | AriaRole::Link
                    | AriaRole::Heading
                    | AriaRole::Checkbox
                    | AriaRole::Switch
                    | AriaRole::Radio
                    | AriaRole::Tab
                    | AriaRole::MenuItem
                    | AriaRole::Option
                    | AriaRole::Cell
                    | AriaRole::ColumnHeader
                    | AriaRole::RowHeader
                    | AriaRole::GridCell
                    | AriaRole::Tooltip
                    | AriaRole::Text
                    | AriaRole::ListItem
                    | AriaRole::TreeItem
                    | AriaRole::Code
                    | AriaRole::CodeBlock
            )
        )
    }

    /// Returns `true` when W3C AccName 1.2 permits computing this role's accessible name from
    /// descendant content.
    #[inline]
    pub const fn supports_name_from_content(self) -> bool {
        Self::aria_supports_name_from_content(self.aria)
    }
}

/// WAI-ARIA 1.2 §5.2.8.1 presentational role conflict check: returns `true` when `id` is
/// focusable (requiring user agents to ignore `role="presentation"` and fall back to its implicit
/// role).
#[inline]
pub fn is_presentational_conflict_focusable(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id) {
        return false;
    }
    if store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.disabled())
    {
        return false;
    }
    store.try_row::<Interaction>(id).is_some_and(|i| {
        let l = i.listeners();
        i.focusable()
            || i.captures_text_keys()
            || i.tab_index().is_some()
            || l.contains(InteractionEvent::Focus)
            || l.contains(InteractionEvent::Blur)
    })
}

/// Canonical single-source role resolution for `id` in `store` using `oracle` for cascaded
/// inline display exclusion.
#[inline]
pub fn resolve_node_role_with_oracle<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> ResolvedRole {
    resolve_role(store, oracle, id, true)
}

/// Canonical single-source role resolution for `id` in `store`.
#[inline]
pub fn resolve_node_role(store: &NodeStore, id: NodeId) -> ResolvedRole {
    resolve_role(store, &StaticSemanticOracle, id, true)
}

/// Resolves the semantic [`AriaRole`] of `id` (`None` for root `Window` and `GenericContainer`).
///
/// Skips the `NativeRole::Paragraph` refinement (an inline-subtree walk) because paragraphs and
/// plain text share [`AriaRole::Text`], keeping role queries O(N).
#[inline]
pub fn resolve_semantic_role(store: &NodeStore, id: NodeId) -> Option<AriaRole> {
    resolve_role(store, &StaticSemanticOracle, id, false).aria
}

fn resolve_role<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    refine_paragraph: bool,
) -> ResolvedRole {
    if let Some(a11y) = store.try_row::<Accessibility>(id)
        && let Some(aria_role) = a11y.role()
    {
        if aria_role == AriaRole::Presentation {
            if !is_presentational_conflict_focusable(store, id) {
                return ResolvedRole::GENERIC;
            }
        } else {
            return ResolvedRole::aria(aria_role);
        }
    }
    if id == NodeId::ROOT {
        return ResolvedRole::WINDOW;
    }
    if store.has::<Scroll>(id) {
        return ResolvedRole::aria(AriaRole::ScrollArea);
    }
    if store.has::<TextContent>(id) {
        if refine_paragraph
            && store.is_inline_context_root(id)
            && has_semantic_inline_descendant_with_oracle(store, oracle, id)
        {
            return ResolvedRole::refined(AriaRole::Text, NativeRole::Paragraph);
        }
        return ResolvedRole::aria(AriaRole::Text);
    }
    if store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(InteractionEvent::Press))
    {
        return ResolvedRole::aria(AriaRole::Button);
    }
    ResolvedRole::GENERIC
}

/// The role that `id` says it has, else the one of its table (`semantic_role`): a picture is an image, a field a text box.
/// Else the one that follows from what is in it and what it hears of.
pub fn effective_semantic_role(store: &NodeStore, id: NodeId) -> Option<AriaRole> {
    match store.try_row::<Accessibility>(id).and_then(|a| a.role()) {
        Some(AriaRole::Presentation) if is_presentational_conflict_focusable(store, id) => {}
        Some(role) => return Some(role),
        None => {}
    }
    let desc = store.get(id).and_then(|node| store.table_desc(node.primary_slot()));
    let own = desc.and_then(|desc| desc.semantic_role).and_then(AriaRole::try_from_word);
    own.or_else(|| resolve_semantic_role(store, id))
}

/// The nearest node around `id` that hides it from screen readers, because everything in there is only part of its name.
///
/// A node that hears of presses and says no role is a button, with all that this means for what is in it. One that only
/// passes them on or stops them says so with [`AriaRole::Presentation`].
pub fn hidden_by(store: &NodeStore, id: NodeId) -> Option<NodeId> {
    let mut at = store.parent(id)?;
    loop {
        if effective_semantic_role(store, at).is_some_and(AriaRole::has_presentational_children) {
            return Some(at);
        }
        at = store.parent(at)?;
    }
}

/// Returns `true` when `id` matches `target` (handling explicit non-focusable
/// [`AriaRole::Presentation`] queries without leaking `Presentation` into `Button`/`Link`).
#[inline]
pub fn node_matches_role(store: &NodeStore, id: NodeId, target: AriaRole) -> bool {
    if target == AriaRole::Presentation {
        store.try_row::<Accessibility>(id).and_then(|a| a.role()) == Some(AriaRole::Presentation)
            && resolve_semantic_role(store, id).is_none()
    } else {
        resolve_semantic_role(store, id) == Some(target)
    }
}
