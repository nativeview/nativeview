//! Direct O(1) [`AnchorKey`] target resolution and zero-alloc Tier-1 binary `RowPatch` / text
//! application against [`Transaction`].

use core::ops::ControlFlow;

use nativeview_engine::HotPatchMsg;
use nativeview_store::{NodeId, NodeStore, RowPatchView, Transaction};
use nativeview_tables::tables::TextContent;
use nativeview_tables::test_id::visit_by_test_id;

use crate::{AnchorKey, HotPatchIndex};

pub(crate) fn apply_hot_patch_msg(
    index: &mut HotPatchIndex,
    tx: &mut Transaction<'_>,
    patch: &HotPatchMsg,
) -> bool {
    let HotPatchMsg::TemplatePatch {
        template_key,
        target_test_id,
        row_patch_words,
        text_updates,
        text_replacements,
        ..
    } = patch
    else {
        return false;
    };
    apply_hot_patch_inner(
        index,
        tx,
        AnchorKey::new(*template_key),
        target_test_id.as_deref(),
        row_patch_words,
        text_updates.len(),
        |i| (text_updates[i].0, text_updates[i].1.as_str()),
        text_replacements.len(),
        |i| {
            (
                text_replacements[i].0.as_str(),
                text_replacements[i].1.as_str(),
            )
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_hot_patch_inner<'a>(
    index: &mut HotPatchIndex,
    tx: &mut Transaction<'_>,
    anchor_key: AnchorKey,
    target_test_id: Option<&str>,
    row_patch_words: &[u32],
    text_updates_len: usize,
    text_update_at: impl Fn(usize) -> (usize, &'a str),
    text_replacements_len: usize,
    text_replacement_at: impl Fn(usize) -> (&'a str, &'a str),
) -> bool {
    let mut changed = false;
    index.matched_text.clear();

    // 1. Targeted text patching: prefer exact `text_replacements` over positional `text_updates`.
    if text_replacements_len > 0 {
        let mut matched_any = false;
        resolve_targets_into_scratch(index, tx.store(), anchor_key, target_test_id);
        if !index.targets.is_empty() {
            collect_targets_subtrees_into_candidates(index, tx.store());
            matched_any =
                apply_text_replacements_on_candidates(index, tx, text_replacements_len, &text_replacement_at);
        }
        // Unkeyed / untargeted exact text replacement fallback ONLY when neither `anchor_key`
        // nor `target_test_id` was supplied. A keyed patch whose target is currently unmounted
        // must never spray unrelated live nodes.
        if !matched_any && anchor_key.is_none() && target_test_id.is_none() {
            collect_all_live_into_candidates(index, tx.store());
            matched_any =
                apply_text_replacements_on_candidates(index, tx, text_replacements_len, &text_replacement_at);
        }
        changed |= matched_any;
    } else if text_updates_len > 0 {
        resolve_targets_into_scratch(index, tx.store(), anchor_key, target_test_id);
        if !index.targets.is_empty() {
            collect_targets_subtrees_into_candidates(index, tx.store());
        } else if anchor_key.is_none() && target_test_id.is_none() {
            collect_all_live_into_candidates(index, tx.store());
        } else {
            index.candidates.clear();
        }
        let store = tx.store();
        index
            .candidates
            .retain(|&nid| store.has::<TextContent>(nid) && store.children(nid).is_empty());
        for i in 0..text_updates_len {
            let (idx, new_text) = text_update_at(i);
            if let Some(&nid) = index.candidates.get(idx) {
                tx.edit::<TextContent>(nid).text(new_text);
                index.matched_text.push(nid);
                changed = true;
            }
        }
    }

    // 2. Targeted binary `RowPatch` application: never parse CSS strings or spray globally.
    if !row_patch_words.is_empty()
        && let Some(view) = RowPatchView::from_words(row_patch_words)
        && !view.is_empty()
    {
        // Ensure all core table slots are registered before raw `RowPatch` word decoding so
        // patches targeting core tables not yet touched by this process are never skipped.
        nativeview_tables::tables::register_core_tables();
        resolve_targets_into_scratch(index, tx.store(), anchor_key, target_test_id);
        if index.targets.is_empty()
            && anchor_key.is_none()
            && target_test_id.is_none()
            && !index.matched_text.is_empty()
        {
            index.targets.extend_from_slice(&index.matched_text);
            if index.targets.len() > 1 {
                index.targets.sort_unstable();
                index.targets.dedup();
            }
        }
        for i in 0..index.targets.len() {
            let nid = index.targets[i];
            if tx.store().is_live(nid) {
                tx.apply_row_patch(nid, view);
                changed = true;
            }
        }
    }

    changed
}

/// Resolves target [`NodeId`]s directly via O(1) [`AnchorKey`] lookup (zero `node_path` suffix
/// walking), falling back to `target_test_id` when no live anchor matches.
fn resolve_targets_into_scratch(
    index: &mut HotPatchIndex,
    store: &NodeStore,
    anchor_key: AnchorKey,
    target_test_id: Option<&str>,
) {
    index.targets.clear();
    if anchor_key.is_some()
        && let Some(nodes) = index.anchors.get(&anchor_key)
    {
        for &nid in nodes.as_slice() {
            if store.is_live(nid) {
                index.targets.push(nid);
            }
        }
        if !index.targets.is_empty() {
            if index.targets.len() > 1 {
                index.targets.sort_unstable();
                index.targets.dedup();
            }
            return;
        }
    }
    if let Some(tid) = target_test_id {
        let targets = &mut index.targets;
        visit_by_test_id(store, tid, &mut index.stack, |nid| {
            targets.push(nid);
            ControlFlow::Continue(())
        });
        if index.targets.len() > 1 {
            index.targets.sort_unstable();
            index.targets.dedup();
        }
    }
}

fn collect_targets_subtrees_into_candidates(index: &mut HotPatchIndex, store: &NodeStore) {
    index.candidates.clear();
    index.stack.clear();
    // Push in reverse so popping yields pre-order DFS document order.
    for &nid in index.targets.iter().rev() {
        index.stack.push(nid);
    }
    while let Some(nid) = index.stack.pop() {
        index.candidates.push(nid);
        for &child in store.children(nid).iter().rev() {
            index.stack.push(child);
        }
    }
}

fn collect_all_live_into_candidates(index: &mut HotPatchIndex, store: &NodeStore) {
    index.candidates.clear();
    index.stack.clear();
    index.stack.push(NodeId::ROOT);
    while let Some(nid) = index.stack.pop() {
        if nid != NodeId::ROOT {
            index.candidates.push(nid);
        }
        for &child in store.children(nid).iter().rev() {
            index.stack.push(child);
        }
    }
}

fn apply_text_replacements_on_candidates<'a>(
    index: &mut HotPatchIndex,
    tx: &mut Transaction<'_>,
    len: usize,
    at: &impl Fn(usize) -> (&'a str, &'a str),
) -> bool {
    let mut changed = false;
    for r_idx in 0..len {
        let (old_text, new_text) = at(r_idx);
        for c_idx in 0..index.candidates.len() {
            let nid = index.candidates[c_idx];
            let is_match = tx
                .store()
                .try_row::<TextContent>(nid)
                .is_some_and(|t| t.text() == old_text);
            if is_match {
                tx.edit::<TextContent>(nid).text(new_text);
                index.matched_text.push(nid);
                changed = true;
            }
        }
    }
    changed
}
