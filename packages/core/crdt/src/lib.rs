//! Portable state- and delta-based CRDT primitives and `XXH64`-verified binary `NvCrdtDelta`
//! wire framing for Native View Engine.
//!
//! `nativeview-crdt` has zero UI, async runtime, or `serde` dependencies and compiles identically
//! on native desktop/mobile targets, `wasm32-unknown-unknown`, and `wasm32-wasip2`. It depends
//! only on `nativeview-codec` and `nativeview-hash`.
//!
//! Most applications consume higher-level multiplayer rooms through `nativeview-sync` or the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate. Depend on `nativeview-crdt`
//! directly when building custom offline-first replicas, delta codecs, or local-first tools.
//!
//! ## Quick Start
//!
//! Create two peers, apply concurrent edits, serialize an `XXH64`-verified [`NvCrdtDelta`]
//! frame, and merge deterministically:
//!
//! ```rust
//! use nativeview_crdt::{
//!     CrdtRecord, CrdtValue, HlcClock, LwwRegister, NvCrdtDelta, OpId, OrSet, PeerId, PnCounter,
//!     RgaList, VersionVector,
//! };
//!
//! let peer_a = PeerId(1);
//! let mut clock = HlcClock::with_initial(peer_a, 1_700_000_000_000);
//! let op = OpId::new(peer_a, 1);
//! let ts = clock.tick(1_700_000_000_010);
//!
//! let mut title = LwwRegister::default();
//! title.set("Architecture Spec".to_owned(), ts);
//!
//! let mut votes = PnCounter::new();
//! votes.increment(peer_a, 2);
//!
//! let mut tags = OrSet::new();
//! tags.add("local-first".to_owned(), op);
//!
//! let mut items = RgaList::new();
//! items.insert_after(None, op, "First item".to_owned());
//!
//! let mut vv = VersionVector::new();
//! vv.observe(op);
//! let delta = NvCrdtDelta::new(
//!     peer_a,
//!     vv,
//!     vec![CrdtRecord::LwwSet {
//!         namespace: 1,
//!         entity_id: 1,
//!         field_id: 1,
//!         op_id: op,
//!         timestamp: ts,
//!         value: CrdtValue::Utf8("Architecture Spec".to_owned()),
//!     }],
//! );
//! let wire = delta.encode().expect("encode delta");
//! let decoded = NvCrdtDelta::decode(&wire).expect("decode delta");
//! assert_eq!(decoded, delta);
//! ```
//!
//! ## Primitives & Wire Protocol
//!
//! - [`hlc`] — [`HlcClock`], [`HlcTimestamp`], [`OpId`], [`PeerId`], and [`VersionVector`] for
//!   causal wall-clock ordering with deterministic peer tie-breaking.
//! - [`lww`] — [`LwwRegister`], [`GCounter`], and [`PnCounter`] for scalar registers and
//!   per-peer monotonic counters.
//! - [`orset`] — add-wins [`OrSet`] and [`OrSetDelta`] supporting concurrent add and remove.
//! - [`rga`] — causal ordered sequence [`RgaList`] with O(1) warm visible-ID slice reads,
//!   [`RgaDelta`], and [`RgaBatch`].
//! - [`text`] — [`TextSeq`], text that merges by character, with formatting marks and stable
//!   anchors.
//! - [`says`] & [`history`] — [`Says`], who says that which operations are in effect, and undo of
//!   one's own edits on top of it ([`History`]).
//! - [`records`] & [`wire`] — bounded, `XXH64`-verified binary [`NvCrdtDelta`] frames carrying
//!   typed [`CrdtRecord`] and [`CrdtValue`] payloads.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod history;
pub mod hlc;
pub mod lww;
pub mod orset;
pub mod ranges;
pub mod records;
pub mod rga;
pub mod says;
pub mod text;
pub mod wire;

pub use history::{History, Step, UndoTarget};
pub use hlc::{
    HLC_ENCODED_LEN, HlcClock, HlcTimestamp, OP_ID_ENCODED_LEN, OpId, PeerId, VersionVector,
};
pub use lww::{GCounter, LwwRegister, PnCounter};
pub use orset::{OrSet, OrSetDelta};
pub use ranges::{IdSet, SeqRanges};
pub use rga::{RgaBatch, RgaDelta, RgaList, RgaNode};
pub use says::{Say, Says, Unsay};
pub use text::{TextOp, TextSeq};
pub use wire::{
    CrdtRecord, CrdtValue, CrdtWireError, MAX_FIELD_BYTES, MAX_RECORDS, MAX_VV_ENTRIES,
    MAX_WIRE_BYTES, NV_CRDT_DELTA_MAGIC, NV_CRDT_DELTA_MIN_LEN, NV_CRDT_DELTA_VERSION,
    NV_CRDT_XXH64_SEED, NvCrdtDelta, Unit, crdt_xxh64,
};
