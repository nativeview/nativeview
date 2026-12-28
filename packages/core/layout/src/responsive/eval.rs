//! Zero-allocation state, group, peer, `data-*`, bounded `:has()`, and structural predicate
//! evaluation shared by [`super::visit_node_style_rules`] and [`crate::scene::StyleCascade`].

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::{InteractionState, node_selectors_of};
use nativeview_tables::rules::{AttrMatchView, HasChildPredicateView, TargetStateMatchView};
use nativeview_tables::tables::{
    Accessibility, AriaHasPopup, AriaTriState, Display, Interaction,
};

/// Maximum descendant depth inspected by bounded `:has()` predicates (matches CSS shallow
/// interactive `:has()` patterns while guaranteeing O(1) bounded work per evaluation).
pub(crate) const MAX_HAS_DEPTH: usize = 2;

/// Reads all semantic UI states from `Accessibility` (including `pressed`, `busy`, `required`,
/// `current`, `has_popup`, `checked`, `indeterminate`, `selected`, `expanded`, `invalid`,
/// `read_only`) and `Interaction::disabled` for `id`.
#[inline]
pub(crate) fn semantic_state_of(store: &NodeStore, id: NodeId) -> InteractionState {
    let mut s = InteractionState::NONE;
    if let Some(a11y) = store.try_row::<Accessibility>(id) {
        match a11y.checked() {
            Some(AriaTriState::True) => s |= InteractionState::CHECKED,
            Some(AriaTriState::Mixed) => s |= InteractionState::INDETERMINATE,
            _ => {}
        }
        if a11y.selected() == Some(AriaTriState::True) {
            s |= InteractionState::SELECTED;
        }
        if a11y.expanded() == Some(AriaTriState::True) {
            s |= InteractionState::OPEN;
        }
        if a11y.pressed() == Some(AriaTriState::True) {
            s |= InteractionState::PRESSED;
        }
        if a11y.invalid() {
            s |= InteractionState::INVALID;
        }
        if a11y.read_only() {
            s |= InteractionState::READ_ONLY;
        }
        if a11y.required() {
            s |= InteractionState::REQUIRED;
        }
        if a11y.busy() {
            s |= InteractionState::BUSY;
        }
        if a11y.current().is_some() {
            s |= InteractionState::CURRENT;
        }
        if a11y.has_popup().is_some_and(|p| p != AriaHasPopup::None) {
            s |= InteractionState::HAS_POPUP;
        }
    }
    if store.try_row::<Interaction>(id).is_some_and(|i| i.disabled()) {
        s |= InteractionState::DISABLED;
    }
    s
}

/// Resolves live tracker + semantic `Accessibility` + `Interaction::disabled` state on `id`,
/// skipping `Accessibility` reads when `needed` does not reference semantic or disabled bits.
/// Suppresses `:hover` and `:active` whenever `id` or an ancestor is disabled in the store so
/// disabled controls never paint hover/active backgrounds.
#[inline]
pub(crate) fn resolve_node_state(
    store: &NodeStore,
    id: NodeId,
    interaction: Option<&InteractionTracker>,
    needed: InteractionState,
) -> InteractionState {
    let mut state = interaction.map_or(InteractionState::NONE, |t| t.state(id));
    if needed.has_semantic() || needed.contains(InteractionState::DISABLED) {
        state |= semantic_state_of(store, id);
    }
    if state.intersects(InteractionState::HOVER | InteractionState::ACTIVE)
        && (state.contains(InteractionState::DISABLED)
            || nativeview_engine::is_subtree_disabled(store, id))
    {
        state = state.difference(InteractionState::HOVER | InteractionState::ACTIVE);
    }
    state
}

