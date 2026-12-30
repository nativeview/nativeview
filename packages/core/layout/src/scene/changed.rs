//! The nodes of which something changed: in the last commit, and since the last frame that was published.

use nativeview_store::NodeId;

/// Nodes in the order they were added, each once. Nothing is allocated once it is warm.
#[derive(Default)]
pub(crate) struct NodeSet {
    nodes: Vec<NodeId>,
    /// Where a node is in `nodes`, counted from 1, by its index.
    places: Vec<u32>,
}

impl NodeSet {
    pub(crate) fn extend(&mut self, ids: &[NodeId]) {
        // Room for all of them at once: the first frame has every node of the app.
        let end = ids.iter().map(|id| id.index() + 1).max().unwrap_or(0);
        if end > self.places.len() {
            self.places.resize(end, 0);
        }
        self.nodes.reserve(ids.len());
        for &id in ids {
            let index = id.index();
            match self.places[index] {
                0 => {
                    self.nodes.push(id);
                    self.places[index] = self.nodes.len() as u32;
                }
                // The index of a node that went away is given out again.
                place => self.nodes[place as usize - 1] = id,
            }
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[NodeId] {
        &self.nodes
    }

    pub(crate) fn clear(&mut self) {
        for id in self.nodes.drain(..) {
            self.places[id.index()] = 0;
        }
    }
}

/// One kind of change, such as the text or the corners of a node. Several steps of a commit report it, and so does a pointer or
/// the focus between two commits. None of them may hide what another one has reported.
#[derive(Default)]
pub(crate) struct Changed {
    in_commit: NodeSet,
    since_commit: NodeSet,
    unpublished: NodeSet,
    is_committing: bool,
    /// Grows with everything that is recorded, and never starts again.
    epoch: u64,
}

impl Changed {
    pub(crate) fn begin_commit(&mut self) {
        self.is_committing = true;
        // What changed since the last commit belongs to this one.
        self.in_commit.clear();
        core::mem::swap(&mut self.in_commit, &mut self.since_commit);
    }

    pub(crate) fn end_commit(&mut self) {
        self.is_committing = false;
    }

    pub(crate) fn record(&mut self, ids: &[NodeId]) {
        if ids.is_empty() {
            return;
        }
        self.epoch += 1;
        self.unpublished.extend(ids);
        if self.is_committing { self.in_commit.extend(ids) } else { self.since_commit.extend(ids) }
    }

    /// What changed since the last commit, or else in it.
    #[inline]
    pub(crate) fn latest(&self) -> &[NodeId] {
        let since = self.since_commit.as_slice();
        if since.is_empty() { self.in_commit.as_slice() } else { since }
    }

    /// The same one as long as nothing was recorded.
    #[inline]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// What changed since [`Self::publish`].
    #[inline]
    pub(crate) fn unpublished(&self) -> &[NodeId] {
        self.unpublished.as_slice()
    }

    /// Everything so far is in a published frame.
    pub(crate) fn publish(&mut self) {
        self.unpublished.clear();
        self.since_commit.clear();
    }

    pub(crate) fn reset(&mut self) {
        self.publish();
        self.in_commit.clear();
        self.is_committing = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    fn nodes<const N: usize>(store: &mut NodeStore) -> [NodeId; N] {
        let mut tx = store.tx();
        let ids = core::array::from_fn(|_| tx.create());
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut ChangeSet::default());
        ids
    }

    #[test]
    fn a_set_keeps_the_order_and_each_node_once() {
        let mut store = NodeStore::new();
        let [a, b, c] = nodes(&mut store);
        let mut set = NodeSet::default();
        set.extend(&[c, a, c]);
        set.extend(&[a, b]);
        assert_eq!(set.as_slice(), [c, a, b]);
        set.clear();
        assert!(set.as_slice().is_empty());
        set.extend(&[b, c]);
        assert_eq!(set.as_slice(), [b, c]);
    }

    #[test]
    fn a_new_node_with_an_old_index_takes_the_place_of_the_old_one() {
        let mut store = NodeStore::new();
        let [a, b] = nodes(&mut store);
        let mut tx = store.tx();
        tx.remove(a);
        tx.commit_into(&mut ChangeSet::default());
        let [next] = nodes(&mut store);
        assert_eq!(next.index(), a.index(), "the index is given out again");
        let mut set = NodeSet::default();
        set.extend(&[a, b, next]);
        assert_eq!(set.as_slice(), [next, b]);
    }

    #[test]
    fn every_step_of_a_commit_counts_and_so_does_what_comes_before_it() {
        let mut store = NodeStore::new();
        let [a, b, c, d] = nodes(&mut store);
        let mut changed = Changed::default();
        changed.record(&[a]);
        assert_eq!((changed.latest(), changed.unpublished()), (&[a][..], &[a][..]));
        changed.begin_commit();
        changed.record(&[b]);
        changed.record(&[]);
        changed.record(&[c, b]);
        changed.end_commit();
        assert_eq!((changed.latest(), changed.unpublished()), (&[a, b, c][..], &[a, b, c][..]));
        // After it, only what is new. The next frame has everything.
        changed.record(&[d]);
        assert_eq!((changed.latest(), changed.unpublished()), (&[d][..], &[a, b, c, d][..]));
        changed.begin_commit();
        changed.end_commit();
        assert_eq!((changed.latest(), changed.unpublished()), (&[d][..], &[a, b, c, d][..]));
        changed.begin_commit();
        changed.record(&[a]);
        changed.end_commit();
        assert_eq!((changed.latest(), changed.unpublished()), (&[a][..], &[a, b, c, d][..]));
    }

    #[test]
    fn the_epoch_says_whether_there_is_something_new() {
        let mut store = NodeStore::new();
        let [a] = nodes(&mut store);
        let mut changed = Changed::default();
        changed.record(&[a]);
        let seen = changed.epoch();
        changed.record(&[]);
        changed.begin_commit();
        changed.end_commit();
        changed.reset();
        assert_eq!(changed.epoch(), seen);
        changed.record(&[a]);
        assert_ne!(changed.epoch(), seen, "the same node has changed once more");
    }

    #[test]
    fn a_published_frame_leaves_nothing_for_the_next_one() {
        let mut store = NodeStore::new();
        let [a, b] = nodes(&mut store);
        let mut changed = Changed::default();
        changed.begin_commit();
        changed.record(&[a]);
        changed.end_commit();
        changed.publish();
        assert_eq!((changed.latest(), changed.unpublished()), (&[a][..], &[][..]));
        changed.record(&[b]);
        changed.publish();
        assert!(changed.unpublished().is_empty());
        changed.begin_commit();
        changed.end_commit();
        assert!(changed.latest().is_empty(), "the frame has what changed before the commit");
        changed.record(&[a, b]);
        changed.reset();
        assert!(changed.latest().is_empty() && changed.unpublished().is_empty());
    }
}
