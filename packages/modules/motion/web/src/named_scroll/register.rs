//! Which nodes of a surface have to be looked at again after a commit. A commit that touches neither a node that follows nor
//! the names costs O(1) with zero iteration over followers and zero allocations, however many nodes follow.

use nativeview_abi::Key64;
use nativeview_abi::hash::HashMap;
use nativeview_motion::{Motion, ScrollAnimations};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{Layout, Transform};

/// The named containers of a surface, and the nodes that follow one.
#[derive(Debug, Default)]
pub(crate) struct Register {
    names: Vec<(Key64, NodeId)>,
    /// Target name and whether the node is already queued in `dirty`.
    followers: HashMap<NodeId, (Key64, bool)>,
    dirty: Vec<NodeId>,
    /// Named containers whose `Layout` changed in the last commit (for refreshing listener fallback).
    layout_changed_containers: Vec<NodeId>,
}

impl Register {
    /// Notes what the `nv.motion` row of `node` says about named containers.
    pub(crate) fn commit_node(&mut self, store: &NodeStore, node: NodeId) {
        let row = store.try_row::<Motion>(node);
        let name = row.as_ref().map_or(Key64::default(), |row| Key64(row.scroll_name()));
        let specs = row.as_ref().and_then(|row| store.resource::<ScrollAnimations>(row.scroll_animations()));
        let known = self.names.iter().position(|known| known.1 == node);
        let old_name = known.map(|at| self.names[at].0);
        if old_name != Some(name) {
            self.names.retain(|known| known.1 != node);
            if name != Key64::default() {
                self.names.push((name, node));
            }
            if let Some(old) = old_name {
                self.mark_name_dirty(old);
            }
            if name != Key64::default() {
                self.mark_name_dirty(name);
            }
        }
        if let Some(target) = specs.and_then(super::name) {
            match self.followers.get_mut(&node) {
                Some((prev_target, is_dirty)) => {
                    *prev_target = target;
                    if !*is_dirty {
                        *is_dirty = true;
                        self.dirty.push(node);
                    }
                }
                None => {
                    self.followers.insert(node, (target, true));
                    self.dirty.push(node);
                }
            }
        } else {
            self.followers.remove(&node);
        }
    }

    /// Notes which nodes have another transform of their own, and whether a named container's layout changed.
    pub(crate) fn commit(&mut self, changes: &ChangeSet) {
        if self.followers.is_empty() {
            return;
        }
        if let Some(table) = changes.table(Transform::slot()) {
            for &node in table.nodes.iter().chain(&table.detached) {
                self.mark_dirty(node);
            }
        }
        if !self.names.is_empty()
            && let Some(table) = changes.table(Layout::slot())
        {
            for &(_, container) in &self.names {
                if (table.nodes.contains(&container) || table.detached.contains(&container))
                    && !self.layout_changed_containers.contains(&container)
                {
                    self.layout_changed_containers.push(container);
                }
            }
        }
    }

    /// Marks `node` (or followers of `node` when it is a named container) dirty after an element retag.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn retagged(&mut self, node: NodeId) {
        self.mark_dirty(node);
        if let Some(&(name, _)) = self.names.iter().find(|known| known.1 == node) {
            self.mark_name_dirty(name);
        }
    }

    pub(crate) fn remove_node(&mut self, node: NodeId) {
        if let Some(at) = self.names.iter().position(|known| known.1 == node) {
            let (name, _) = self.names.remove(at);
            self.mark_name_dirty(name);
        }
        self.followers.remove(&node);
    }

    fn mark_dirty(&mut self, node: NodeId) {
        if let Some((_, is_dirty)) = self.followers.get_mut(&node)
            && !*is_dirty
        {
            *is_dirty = true;
            self.dirty.push(node);
        }
    }

    fn mark_name_dirty(&mut self, name: Key64) {
        for (&node, (target, is_dirty)) in self.followers.iter_mut() {
            if *target == name && !*is_dirty {
                *is_dirty = true;
                self.dirty.push(node);
            }
        }
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn has_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn is_following(&self, node: NodeId) -> bool {
        self.followers.contains_key(&node)
    }

    /// Takes the nodes that are not up to date (O(dirty), zero iteration over clean followers).
    pub(crate) fn take_dirty(&mut self) -> Vec<NodeId> {
        let mut out = Vec::new();
        for node in self.dirty.drain(..) {
            if let Some((_, is_dirty)) = self.followers.get_mut(&node)
                && *is_dirty
            {
                *is_dirty = false;
                out.push(node);
            }
        }
        out
    }

    /// Re-queues `node` if its live element or container element was not mounted yet.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn mark_pending(&mut self, node: NodeId) {
        self.mark_dirty(node);
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn take_layout_changed_containers(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.layout_changed_containers)
    }

    /// The container with the name. Of several, the one that got it last counts.
    pub(crate) fn container(&self, name: Key64) -> Option<NodeId> {
        self.names.iter().rev().find(|known| known.0 == name).map(|known| known.1)
    }
}

