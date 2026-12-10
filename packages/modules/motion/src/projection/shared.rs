//! Shared-element bookkeeping for [`super::ProjectionEngine`]: the ownership stack of mounted
//! `layout_id` nodes (the most recently mounted owner leads, earlier owners are covered) and the
//! bounded departed slab that keeps an unmounted lead matchable for its TTL.

use nativeview_abi::{Key64, NodeId};
use nativeview_physics::{FlipFlight4D, HeroRect};

/// Departed snapshots kept at most; the oldest is evicted first.
pub const MAX_DEPARTED: usize = 64;

/// One mounted `layout_id` node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Owner {
    pub key: Key64,
    pub id: NodeId,
    /// Mount order (higher = mounted later).
    pub seq: u64,
}

/// An unmounted lead: where it was last seen and, if it was flying, its live flight (so a match
/// continues with the same velocity).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Departed {
    pub key: Key64,
    pub rect: HeroRect,
    pub flight: Option<FlipFlight4D>,
    pub opacity: f32,
    pub expires_s: f64,
}

/// Where a newly leading owner flies from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Source {
    /// A still-mounted owner that the new lead covers.
    Mounted(NodeId),
    /// A departed snapshot.
    Departed(Departed),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SharedRegistry {
    owners: Vec<Owner>,
    departed: Vec<Departed>,
    next_seq: u64,
}

impl SharedRegistry {
    /// Registers `id` as the newest owner of `key` and returns its sequence number.
    pub(crate) fn mount(&mut self, key: Key64, id: NodeId) -> u64 {
        self.unmount(id);
        self.next_seq += 1;
        self.owners.push(Owner { key, id, seq: self.next_seq });
        self.next_seq
    }

    /// Removes `id` from the ownership stack; returns the removed owner.
    pub(crate) fn unmount(&mut self, id: NodeId) -> Option<Owner> {
        let pos = self.owners.iter().position(|o| o.id == id)?;
        Some(self.owners.swap_remove(pos))
    }

    /// The leading (most recently mounted) owner of `key`.
    pub(crate) fn lead(&self, key: Key64) -> Option<Owner> {
        self.owners.iter().filter(|o| o.key == key).max_by_key(|o| o.seq).copied()
    }

    /// `true` when `id` owns `key` but a later mount covers it.
    pub(crate) fn is_covered(&self, key: Key64, id: NodeId) -> bool {
        self.lead(key).is_some_and(|l| l.id != id) && self.owners.iter().any(|o| o.id == id)
    }

    /// The owner of `key` mounted just before `seq` (the one a new lead takes over from).
    pub(crate) fn previous(&self, key: Key64, seq: u64) -> Option<Owner> {
        self.owners.iter().filter(|o| o.key == key && o.seq < seq).max_by_key(|o| o.seq).copied()
    }

    /// Records an unmounted lead (bounded: evicts the soonest-expiring snapshot when full, and
    /// replaces an older snapshot of the same key).
    pub(crate) fn depart(&mut self, d: Departed) {
        if d.expires_s.is_nan() {
            return;
        }
        if let Some(pos) = self.departed.iter().position(|e| e.key == d.key) {
            self.departed.swap_remove(pos);
        }
        if self.departed.len() >= MAX_DEPARTED
            && let Some(pos) = self
                .departed
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.expires_s.total_cmp(&b.1.expires_s))
                .map(|(i, _)| i)
        {
            self.departed.swap_remove(pos);
        }
        self.departed.push(d);
    }

    /// Takes `key`'s departed snapshot if it has not expired at `now_s`.
    pub(crate) fn take_departed(&mut self, key: Key64, now_s: f64) -> Option<Departed> {
        let pos = self.departed.iter().position(|e| e.key == key)?;
        let d = self.departed.swap_remove(pos);
        (d.expires_s >= now_s).then_some(d)
    }

    /// Drops snapshots that expired before `now_s`.
    pub(crate) fn expire(&mut self, now_s: f64) {
        self.departed.retain(|d| d.expires_s >= now_s);
    }

    /// `true` while any departed snapshot is still matchable (the TTL clock must keep running).
    #[inline]
    pub(crate) fn has_departed(&self) -> bool {
        !self.departed.is_empty()
    }

    /// Number of live departed snapshots.
    #[cfg(test)]
    #[inline]
    pub(crate) fn departed_len(&self) -> usize {
        self.departed.len()
    }

    pub(crate) fn clear(&mut self) {
        self.owners.clear();
        self.departed.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(i: u32) -> NodeId {
        NodeId::new(i, 1)
    }

    fn departed(key: Key64, expires_s: f64) -> Departed {
        Departed { key, rect: HeroRect::default(), flight: None, opacity: 1.0, expires_s }
    }

    #[test]
    fn later_mounts_lead_and_cover_earlier_owners() {
        let mut reg = SharedRegistry::default();
        let k = Key64::of("hero");
        let a = reg.mount(k, id(1));
        let b = reg.mount(k, id(2));
        assert_eq!(reg.lead(k).map(|o| o.id), Some(id(2)));
        assert!(reg.is_covered(k, id(1)) && !reg.is_covered(k, id(2)));
        assert_eq!(reg.previous(k, b).map(|o| o.seq), Some(a));
        reg.unmount(id(2));
        assert_eq!(reg.lead(k).map(|o| o.id), Some(id(1)), "popping reveals the covered owner");
    }

    #[test]
    fn departed_slab_is_bounded_keyed_and_expires() {
        let mut reg = SharedRegistry::default();
        for i in 0..(MAX_DEPARTED as u64 + 10) {
            reg.depart(departed(Key64(i + 1), i as f64));
        }
        assert_eq!(reg.departed_len(), MAX_DEPARTED);
        assert!(reg.take_departed(Key64(1), 0.0).is_none(), "the soonest-expiring entry was evicted");
        reg.depart(departed(Key64(500), 1.0));
        reg.depart(departed(Key64(500), 2.0));
        assert_eq!(reg.take_departed(Key64(500), 1.5).map(|d| d.expires_s), Some(2.0), "one snapshot per key");
        reg.depart(departed(Key64(501), 1.0));
        assert!(reg.take_departed(Key64(501), 1.01).is_none(), "expired");
        reg.expire(f64::INFINITY);
        assert!(!reg.has_departed());
    }
}
