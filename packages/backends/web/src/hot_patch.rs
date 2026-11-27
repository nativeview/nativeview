//! Tier-1 Web hot-reload template patching (`HotPatchMsg::TemplatePatch`) over `NodeStore`.
//!
//! Same semantics as the native `DioxusSurface` consumer: text replacements and attribute
//! updates are scoped to the subtree / nodes carrying `target_test_id` (never sprayed over
//! every node), and attribute updates go through `nve_components::css` into the store tables, so
//! the normal store-driven DOM sync renders them exactly like a fresh build.

use nve_components::tables::{DebugId, TextContent};
use nve_components::{STYLE_LAYER_ALL, apply_css_attr_layers_status_to_tx};
use nve_engine::HotPatchMsg;
use nve_store::{ChangeSet, NodeId, NodeStore};

use crate::WebBackend;

impl WebBackend {
    /// Applies a Tier-1 [`HotPatchMsg::TemplatePatch`] onto `store`, returning the number of
    /// patched nodes.
    pub fn apply_template_patch(&mut self, store: &mut NodeStore, patch: &HotPatchMsg) -> u32 {
        let mut changes = ChangeSet::default();
        self.apply_template_patch_into(store, patch, &mut changes)
    }

    /// Applies a Tier-1 [`HotPatchMsg::TemplatePatch`] onto `store`, recording the store delta in
    /// `out_changes`, committing it to the DOM and returning the number of patched nodes.
    pub fn apply_template_patch_into(
        &mut self,
        store: &mut NodeStore,
        patch: &HotPatchMsg,
        out_changes: &mut ChangeSet,
    ) -> u32 {
        let HotPatchMsg::TemplatePatch {
            attr_updates,
            text_updates,
            target_test_id,
            text_replacements,
            ..
        } = patch
        else {
            return 0;
        };

        let target_tid = target_test_id.as_deref().filter(|s| !s.is_empty());
        let targets: Vec<NodeId> = match target_tid {
            Some(tid) => live_subtree(store, NodeId::ROOT)
                .filter(|&id| {
                    store
                        .try_row::<DebugId>(id)
                        .is_some_and(|d| d.test_id() == tid)
                })
                .collect(),
            None => Vec::new(),
        };
        // Text candidates: the targets' subtrees, or every live node for untargeted patches.
        let text_scope: Vec<NodeId> = match target_tid {
            Some(_) => targets
                .iter()
                .flat_map(|&t| live_subtree(store, t))
                .collect(),
            None => live_subtree(store, NodeId::ROOT).collect(),
        };

        let mut mutations = 0u32;
        let mut tx = store.tx();
        for (old_text, new_text) in text_replacements {
            for &id in &text_scope {
                if tx
                    .store()
                    .try_row::<TextContent>(id)
                    .is_some_and(|t| t.text() == old_text)
                {
                    tx.edit::<TextContent>(id).text(new_text);
                    mutations += 1;
                }
            }
        }
        if text_replacements.is_empty() && !text_updates.is_empty() {
            let text_nodes: Vec<NodeId> = text_scope
                .iter()
                .copied()
                .filter(|&id| tx.store().has::<TextContent>(id))
                .collect();
            for (idx, new_text) in text_updates {
                if let Some(&id) = text_nodes.get(*idx) {
                    tx.edit::<TextContent>(id).text(new_text);
                    mutations += 1;
                }
            }
        }
        for &id in targets.iter().filter(|&&id| id != NodeId::ROOT) {
            for (name, value) in attr_updates {
                apply_css_attr_layers_status_to_tx(&mut tx, id, name, value, STYLE_LAYER_ALL);
            }
            mutations += u32::from(!attr_updates.is_empty());
        }
        tx.commit_into(out_changes);

        if !out_changes.touched.is_empty() {
            let _ = nve_engine::StoreBackend::commit(self, store, out_changes);
        }
        mutations
    }
}

#[cfg(test)]
#[path = "hot_patch_tests.rs"]
mod tests;

/// Live nodes of `root`'s subtree in document order (`root` included).
fn live_subtree(store: &NodeStore, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    let mut stack = vec![root];
    std::iter::from_fn(move || {
        while let Some(id) = stack.pop() {
            if store.is_live(id) {
                stack.extend(store.children(id).iter().rev());
                return Some(id);
            }
        }
        None
    })
}
