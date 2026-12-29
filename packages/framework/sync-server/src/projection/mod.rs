//! Unified [`UiProjection`] trait and its two server-side projections over one `ReactiveSurface`:
//! - [`NvWireProjection`]: direct `NV02` `SceneKeyframe` / `CommandDelta` via `WireEncoder` (zero `mirror_store`).
//! - [`HtmlDsdProjection`]: zero-JS HTTP/2+ Declarative Shadow DOM `<slot>` streaming walking ONLY
//!   dirty `StreamBoundary { slot_role: Some(Output) }` slots with zero allocations on clean frames.

mod html_dsd;

use bytes::Bytes;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeStore};

use crate::SyncServerError;

pub use html_dsd::{HtmlDsdConfig, HtmlDsdProjection};

/// Encoded output emitted by a [`UiProjection`] for delivery to its transport sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionOutput {
    /// Complete initial snapshot (`NV02` `SceneKeyframe` or live HTML DSD shell).
    Initial(Bytes),
    /// Incremental commit delta (`NV02` `CommandDelta` or Light DOM `<div slot>` delta).
    Commit(Bytes),
    /// Targeted full resync snapshot (`NV02` `SceneKeyframe` on `KeyframeRequest`).
    Resync(Bytes),
    /// Final chunk closing the stream (HTTP/1.1 PRG fallback or `max_live_updates` compaction).
    Final(Bytes),
}

impl ProjectionOutput {
    /// Returns a reference to the encoded output payload bytes.
    #[inline]
    pub fn bytes(&self) -> &Bytes {
        match self {
            Self::Initial(b) | Self::Commit(b) | Self::Resync(b) | Self::Final(b) => b,
        }
    }

    /// Returns the encoded output payload as a byte slice.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes().as_ref()
    }

    /// Consumes this output and returns its ref-counted [`Bytes`] buffer.
    #[inline]
    pub fn into_bytes(self) -> Bytes {
        self.bytes().clone()
    }
}

/// Server-side UI projection directly observing `surface.store()` and `surface.last_changes()`.
pub trait UiProjection {
    /// Error type produced when encoding or streaming fails.
    type Error: core::fmt::Display;

    /// Emits the initial frame immediately after first reconcile.
    fn emit_initial(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error>;

    /// Emits an incremental delta for `changes` against `store` (`Ok(None)` when clean).
    fn emit_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<Option<ProjectionOutput>, Self::Error>;

    /// Emits a full recovery snapshot directly from `store`.
    fn emit_resync(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error>;

    /// Returns `true` when the projection has permanently closed.
    #[inline]
    fn is_closed(&self) -> bool {
        false
    }
}

/// Native `NV02` wire projection wrapping [`WireEncoder`] with zero `mirror_store`.
#[derive(Debug, Default)]
pub struct NvWireProjection {
    encoder: WireEncoder,
    buf: Vec<u8>,
}

impl NvWireProjection {
    /// Creates an [`NvWireProjection`] with a pre-sized reusable `NV02` encode buffer.
    pub fn new() -> Self {
        Self {
            encoder: WireEncoder::default(),
            buf: Vec::with_capacity(4096),
        }
    }

    /// Encodes a full `NV02` keyframe directly into the projection's reusable buffer and returns
    /// its slice (useful for zero-copy benchmarking).
    pub fn encode_full_slice(&mut self, store: &NodeStore) -> &[u8] {
        self.buf.clear();
        self.encoder.encode_full(store, &mut self.buf);
        &self.buf
    }

    /// Encodes an incremental `NV02` delta directly into the projection's reusable buffer and
    /// returns its slice (`&[]` when `changes.is_empty()`).
    pub fn encode_commit_slice(&mut self, store: &NodeStore, changes: &ChangeSet) -> &[u8] {
        self.buf.clear();
        if changes.is_empty() {
            return &[];
        }
        self.encoder.encode(store, changes, &mut self.buf);
        &self.buf
    }
}

impl UiProjection for NvWireProjection {
    type Error = SyncServerError;

    fn emit_initial(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error> {
        let slice = self.encode_full_slice(store);
        Ok(Some(ProjectionOutput::Initial(Bytes::copy_from_slice(
            slice,
        ))))
    }

    fn emit_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<Option<ProjectionOutput>, Self::Error> {
        if changes.is_empty() {
            return Ok(None);
        }
        let slice = self.encode_commit_slice(store, changes);
        if slice.is_empty() {
            return Ok(None);
        }
        Ok(Some(ProjectionOutput::Commit(Bytes::copy_from_slice(
            slice,
        ))))
    }

    fn emit_resync(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error> {
        let slice = self.encode_full_slice(store);
        Ok(Some(ProjectionOutput::Resync(Bytes::copy_from_slice(
            slice,
        ))))
    }
}
