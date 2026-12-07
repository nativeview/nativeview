//! Streaming SSR boundary markers (`nv.stream_boundary`) consumed by Declarative Shadow DOM
//! streaming shell rendering, slot resolution checks, and structural hydration.

use nativeview_store::{NvTable, Str, WordEnum};

/// DOM attribute marking a pending Declarative Shadow DOM streaming slot root
/// (`<slot name="nv-slot-{id}">` in the streaming SSR shell).
pub const NV_STREAM_SLOT_ATTR: &str = "data-nv-stream-slot";

/// DOM attribute marking a `<QuerySuspense>` boundary container whose direct children swap from
/// the pending stream slot to resolved content.
pub const NV_SUSPENSE_ATTR: &str = "data-nv-suspense";

/// DOM attribute distinguishing replaceable output slots from stable input slots.
pub const NV_STREAM_SLOT_ROLE_ATTR: &str = "data-nv-slot-role";

/// Role of a streaming slot boundary ([`NV_STREAM_SLOT_ROLE_ATTR`]); `None` on the column means
/// "not a stream slot" (no attribute emitted).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum StreamSlotRole {
    /// Replaceable async/live output slot (receives out-of-order Light DOM chunks).
    #[default]
    Output = 0,
    /// Stable input slot hosting active `<Form>` / `<input>` controls (never overwritten live).
    Input = 1,
}

impl StreamSlotRole {
    /// The [`NV_STREAM_SLOT_ROLE_ATTR`] value.
    #[inline]
    pub const fn as_attr(self) -> &'static str {
        match self {
            Self::Output => "output",
            Self::Input => "input",
        }
    }

    /// Parses an [`NV_STREAM_SLOT_ROLE_ATTR`] value; unknown values are `None`.
    #[inline]
    pub fn from_attr(value: &str) -> Option<Self> {
        match value {
            "output" => Some(Self::Output),
            "input" => Some(Self::Input),
            _ => None,
        }
    }
}

/// Streaming SSR boundary markers ([`NV_STREAM_SLOT_ATTR`], [`NV_SUSPENSE_ATTR`],
/// [`NV_STREAM_SLOT_ROLE_ATTR`]) consumed by web streaming shell rendering, slot resolution
/// checks, and structural hydration.
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_web_html::{StreamBoundary, StreamSlotRole};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// tx.edit::<StreamBoundary>(node)
///     .stream_slot("comments")
///     .slot_role(Some(StreamSlotRole::Output));
/// tx.commit_into(&mut ChangeSet::default());
///
/// let row = store.try_row::<StreamBoundary>(node).unwrap();
/// assert_eq!(row.stream_slot(), "comments");
/// assert_eq!(row.slot_role(), Some(StreamSlotRole::Output));
/// ```
#[derive(NvTable)]
#[nv_table(name = "nv.stream_boundary", storage = "sparse", flags = "publish")]
pub struct StreamBoundary {
    /// Streaming slot identifier emitted as [`NV_STREAM_SLOT_ATTR`].
    #[effect(semantics)]
    pub stream_slot: Str,
    /// Suspense boundary identifier emitted as [`NV_SUSPENSE_ATTR`].
    #[effect(semantics)]
    pub suspense: Str,
    /// Slot role (`Output` vs `Input`) emitted as [`NV_STREAM_SLOT_ROLE_ATTR`].
    #[effect(semantics)]
    pub slot_role: Option<StreamSlotRole>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::wire::{WireDecoder, WireEncoder};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn stream_boundary_registers_and_roundtrips_over_wire() {
        crate::register_web_html_tables();
        let mut src = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (out_slot, in_slot) = {
            let mut tx = src.tx();
            let o = tx.create();
            let i = tx.create();
            tx.set_children(NodeId::ROOT, &[o, i]);
            tx.edit::<StreamBoundary>(o)
                .stream_slot("feed")
                .suspense("susp-feed")
                .slot_role(Some(StreamSlotRole::Output));
            tx.edit::<StreamBoundary>(i)
                .stream_slot("composer")
                .slot_role(Some(StreamSlotRole::Input));
            tx.commit_into(&mut changes);
            (o, i)
        };

        let mut enc = WireEncoder::default();
        let mut frame = Vec::new();
        enc.encode(&src, &changes, &mut frame);

        let mut replica = NodeStore::replica();
        let mut dec = WireDecoder::default();
        let mut rtx = replica.tx();
        dec.apply(&mut rtx, &frame).expect("wire decode StreamBoundary");
        rtx.commit_into(&mut ChangeSet::default());

        let o_row = replica
            .try_row::<StreamBoundary>(out_slot)
            .expect("output StreamBoundary row");
        assert_eq!(o_row.stream_slot(), "feed");
        assert_eq!(o_row.suspense(), "susp-feed");
        assert_eq!(o_row.slot_role(), Some(StreamSlotRole::Output));

        let i_row = replica
            .try_row::<StreamBoundary>(in_slot)
            .expect("input StreamBoundary row");
        assert_eq!(i_row.stream_slot(), "composer");
        assert_eq!(i_row.suspense(), "");
        assert_eq!(i_row.slot_role(), Some(StreamSlotRole::Input));

        // Detach round-trips cleanly over the wire as well.
        {
            let mut tx = src.tx();
            tx.detach::<StreamBoundary>(out_slot);
            tx.commit_into(&mut changes);
        }
        frame.clear();
        enc.encode(&src, &changes, &mut frame);
        let mut rtx = replica.tx();
        dec.apply(&mut rtx, &frame).expect("wire decode detach");
        rtx.commit_into(&mut ChangeSet::default());
        assert!(!replica.has::<StreamBoundary>(out_slot));
        assert!(replica.has::<StreamBoundary>(in_slot));
    }
}
