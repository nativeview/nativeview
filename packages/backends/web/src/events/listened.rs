//! Nodes that need a listener on their own element, because a browser waits for some events only where somebody listens.

use nativeview_abi::hash::HashSet;
use nativeview_abi::NodeId;

/// Those nodes, and a number that changes with each change that can matter to their listeners.
#[derive(Debug, Clone, Default)]
pub struct ListenedNodes {
    nodes: HashSet<NodeId>,
    version: u32,
}

impl ListenedNodes {
    /// Takes `id` in or leaves it out. To be called for each node that changed: one that stays in can have another
    /// element now.
    pub(super) fn set(&mut self, id: NodeId, is_in: bool) {
        let was_in = if is_in { !self.nodes.insert(id) } else { self.nodes.remove(&id) };
        if is_in || was_in {
            self.version = self.version.wrapping_add(1);
        }
    }

    pub(super) fn clear(&mut self) {
        self.nodes.clear();
        self.version = self.version.wrapping_add(1);
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Whether `id` is one of them.
    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains(&id)
    }

    /// All of them, in no order.
    pub fn iter(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes.iter().copied()
    }

    /// Another number after each change that can matter.
    pub fn version(&self) -> u32 {
        self.version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_change_that_can_matter_gives_another_version() {
        let mut nodes = ListenedNodes::default();
        let (card, text) = (NodeId::new(2, 0), NodeId::new(3, 0));
        let mut last = nodes.version();
        let mut is_new = |nodes: &ListenedNodes| std::mem::replace(&mut last, nodes.version()) != nodes.version();

        nodes.set(text, false);
        assert!(!is_new(&nodes), "nobody listens to this one, before and after");
        nodes.set(card, true);
        assert!(is_new(&nodes));
        nodes.set(card, true);
        assert!(is_new(&nodes), "its element can be another one");
        assert_eq!(nodes.iter().collect::<Vec<_>>(), [card]);
        assert!(nodes.contains(card) && !nodes.contains(text));
        nodes.set(card, false);
        assert!(is_new(&nodes) && nodes.is_empty());
        nodes.set(card, false);
        assert!(!is_new(&nodes));
        nodes.set(card, true);
        nodes.clear();
        assert!(is_new(&nodes) && nodes.is_empty());
    }
}
