//! CSS Transforms Level 1 §2 containing-block helpers for [`super::TaffyStoreLayout`].
//!
//! A box-generating node with a non-identity `Transform` row establishes a containing block for
//! both `position: absolute` and `position: fixed` descendants.

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore, Word};
use nativeview_tables::tables::{
    Responsive, Transform as TransformTable, TransformRef,
};
use nativeview_tables::transform::Transform2D;

use crate::DisplayEnv;
use crate::scene::{NoResponsivePatches, ResponsivePatches, StyleCascade};

#[inline]
fn transform_ref_non_identity(t: TransformRef<'_>) -> bool {
    !Transform2D {
        translate_x: t.translate_x(),
        translate_y: t.translate_y(),
        scale_x: t.scale_x(),
        scale_y: t.scale_y(),
        rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(),
        origin_y: t.origin_y(),
    }
    .is_identity()
}

/// Returns `true` when raw `Transform` word slice `tf_words` is non-identity.
#[inline]
pub(super) fn transform_words_non_identity(store: &NodeStore, tf_words: &[Word; 7]) -> bool {
    transform_ref_non_identity(store.row_from_words::<TransformTable>(tf_words))
}

/// Returns `true` when `id` carries a non-identity `Transform` row in `store`.
///
/// Tracks raw `Transform` state independent of `Display::None` / `Display::Contents` so
/// `TaffyStoreLayout::was_transformed` never goes stale across `display: none <-> flex/block`
/// toggles (box-generation gating happens in `StyleView::is_containing_block`).
#[inline]
pub(super) fn has_store_transform(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<TransformTable>(id)
        .is_some_and(transform_ref_non_identity)
}

/// Returns `true` when `id`'s resolved `Transform` (merged word-by-word across base -> `@media`
/// -> `@container` -> active `StateRules`) is non-identity.
#[inline]
pub(super) fn has_effective_transform(
    store: &NodeStore,
    id: NodeId,
    responsive: &impl ResponsivePatches,
    interaction: Option<&InteractionTracker>,
) -> bool {
    let mut words = [0u32; 7];
    let mut patched = false;
    if store.has::<Responsive>(id) {
        responsive.visit_responsive_patches(store, id, &mut |_, pv| {
            if pv.has_table::<TransformTable>() {
                if !patched {
                    store.copy_row_words::<TransformTable>(id, &mut words);
                    patched = true;
                }
                pv.apply_table::<TransformTable>(&mut words);
            }
        });
    }
    let resp_tf = if patched {
        transform_words_non_identity(store, &words)
    } else {
        has_store_transform(store, id)
    };
    if interaction.is_none() {
        return resp_tf;
    }
    StyleCascade {
        responsive: &NoResponsivePatches,
        interaction,
        inert: None,
    }
    .resolve_state_transform_words(store, id, patched.then_some(&words), resp_tf)
}

/// Returns `true` iff any live effectively visible descendant of `id` is out-of-flow
/// (`position: absolute | fixed` under resolved `@media`/`@container`/state rules). Fast O(1)
/// exit on leaves so 120 Hz transform animations on leaf cards never dirty Taffy layout.
pub(super) fn subtree_has_out_of_flow(
    store: &NodeStore,
    id: NodeId,
    env: &DisplayEnv<'_>,
) -> bool {
    let kids = store.children(id);
    if kids.is_empty() {
        return false;
    }
    let mut stack = [NodeId::NULL; 64];
    let mut overflow: Vec<NodeId> = Vec::new();
    let mut len = 0usize;
    let push = |n: NodeId, s: &mut [NodeId; 64], ov: &mut Vec<NodeId>, l: &mut usize| {
        if *l < 64 {
            s[*l] = n;
        } else {
            ov.push(n);
        }
        *l += 1;
    };
    for &c in kids {
        push(c, &mut stack, &mut overflow, &mut len);
    }
    let mut visited = 0usize;
    while len > 0 && visited < 4096 {
        len -= 1;
        let Some(cur) = (if len < 64 {
            Some(stack[len])
        } else {
            overflow.pop()
        }) else {
            break;
        };
        visited += 1;
        if !store.is_live(cur) {
            continue;
        }
        let eff = env.effective_box(store, cur);
        if eff.is_none() {
            continue;
        }
        if eff.is_out_of_flow() {
            return true;
        }
        for &c in store.children(cur) {
            push(c, &mut stack, &mut overflow, &mut len);
        }
    }
    visited >= 4096
}