/// Resolves live + semantic + nearest unnamed-`.group` ancestor `GROUP_*` [`InteractionState`]
/// for `id`, touching `Accessibility` and parent chains only when `needed` references those bits
/// (zero allocations).
#[inline]
pub(crate) fn resolve_effective_state(
    store: &NodeStore,
    id: NodeId,
    interaction: Option<&InteractionTracker>,
    needed: InteractionState,
) -> InteractionState {
    let mut state = resolve_node_state(store, id, interaction, needed);
    if needed.has_group() {
        let mut cur = store.parent(id).filter(|&p| p != id);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(anc) = cur else {
                break;
            };
            if store
                .try_row::<Interaction>(anc)
                .is_some_and(|i| i.is_group())
            {
                let g_state = resolve_node_state(
                    store,
                    anc,
                    interaction,
                    InteractionState::OPEN | InteractionState::DISABLED,
                );
                state |= InteractionState::from_group_ancestor(g_state);
                break;
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
    }
    state
}

/// Returns `true` when `id` acts as either an unnamed `.group` or named `group/<name>`.
#[inline]
pub(crate) fn is_node_group(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Interaction>(id).is_some_and(|i| i.is_group())
        || node_selectors_of(store, id).is_some_and(|s| s.group_name_key().is_some())
}

/// Returns `true` when `id` acts as either an unnamed `.peer` or named `peer/<name>`.
#[inline]
pub(crate) fn is_node_peer(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Interaction>(id).is_some_and(|i| i.is_peer())
        || node_selectors_of(store, id).is_some_and(|s| s.peer_name_key().is_some())
}

/// Matches an ancestor `group` or `group/<name>` predicate (zero allocations).
#[inline]
pub(crate) fn matches_group_target(
    store: &NodeStore,
    id: NodeId,
    interaction: Option<&InteractionTracker>,
    target: TargetStateMatchView<'_>,
) -> bool {
    let named = target.name_key.0 != 0;
    let mut cur = store.parent(id).filter(|&p| p != id);
    for _ in 0..crate::MAX_TREE_DEPTH {
        let Some(anc) = cur else {
            break;
        };
        let is_match = if named {
            node_selectors_of(store, anc)
                .is_some_and(|s| s.group_name_key() == Some(target.name_key))
        } else {
            store.try_row::<Interaction>(anc).is_some_and(|i| i.is_group())
        };
        if is_match {
            let st = resolve_node_state(store, anc, interaction, target.state);
            return target.state.matches(st);
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    false
}

/// Matches any preceding sibling acting as `peer` or `peer/<name>` (`~` general sibling semantics,
/// zero allocations).
#[inline]
pub(crate) fn matches_peer_target(
    store: &NodeStore,
    id: NodeId,
    interaction: Option<&InteractionTracker>,
    target: TargetStateMatchView<'_>,
) -> bool {
    let Some(parent) = store.parent(id).filter(|&p| p != id) else {
        return false;
    };
    let named = target.name_key.0 != 0;
    for &sib in store.children(parent) {
        if sib == id {
            break;
        }
        if !store.is_live(sib) {
            continue;
        }
        let is_match = if named {
            node_selectors_of(store, sib)
                .is_some_and(|s| s.peer_name_key() == Some(target.name_key))
        } else {
            store.try_row::<Interaction>(sib).is_some_and(|i| i.is_peer())
        };
        if is_match {
            let st = resolve_node_state(store, sib, interaction, target.state);
            if target.state.matches(st) {
                return true;
            }
        }
    }
    false
}

#[inline]
fn node_matches_attr(store: &NodeStore, id: NodeId, attr: AttrMatchView<'_>) -> bool {
    node_selectors_of(store, id)
        .is_some_and(|sel| sel.matches_attr(attr.key_hash, attr.value.map(|(vh, _)| vh)))
}

/// Matches bounded `:has(...)` over direct children (`depth = 1`) or descendants up to
/// [`MAX_HAS_DEPTH`] (`depth <= 2`) with zero heap allocations and no silent node cap.
#[inline]
pub(crate) fn matches_has_child(
    store: &NodeStore,
    id: NodeId,
    interaction: Option<&InteractionTracker>,
    hc: HasChildPredicateView<'_>,
) -> bool {
    let matches_one = |nid: NodeId| -> bool {
        if !hc.state.is_empty() {
            let st = resolve_node_state(store, nid, interaction, hc.state);
            if !hc.state.matches(st) {
                return false;
            }
        }
        if let Some(attr) = hc.attr
            && !node_matches_attr(store, nid, attr)
        {
            return false;
        }
        true
    };

    if hc.direct_only {
        return store
            .children(id)
            .iter()
            .copied()
            .any(|c| store.is_live(c) && matches_one(c));
    }

    // Bounded to `MAX_HAS_DEPTH == 2` (direct children + grandchildren), matching invalidation.
    const _: () = assert!(MAX_HAS_DEPTH == 2);
    for &c in store.children(id) {
        if !store.is_live(c) {
            continue;
        }
        if matches_one(c) {
            return true;
        }
        for &gc in store.children(c) {
            if store.is_live(gc) && matches_one(gc) {
                return true;
            }
        }
    }
    false
}

/// Matches `NOT_FIRST_CHILD` (`divide-x` / `divide-y`): `true` when at least one earlier live,
/// effectively visible (not `Display::None`, not `show_on`-hidden, not closed `Overlay`, not
/// hidden input) sibling precedes `id` under its parent.
pub(crate) fn matches_not_first_child(
    store: &NodeStore,
    id: NodeId,
    media: Option<&nativeview_tables::media::MediaEnv>,
    container_scope: super::scope::ContainerScope,
    container_records: Option<&super::scope::GenSlots<super::scope::ContainerRecord>>,
    interaction: Option<&InteractionTracker>,
) -> bool {
    let Some(parent) = store.parent(id).filter(|&p| p != id) else {
        return false;
    };
    for &sib in store.children(parent) {
        if sib == id {
            return false;
        }
        if !store.is_live(sib) {
            continue;
        }
        if media.is_some_and(|env| super::is_node_show_on_hidden(store, sib, env)) {
            continue;
        }
        let mut eff = crate::scene::EffectiveBox::base(store, sib);
        if eff.forced_hidden {
            continue;
        }
        if nativeview_tables::interaction::style_rules_of(store, sib)
            .is_some_and(|r| r.has_any(nativeview_tables::rules::RuleSummaryMask::AFFECTS_BOX))
        {
            super::visit_node_style_rules_inner(
                store,
                sib,
                media,
                container_scope,
                container_records,
                interaction,
                nativeview_tables::rules::RuleSummaryMask::AFFECTS_BOX,
                false,
                super::RuleVisitScope::OwnOnly,
                |tier, pv| eff.apply(store, sib, tier, pv),
            );
        }
        if eff.display != Display::None {
            return true;
        }
    }
    false
}
