//! Sparse per-node viewport visibility observation option helpers backed directly by
//! [`NodeStore`] (`visibility_options` / `set_visibility_options`) with zero overhead on
//! unobserved nodes and zero extra `NvTable` slots.

use nativeview_abi::{NodeId, VisibilityOptions};
use nativeview_store::{NodeStore, Transaction};

/// Compact hashable configuration key `(threshold_bp, once, [top, right, bottom, left])` read
/// from `NodeStore` (or default zeroes when no sparse override is attached).
pub type VisibilityObserverKey = (u16, bool, [i16; 4]);

/// Reads the compact [`VisibilityObserverKey`] for `id`, returning `(0, false, [0; 4])` when no
/// sparse observer override is attached.
#[inline]
pub fn read_visibility_key(store: &NodeStore, id: NodeId) -> VisibilityObserverKey {
    let opts = store.visibility_options(id);
    (opts.threshold_bp(), opts.once, opts.margin_px_i16())
}

/// Reads unpacked [`VisibilityOptions`] for `id` (defaults when no sparse override is attached).
#[inline]
pub fn read_visibility_options(store: &NodeStore, id: NodeId) -> VisibilityOptions {
    store.visibility_options(id)
}

/// Writes `opts` to `id`'s sparse visibility observer entry, clearing any existing entry when
/// `opts` matches [`VisibilityOptions::DEFAULT`].
pub fn write_visibility_options(tx: &mut Transaction<'_>, id: NodeId, opts: VisibilityOptions) {
    tx.set_visibility_options(id, opts, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;

    #[test]
    fn sparse_visibility_observer_roundtrip_and_default_detach() {
        let mut store = NodeStore::new();
        let mut ch = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            write_visibility_options(&mut tx, n, VisibilityOptions::DEFAULT);
            tx.commit_into(&mut ch);
            n
        };
        assert!(!store.has_visibility_observer(n), "default options must stay unattached");
        assert_eq!(read_visibility_options(&store, n), VisibilityOptions::DEFAULT);

        let custom = VisibilityOptions::new()
            .threshold(0.25)
            .root_margin(100.0, -20.0, 200.0, 0.0)
            .once(true);
        {
            let mut tx = store.tx();
            write_visibility_options(&mut tx, n, custom);
            tx.commit_into(&mut ch);
        }
        assert!(store.has_visibility_observer(n));
        assert!(ch.visibility_observer_dirty.contains(&n));
        let got = read_visibility_options(&store, n);
        assert_eq!(got, custom);
        assert_eq!(read_visibility_key(&store, n), (2500, true, [100, -20, 200, 0]));

        {
            let mut tx = store.tx();
            write_visibility_options(&mut tx, n, VisibilityOptions::DEFAULT);
            tx.commit_into(&mut ch);
        }
        assert!(!store.has_visibility_observer(n));
        assert!(ch.visibility_observer_dirty.contains(&n));
    }
}
