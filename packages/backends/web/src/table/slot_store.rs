//! Compact sparse-indexed per-node plugin mirror and slot-ownership storage ([`DenseNodeSlotStore`]).

use nativeview_store::{IndexVec, NodeId, NodeIndex, TableSlot};

pub(crate) struct OwnedAttr {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) seq: u64,
}

pub(crate) struct NodeSlotAttrs {
    pub(crate) slot: TableSlot,
    pub(crate) attrs: Vec<OwnedAttr>,
}

pub(crate) struct NodeSlotDecoration {
    pub(crate) slot: TableSlot,
    pub(crate) tag: String,
    #[cfg(target_arch = "wasm32")]
    pub(crate) element: Option<web_sys::Element>,
}

#[derive(Default)]
pub(crate) struct NodeSlotData {
    pub(crate) owner: NodeId,
    pub(crate) effective_attrs: Vec<(String, String)>,
    pub(crate) inner_html: Option<(String, TableSlot, u64)>,
    pub(crate) attrs: Vec<NodeSlotAttrs>,
    pub(crate) decorations: Vec<NodeSlotDecoration>,
}

impl NodeSlotData {
    #[inline]
    fn reset_for(&mut self, owner: NodeId) {
        self.owner = owner;
        self.effective_attrs.clear();
        self.inner_html = None;
        self.attrs.clear();
        #[cfg(target_arch = "wasm32")]
        for d in &self.decorations {
            if let Some(ref el) = d.element {
                el.remove();
            }
        }
        self.decorations.clear();
    }

    #[inline]
    pub(crate) fn write_mirror_attr(&mut self, name: &str, value: &str) {
        if let Some((_, v)) = self.effective_attrs.iter_mut().find(|(k, _)| k == name) {
            v.clear();
            v.push_str(value);
        } else {
            self.effective_attrs.push((name.to_owned(), value.to_owned()));
        }
    }

    #[inline]
    pub(crate) fn remove_mirror_attr(&mut self, name: &str) {
        self.effective_attrs.retain(|(k, _)| k != name);
    }

    #[inline]
    pub(crate) fn attrs_of(&self, slot: TableSlot) -> Option<&[OwnedAttr]> {
        self.attrs.iter().find(|e| e.slot == slot).map(|e| e.attrs.as_slice())
    }

    #[inline]
    pub(crate) fn has_newer_other_attr(&self, cur: TableSlot, name: &str, owned_seq: u64) -> bool {
        self.attrs
            .iter()
            .filter(|e| e.slot != cur)
            .any(|e| e.attrs.iter().any(|a| a.name == name && a.seq > owned_seq))
    }

    #[cfg(any(target_arch = "wasm32", test))]
    #[inline]
    pub(crate) fn latest_attr_seq(&self, name: &str) -> u64 {
        self.attrs
            .iter()
            .flat_map(|e| e.attrs.iter().filter(|a| a.name == name))
            .map(|a| a.seq)
            .max()
            .unwrap_or(0)
    }
}

const ABSENT_ENTRY: u32 = u32::MAX;

/// Compact sparse-indexed `NodeIndex` per-node plugin mirror and slot-ownership storage:
/// 4 B per `NodeIndex` (`u32::MAX` = absent) pointing into a recycled `entries` pool, avoiding
/// both `HashMap<(NodeId, TableSlot), ...>` hashing and dense multi-word rows on plain nodes
/// (`[INV:zero-overhead-component-dispatch]`).
#[derive(Default)]
pub(crate) struct DenseNodeSlotStore {
    index: IndexVec<NodeIndex, u32>,
    entries: Vec<NodeSlotData>,
    free: Vec<u32>,
}

impl DenseNodeSlotStore {
    #[inline]
    pub(crate) fn get(&self, node: NodeId) -> Option<&NodeSlotData> {
        let &slot = self.index.get(node.node_index()).filter(|&&s| s != ABSENT_ENTRY)?;
        self.entries.get(slot as usize).filter(|d| d.owner == node)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, node: NodeId) -> Option<&mut NodeSlotData> {
        let &slot = self.index.get(node.node_index()).filter(|&&s| s != ABSENT_ENTRY)?;
        self.entries.get_mut(slot as usize).filter(|d| d.owner == node)
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.index.truncate(0);
        self.entries.clear();
        self.free.clear();
    }