#[cfg(test)]
mod tests {
    use nativeview_motion::{ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource, write_scroll_animations, write_scroll_name};
    use nativeview_store::Transaction;
    use nativeview_tables::tables::{Visual, register_core_tables};

    use super::*;

    const TEXT: Key64 = Key64::of("text");
    const OTHER: Key64 = Key64::of("other");

    struct Page {
        store: NodeStore,
        register: Register,
    }

    impl Page {
        /// How many nodes have to be looked at after what `write` does.
        fn looked_at(&mut self, write: impl FnOnce(&mut Transaction<'_>)) -> usize {
            let mut changes = ChangeSet::default();
            let mut tx = self.store.tx();
            write(&mut tx);
            tx.commit_into(&mut changes);
            for &node in &changes.removed {
                self.register.remove_node(node);
            }
            self.register.commit(&changes);
            if let Some(table) = changes.table(Motion::slot()) {
                for &node in &table.nodes {
                    self.register.commit_node(&self.store, node);
                }
            }
            self.register.take_dirty().len()
        }
    }

    #[test]
    fn only_what_a_commit_touches_is_looked_at_again() {
        register_core_tables();
        let mut page = Page { store: NodeStore::new(), register: Register::default() };
        let follow = |name, from| ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, ScrollTimelineSource::named(name, 0.0..10.0), from, 1.0);
        let (mut followers, mut texts) = (Vec::new(), Vec::new());
        let made = page.looked_at(|tx| {
            texts.extend([(); 3].map(|()| tx.create()));
            write_scroll_name(tx, texts[0], Some(TEXT));
            for _ in 0..100 {
                let node = tx.create();
                write_scroll_animations(tx, node, &[follow(TEXT, 0.0)]);
                followers.push(node);
            }
            let all: Vec<_> = texts.iter().chain(&followers).copied().collect();
            tx.set_children(NodeId::ROOT, &all);
        });
        assert_eq!(made, 100);
        let (first, text, other, unrelated) = (followers[0], texts[0], texts[1], texts[2]);
        assert_eq!(page.looked_at(|tx| { tx.edit::<Visual>(other).opacity(0.5); }), 0);
        assert_eq!(page.looked_at(|tx| { tx.edit::<Visual>(first).opacity(0.5); }), 0, "a track does not depend on it");
        assert_eq!(page.looked_at(|tx| { tx.edit::<Transform>(other).rotate_deg(5.0); }), 0);
        assert_eq!(page.looked_at(|tx| { tx.edit::<Transform>(first).rotate_deg(5.0); }), 1);
        assert_eq!(page.looked_at(|tx| tx.detach::<Transform>(first)), 1);
        assert_eq!(page.looked_at(|tx| write_scroll_animations(tx, first, &[follow(TEXT, 0.5)])), 1);
        assert_eq!(page.looked_at(|tx| write_scroll_name(tx, unrelated, Some(OTHER))), 0, "different name");
        assert_eq!(page.looked_at(|tx| write_scroll_name(tx, other, Some(TEXT))), 100, "another container");
        assert_eq!(page.register.container(TEXT), Some(other));
        assert_eq!(page.looked_at(|tx| tx.remove(other)), 100);
        assert_eq!(page.register.container(TEXT), Some(text));
        assert_eq!(page.looked_at(|tx| tx.remove(first)), 0);
        assert!(!page.register.is_following(first));
        page.register.retagged(text);
        assert_eq!(page.register.take_dirty().len(), 99);
    }
}
