//! Live-DOM structural rule admission: a content-addressed structural class earns a stylesheet
//! rule only once two live nodes hold it at the same time.
//!
//! Per-instance declarations (virtualized cell insets, animated spacer sizes, drag positions)
//! produce a class no other node shares, on nearly every mount or update. Inserting each one
//! invalidates document style and grows the sheet toward [`super::MAX_DYNAMIC_RULES`], after
//! which every new style in the document falls back to inline. Such declarations stay inline
//! until a second live node presents the same class; shared styles are admitted at that point.

use nativeview_store::{NodeId, NodeStore};

/// Direct-mapped holder slots (power of two). A collision only delays admission of a shared
/// class by one more sighting; it never admits a class that is not shared.
const SLOTS: usize = 2048;

/// First live holder per class hash, used by [`super::StyleSheetCache::live`].
pub(super) struct SharedAdmission {
    holders: Box<[(u64, Option<NodeId>)]>,
}

impl SharedAdmission {
    pub(super) fn new() -> Self {
        Self { holders: vec![(0, None); SLOTS].into_boxed_slice() }
    }

    pub(super) fn clear(&mut self) {
        self.holders.fill((0, None));
    }

    /// `true` when another live node already holds `class_hash`; otherwise records `id` as its
    /// holder (a node re-resolving its own class, or a class whose holder was unmounted, is not
    /// shared).
    pub(super) fn admit(&mut self, store: &NodeStore, id: NodeId, class_hash: u64) -> bool {
        let slot = &mut self.holders[(class_hash as usize) & (SLOTS - 1)];
        if slot.0 == class_hash
            && let Some(holder) = slot.1
            && holder != id
            && store.is_live(holder)
        {
            return true;
        }
        *slot = (class_hash, Some(id));
        false
    }
}