    #[inline]
    pub(crate) fn effective_attrs(&self, node: NodeId) -> &[(String, String)] {
        self.get(node).map_or(&[], |d| d.effective_attrs.as_slice())
    }

    #[inline]
    pub(crate) fn inner_html(&self, node: NodeId) -> Option<&str> {
        self.get(node).and_then(|d| d.inner_html.as_ref().map(|(h, _, _)| h.as_str()))
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn has_inner_html_owner(&self, node: NodeId) -> bool {
        self.get(node).is_some_and(|d| d.inner_html.is_some())
    }

    #[inline]
    pub(crate) fn entry_mut(&mut self, node: NodeId) -> &mut NodeSlotData {
        debug_assert!(!node.is_null(), "DenseNodeSlotStore::entry_mut called with NodeId::NULL");
        let idx = node.node_index();
        while self.index.len() <= idx.as_usize() {
            self.index.push(ABSENT_ENTRY);
        }
        let existing = self.index[idx];
        let entry_idx = if existing != ABSENT_ENTRY {
            existing as usize
        } else if let Some(reused) = self.free.pop() {
            self.index[idx] = reused;
            reused as usize
        } else {
            let new_idx = self.entries.len() as u32;
            self.entries.push(NodeSlotData::default());
            self.index[idx] = new_idx;
            new_idx as usize
        };
        let d = &mut self.entries[entry_idx];
        if d.owner != node {
            d.reset_for(node);
        }
        d
    }

    #[inline]
    pub(crate) fn clear_node(&mut self, node: NodeId) {
        let idx = node.node_index();
        let Some(&slot) = self.index.get(idx).filter(|&&s| s != ABSENT_ENTRY) else {
            return;
        };
        if let Some(d) = self.entries.get_mut(slot as usize)
            && d.owner == node
        {
            d.reset_for(NodeId::NULL);
            self.index[idx] = ABSENT_ENTRY;
            self.free.push(slot);
        }
    }

    #[inline]
    pub(crate) fn attrs_mut(&mut self, node: NodeId, slot: TableSlot) -> Option<&mut Vec<OwnedAttr>> {
        self.get_mut(node)?
            .attrs
            .iter_mut()
            .find(|e| e.slot == slot)
            .map(|e| &mut e.attrs)
    }

    #[inline]
    pub(crate) fn remove_attrs(&mut self, node: NodeId, slot: TableSlot) -> Option<Vec<OwnedAttr>> {
        let d = self.get_mut(node)?;
        Some(d.attrs.swap_remove(d.attrs.iter().position(|e| e.slot == slot)?).attrs)
    }

    #[inline]
    pub(crate) fn prune_empty_attrs(&mut self, node: NodeId, slot: TableSlot) {
        if let Some(d) = self.get_mut(node)
            && let Some(pos) = d.attrs.iter().position(|e| e.slot == slot && e.attrs.is_empty())
        {
            d.attrs.swap_remove(pos);
        }
    }

    #[inline]
    pub(crate) fn find_latest_other_attr(
        &self,
        node: NodeId,
        cur: TableSlot,
        name: &str,
    ) -> Option<(String, u64)> {
        self.get(node)?
            .attrs
            .iter()
            .filter(|e| e.slot != cur)
            .filter_map(|e| e.attrs.iter().find(|a| a.name == name))
            .max_by_key(|a| a.seq)
            .map(|a| (a.value.clone(), a.seq))
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn latest_attr_seq(&self, node: NodeId, name: &str) -> u64 {
        self.get(node).map_or(0, |d| d.latest_attr_seq(name))
    }

    #[inline]
    pub(crate) fn has_decorations(&self, node: NodeId) -> bool {
        self.get(node).is_some_and(|d| !d.decorations.is_empty())
    }

    #[inline]
    pub(crate) fn decoration_tag(&self, node: NodeId, slot: TableSlot) -> Option<&str> {
        self.get(node)?
            .decorations
            .iter()
            .find(|e| e.slot == slot)
            .map(|e| e.tag.as_str())
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn decoration_element(&self, node: NodeId, slot: TableSlot) -> Option<&web_sys::Element> {
        self.get(node)?
            .decorations
            .iter()
            .find(|e| e.slot == slot)?
            .element
            .as_ref()
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn is_decoration_element(&self, node: NodeId, el: &web_sys::Element) -> bool {
        self.get(node)
            .is_some_and(|d| d.decorations.iter().any(|e| e.element.as_ref() == Some(el)))
    }
}
