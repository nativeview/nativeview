//! Conservative commit-isolation checks for [`super::WebProjection`].
//!
//! Skips `getBoundingClientRect()` / `element.animate()` measurement passes when a `ChangeSet`
//! cannot move any tracked projection node (for example, virtual-list scrolling confined to a
//! fixed-size `Scroll` container plus downstream leaf `TextContent` badges).

use nativeview_abi::{FlexDirection, FlexJustify};
use nativeview_motion::{Motion, ProjectionEngine};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    FlexWrap, GridItem, GridLayout, Layout, Position, Responsive, Scroll, ScrollAxes, TextContent,
    Transform, Typography,
};

fn is_fixed_scroll_boundary(store: &NodeStore, id: NodeId) -> bool {
    let Some(scroll) = store.try_row::<Scroll>(id) else {
        return false;
    };
    if scroll.axes() == ScrollAxes::None {
        return false;
    }
    let Some(layout) = store.try_row::<Layout>(id) else {
        return false;
    };
    !layout.width().is_auto() && !layout.height().is_auto()
}

fn is_layout_dirty_node(changes: &ChangeSet, id: NodeId) -> bool {
    let in_table = |slot| {
        changes
            .table(slot)
            .is_some_and(|t| t.nodes.contains(&id) || t.detached.contains(&id))
    };
    in_table(Layout::slot())
        || in_table(GridLayout::slot())
        || in_table(GridItem::slot())
        || in_table(Typography::slot())
        || in_table(TextContent::slot())
        || in_table(Transform::slot())
        || in_table(Responsive::slot())
}

fn contains_any_tracked(store: &NodeStore, ancestor: NodeId, tracked: &[NodeId]) -> bool {
    tracked.iter().any(|&t| {
        let mut p = Some(t);
        while let Some(n) = p {
            if n == ancestor {
                return true;
            }
            p = store.parent(n);
        }
        false
    })
}

/// Returns `true` when `dirty` sits in a disjoint subtree that cannot shift any node in `tracked`:
/// either `t` is inside a `Position::Fixed` subtree not containing `dirty`, or their lowest common
/// ancestor is a `FlexDirection::Column` / `FlexJustify::FlexStart` / `FlexWrap::NoWrap` container
/// where `t`'s branch precedes `dirty`'s branch and `t`'s branch is height-pinned (`flex_shrink == 0`,
/// `Sticky`/`Fixed`, or non-auto height).
fn is_disjoint_after_tracked(store: &NodeStore, dirty: NodeId, tracked: &[NodeId]) -> bool {
    let mut dirty_chain: Vec<NodeId> = Vec::with_capacity(16);
    let mut cur = Some(dirty);
    while let Some(n) = cur {
        dirty_chain.push(n);
        cur = store.parent(n);
    }
    'outer: for &t in tracked {
        let mut t_prev: Option<NodeId> = None;
        let mut t_cur = Some(t);
        while let Some(anc) = t_cur {
            if let Some(l) = store.try_row::<Layout>(anc)
                && l.position() == Position::Fixed
                && !dirty_chain.contains(&anc)
            {
                continue 'outer;
            }
            if let Some(pos) = dirty_chain.iter().position(|&d| d == anc) {
                if pos == 0 {
                    return false;
                }
                let Some(ct) = t_prev else {
                    return false;
                };
                let cd = dirty_chain[pos - 1];
                if ct == cd || store.has::<GridLayout>(anc) {
                    return false;
                }
                let (dir, just, wrap) = store.try_row::<Layout>(anc).map_or(
                    (FlexDirection::Column, FlexJustify::FlexStart, FlexWrap::NoWrap),
                    |l| (l.flex_direction(), l.justify_content(), l.flex_wrap()),
                );
                if dir != FlexDirection::Column
                    || just != FlexJustify::FlexStart
                    || wrap != FlexWrap::NoWrap
                {
                    return false;
                }
                let kids = store.children(anc);
                let idx_t = kids.iter().position(|&k| k == ct);
                let idx_d = kids.iter().position(|&k| k == cd);
                let ct_pinned = store.try_row::<Layout>(ct).is_some_and(|l| {
                    l.flex_shrink() == 0.0
                        || matches!(l.position(), Position::Sticky | Position::Fixed)
                        || !l.height().is_auto()
                });
                if !ct_pinned || idx_t.zip(idx_d).is_none_or(|(it, id)| it >= id) {
                    return false;
                }
                continue 'outer;
            }
            t_prev = Some(anc);
            t_cur = store.parent(anc);
        }
        return false;
    }
    true
}

/// Returns `true` when `changes` cannot affect any node tracked by `engine`.
pub(super) fn commit_can_skip(
    store: &NodeStore,
    changes: &ChangeSet,
    engine: &ProjectionEngine,
    has_pending_commands: bool,
) -> bool {
    if changes.table(Motion::slot()).is_some()
        || changes.created.iter().any(|&id| store.has::<Motion>(id))
    {
        return false;
    }
    if engine.tracked_len() == 0 {
        return !has_pending_commands && !engine.needs_tick();
    }
    if engine.needs_tick()
        || engine.needs_layout()
        || has_pending_commands
        || changes.tokens_changed
    {
        return false;
    }
    let mut tracked: Vec<NodeId> = Vec::with_capacity(engine.tracked_len());
    engine.for_each_tracked(|id| tracked.push(id));
    if changes.removed.iter().any(|id| tracked.contains(id)) {
        return false;
    }
    let mut isolated_cache: Vec<(NodeId, bool)> = Vec::new();
    let mut is_isolated = |start: NodeId| -> bool {
        let mut cur = store.parent(start);
        while let Some(anc) = cur {
            if let Some(&(_, ok)) = isolated_cache.iter().find(|&&(k, _)| k == anc) {
                return ok;
            }
            if is_fixed_scroll_boundary(store, anc) && !is_layout_dirty_node(changes, anc) {
                let ok = !contains_any_tracked(store, anc, &tracked);
                isolated_cache.push((anc, ok));
                if ok {
                    return true;
                }
            }
            cur = store.parent(anc);
        }
        false
    };
    let mut saw_isolated = false;
    for &id in &changes.created {
        if !is_isolated(id) {
            return false;
        }
        saw_isolated = true;
    }
    for &id in &changes.children {
        if !(is_fixed_scroll_boundary(store, id)
            && !is_layout_dirty_node(changes, id)
            && !contains_any_tracked(store, id, &tracked))
            && !is_isolated(id)
        {
            return false;
        }
        saw_isolated = true;
    }
    for slot in [
        Layout::slot(),
        GridLayout::slot(),
        GridItem::slot(),
        Typography::slot(),
        TextContent::slot(),
        Transform::slot(),
        Responsive::slot(),
    ] {
        if let Some(tc) = changes.table(slot) {
            let text_only = slot == TextContent::slot();
            for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                if !is_isolated(id) && !(text_only && is_disjoint_after_tracked(store, id, &tracked))
                {
                    return false;
                }
                saw_isolated = true;
            }
        }
    }
    saw_isolated
}
