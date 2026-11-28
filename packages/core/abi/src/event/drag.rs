//! Drag-and-drop event constants, packed 64-byte [`NveEvent`] payload helpers, and bounded
//! `#[derive(NveCodec)]` [`DragPayload`] / [`DragFileEntry`] binary codec.
//!
//! # `NveEvent` 6-Word Payload Layout (`table == NVE_TABLE_DRAG_DROP`)
//! - `payload[0]`: `x.to_bits()` (logical surface X)
//! - `payload[1]`: `y.to_bits()` (logical surface Y)
//! - `payload[2]`: `drag_session_id: u32` (monotonic per drag gesture)
//! - `payload[3]`: `(source_kind as u32) | ((drop_effect as u32) << 8) | ((allowed_effects as u32) << 16) | ((outcome_flags as u32) << 24)`
//! - `payload[4]`: `source_node: u32` (`NodeId::raw()` for internal drags, `0` for external OS drops)
//! - `payload[5]`: `item_count: u32`
//! - `bytes`: MUST be empty (`0` arena bytes) on `DragMove`, `DragOver`, and `DragLeave`; populated
//!   on `DragStart`, `DragEnter`, and `Drop` via [`DragPayload`] bounded by
//!   [`MAX_DRAG_PAYLOAD_BYTES`] (256 KiB) and [`MAX_DRAG_FILES`] (256).

use nve_abi_macros::ReprEnum;
use nve_codec::{ByteReader, ByteWriter, CodecError, NveCodec, NveEncode};

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};
use crate::table::Word;

use super::{
    DragDropEvent, EventBatchBuf, EventValidationError, NveEvent, ValidatedEvent,
    NVE_TABLE_DRAG_DROP,
};

nve_abi_macros::abi_consts! {
    pub(crate) const DRAG_ABI_CONSTS;

    /// Drag gesture originated inside an NVE surface (`source_node != 0`).
    pub const NVE_DRAG_SOURCE_INTERNAL: u8 = 0;
    /// Drag gesture originated from an external OS application (e.g. Finder, Explorer, Nautilus).
    pub const NVE_DRAG_SOURCE_EXTERNAL_OS: u8 = 1;
    /// Drop effect: drop disallowed / none (`0`).
    pub const NVE_DROP_EFFECT_NONE: u8 = 0;
    /// Drop effect: copy data (`1`).
    pub const NVE_DROP_EFFECT_COPY: u8 = 1;
    /// Drop effect: move data (`2`).
    pub const NVE_DROP_EFFECT_MOVE: u8 = 2;
    /// Drop effect: link to data (`3`).
    pub const NVE_DROP_EFFECT_LINK: u8 = 3;
    /// `DragEnd` outcome bit 0: drag concluded with an accepted drop.
    #[nve_abi(hex)]
    pub const NVE_DRAG_OUTCOME_DROPPED: u8 = 1 << 0;
    /// `DragEnd` outcome bit 1: drag was cancelled (`Escape`, focus loss, or OS abort).
    #[nve_abi(hex)]
    pub const NVE_DRAG_OUTCOME_CANCELLED: u8 = 1 << 1;
    /// Hard ingress cap on file entries or URI entries inside one [`DragPayload`].
    pub const NVE_DRAG_MAX_FILES: u32 = 256;
    /// Hard ingress cap on serialized [`DragPayload`] byte size (`256 KiB`).
    pub const NVE_DRAG_MAX_PAYLOAD_BYTES: u32 = 256 * 1024;
}

/// Hard ingress cap on [`DragPayload::files`] and [`DragPayload::uris`] counts (`256`).
pub const MAX_DRAG_FILES: usize = NVE_DRAG_MAX_FILES as usize;

/// Hard ingress cap on serialized [`DragPayload`] byte length (`256 KiB`).
pub const MAX_DRAG_PAYLOAD_BYTES: usize = NVE_DRAG_MAX_PAYLOAD_BYTES as usize;

/// Origin of a drag-and-drop gesture packed into `NveEvent::payload[3]` bits `0..=7`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NveCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr_enum(fallback = Internal)]
pub enum DragSourceKind {
    #[default]
    Internal = 0,
    ExternalOs = 1,
}

/// Monotonic per-gesture drag session handle (`0` = none).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, NveCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DragSessionId(pub u32);
impl DragSessionId {
    pub const NONE: Self = Self(0);
    #[inline(always)] pub const fn raw(self) -> u32 { self.0 }
}

/// Bitmask of `DragEnd`/`Drop` outcome flags (`NVE_DRAG_OUTCOME_*`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, NveCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DragOutcomeFlags(pub u8);
impl DragOutcomeFlags {
    pub const EMPTY: Self = Self(0);
    pub const DROPPED: Self = Self(NVE_DRAG_OUTCOME_DROPPED);
    pub const CANCELLED: Self = Self(NVE_DRAG_OUTCOME_CANCELLED);
    #[inline(always)] pub const fn raw(self) -> u8 { self.0 }
    #[inline(always)] pub const fn dropped(self) -> bool { (self.0 & NVE_DRAG_OUTCOME_DROPPED) != 0 }
    #[inline(always)] pub const fn cancelled(self) -> bool { (self.0 & NVE_DRAG_OUTCOME_CANCELLED) != 0 }
}

/// Monotonic host handle for sandboxed dropped files (`0` when path-addressed).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, NveCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DragFileHandle(pub u64);
impl DragFileHandle {
    pub const NONE: Self = Self(0);
    #[inline(always)] pub const fn raw(self) -> u64 { self.0 }
    #[inline(always)] pub const fn is_valid(self) -> bool { self.0 != 0 }
}

/// Compact unpacked POD metadata stored inside `NveEvent::payload[2..=5]` for `DragDropEvent`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragEventMeta {
    pub session_id: DragSessionId,
    pub source_kind: DragSourceKind,
    pub drop_effect: u8,
    pub allowed_effects: u8,
    pub outcome_flags: DragOutcomeFlags,
    pub source_node: NodeId,
    pub item_count: u32,
}

impl DragEventMeta {
    #[inline(always)]
    pub const fn pack_payload(self, x: f32, y: f32) -> [Word; 6] {
        let p3 = (self.source_kind.as_u8() as u32)
            | ((self.drop_effect as u32) << 8)
            | ((self.allowed_effects as u32) << 16)
            | ((self.outcome_flags.raw() as u32) << 24);
        [
            x.to_bits(),
            y.to_bits(),
            self.session_id.raw(),
            p3,
            self.source_node.raw(),
            self.item_count,
        ]
    }

    #[inline(always)]
    pub const fn unpack_payload(payload: [Word; 6]) -> Self {
        let p3 = payload[3];
        Self {
            session_id: DragSessionId(payload[2]),
            source_kind: DragSourceKind::from_u8((p3 & 0xFF) as u8),
            drop_effect: ((p3 >> 8) & 0xFF) as u8,
            allowed_effects: ((p3 >> 16) & 0xFF) as u8,
            outcome_flags: DragOutcomeFlags(((p3 >> 24) & 0xFF) as u8),
            source_node: NodeId::from_raw_or_null(payload[4]),
            item_count: payload[5],
        }
    }

    #[inline(always)]
    pub const fn dropped(self) -> bool {
        self.outcome_flags.dropped()
    }

    #[inline(always)]
    pub const fn cancelled(self) -> bool {
        self.outcome_flags.cancelled()
    }
}

/// One dropped or hovered OS/browser file entry encoded inside [`DragPayload::files`].
#[derive(Debug, Clone, Default, PartialEq, Eq, NveCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DragFileEntry {
    /// Monotonic host handle (`> 0` on sandboxed Web `File` handles, `0` when path-addressed).
    pub handle_id: DragFileHandle,
    /// Display filename (`file.name` on Web, basename on native desktop OSes).
    pub name: String,
    /// Local filesystem path (`Some` on native desktop shells, `None` on sandboxed Web).
    pub path: Option<String>,
    /// MIME type (`"application/octet-stream"` when unknown).
    pub mime: String,
    /// File size in bytes (`0` when unavailable during hover).
    pub size_bytes: u64,
}

impl DragFileEntry {
    /// Conservative minimum encoded bytes of one [`DragFileEntry`] (`8 + 4 + 1 + 4 + 8 = 25`).
    pub const MIN_WIRE_BYTES: usize = 25;

    /// Exact serialized byte length under `#[derive(NveCodec)]`.
    #[inline]
    pub fn encoded_len(&self) -> usize {
        Self::MIN_WIRE_BYTES
            .saturating_add(self.name.len())
            .saturating_add(self.path.as_ref().map_or(0, |p| 4usize.saturating_add(p.len())))
            .saturating_add(self.mime.len())
    }

    #[inline]
    pub fn decode_bounded(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let handle_id = DragFileHandle(r.read_u64()?);
        let name = r.read_string(MAX_DRAG_PAYLOAD_BYTES)?;
        let path = r.read_opt(|r| r.read_string(MAX_DRAG_PAYLOAD_BYTES))?;
        let mime = r.read_string(MAX_DRAG_PAYLOAD_BYTES)?;
        let size_bytes = r.read_u64()?;
        Ok(Self {
            handle_id,
            name,
            path,
            mime,
            size_bytes,
        })
    }
}

/// Compact Tier-2 binary payload attached to `DragStart`, `DragEnter`, and `Drop` events.
///
/// Never attached to high-frequency `DragMove`, `DragOver`, or `DragLeave` events (enforced at
/// [`super::ValidatedEvents`] ingress).
#[derive(Debug, Clone, Default, PartialEq, Eq, NveCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DragPayload {
    pub mime: String,
    pub text: Option<String>,
    pub uris: Vec<String>,
    pub custom: Vec<u8>,
    pub files: Vec<DragFileEntry>,
}

impl DragPayload {
    /// Clears all fields while preserving allocated heap capacities for zero-alloc reuse.
    #[inline]
    pub fn clear(&mut self) {
        self.mime.clear();
        self.text = None;
        self.uris.clear();
        self.custom.clear();
        self.files.clear();
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.mime.is_empty()
            && self.text.is_none()
            && self.uris.is_empty()
            && self.custom.is_empty()
            && self.files.is_empty()
    }

    /// Exact serialized byte length under `#[derive(NveCodec)]`.
    pub fn encoded_len(&self) -> usize {
        let mut n = 4usize
            .saturating_add(self.mime.len())
            .saturating_add(1)
            .saturating_add(self.text.as_ref().map_or(0, |t| 4usize.saturating_add(t.len())))
            .saturating_add(4);
        for u in &self.uris {
            n = n.saturating_add(4).saturating_add(u.len());
        }
        n = n.saturating_add(4).saturating_add(self.custom.len()).saturating_add(4);
        for f in &self.files {
            n = n.saturating_add(f.encoded_len());
        }
        n
    }

    /// Encodes `self` into `w` while enforcing [`MAX_DRAG_FILES`] and [`MAX_DRAG_PAYLOAD_BYTES`].
    ///
    /// Pre-checks exact serialized length before writing so `w` is never grown or partially
    /// mutated on overflow.
    pub fn encode_bounded(&self, w: &mut ByteWriter) -> Result<(), CodecError> {
        if self.files.len() > MAX_DRAG_FILES {
            return Err(CodecError::LenOverflow { len: self.files.len(), max: MAX_DRAG_FILES });
        }
        if self.uris.len() > MAX_DRAG_FILES {
            return Err(CodecError::LenOverflow { len: self.uris.len(), max: MAX_DRAG_FILES });
        }
        let needed = self.encoded_len();
        if needed > MAX_DRAG_PAYLOAD_BYTES {
            return Err(CodecError::LenOverflow { len: needed, max: MAX_DRAG_PAYLOAD_BYTES });
        }
        let start = w.len();
        self.encode(w)?;
        let written = w.len().saturating_sub(start);
        if written > MAX_DRAG_PAYLOAD_BYTES {
            return Err(CodecError::LenOverflow { len: written, max: MAX_DRAG_PAYLOAD_BYTES });
        }
        Ok(())
    }

    /// Encodes `self` into a newly allocated byte vector bounded by [`MAX_DRAG_PAYLOAD_BYTES`].
    pub fn encode_to_vec_bounded(&self) -> Result<Vec<u8>, CodecError> {
        let mut w = ByteWriter::with_capacity(64);
        self.encode_bounded(&mut w)?;
        Ok(w.into_bytes())
    }

    /// Decodes a [`DragPayload`] from `bytes` enforcing [`MAX_DRAG_PAYLOAD_BYTES`] and
    /// [`MAX_DRAG_FILES`] via [`ByteReader`].
    pub fn decode_bounded(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut out = Self::default();
        Self::decode_into(bytes, &mut out)?;
        Ok(out)
    }

    /// Decodes `bytes` into an existing [`DragPayload`], reusing allocated `String`/`Vec` buffers
    /// and enforcing [`MAX_DRAG_PAYLOAD_BYTES`] and [`MAX_DRAG_FILES`] at ingress.
    pub fn decode_into(bytes: &[u8], out: &mut Self) -> Result<(), CodecError> {
        if bytes.len() > MAX_DRAG_PAYLOAD_BYTES {
            return Err(CodecError::LenOverflow {
                len: bytes.len(),
                max: MAX_DRAG_PAYLOAD_BYTES,
            });
        }
        if bytes.is_empty() {
            out.clear();
            return Ok(());
        }
        let mut r = ByteReader::new(bytes);
        let mime = r.read_str(MAX_DRAG_PAYLOAD_BYTES)?;
        let text = r.read_opt(|r| r.read_str(MAX_DRAG_PAYLOAD_BYTES))?;
        let uri_count = r.read_len(MAX_DRAG_FILES, 4)?;
        let mut uris = Vec::with_capacity(uri_count);
        for _ in 0..uri_count {
            uris.push(r.read_str(MAX_DRAG_PAYLOAD_BYTES)?);
        }
        let custom = r.read_bytes(MAX_DRAG_PAYLOAD_BYTES)?;
        let file_count = r.read_len(MAX_DRAG_FILES, DragFileEntry::MIN_WIRE_BYTES)?;
        let mut files = Vec::with_capacity(file_count);
        for _ in 0..file_count {
            files.push(DragFileEntry::decode_bounded(&mut r)?);
        }
        r.finish()?;

        out.mime.clear();
        out.mime.push_str(mime);
        match (out.text.as_mut(), text) {
            (Some(dst), Some(src)) => {
                dst.clear();
                dst.push_str(src);
            }
            (None, Some(src)) => out.text = Some(src.to_owned()),
            (_, None) => out.text = None,
        }
        out.uris.clear();
        for u in uris {
            out.uris.push(u.to_owned());
        }
        out.custom.clear();
        out.custom.extend_from_slice(custom);
        out.files = files;
        Ok(())
    }
}

/// Returns `true` for high-frequency drag events that MUST carry 0 arena bytes.
#[inline(always)]
pub const fn drag_event_forbids_payload_bytes(kind: DragDropEvent) -> bool {
    matches!(
        kind,
        DragDropEvent::DragMove | DragDropEvent::DragOver | DragDropEvent::DragLeave
    )
}

impl EventBatchBuf {
    /// Pushes a [`DragDropEvent`] with bounded binary payload bytes, rejecting oversized payloads
    /// or non-empty bytes on `DragMove`/`DragOver`/`DragLeave`.
    #[allow(clippy::too_many_arguments)]
    pub fn try_push_drag_event(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: DragDropEvent,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
        payload_bytes: &[u8],
    ) -> Result<(), EventValidationError> {
        if payload_bytes.len() > MAX_DRAG_PAYLOAD_BYTES {
            return Err(EventValidationError::DragPayloadTooLarge {
                index: self.events.len(),
                len: payload_bytes.len(),
                max: MAX_DRAG_PAYLOAD_BYTES,
            });
        }
        if drag_event_forbids_payload_bytes(event) && !payload_bytes.is_empty() {
            return Err(EventValidationError::UnexpectedDragPayload {
                index: self.events.len(),
                event: event.event_id().raw(),
                len: payload_bytes.len(),
            });
        }
        self.try_push_sealed(
            NveEvent::new(NVE_TABLE_DRAG_DROP, surface, node, timestamp, event.event_id())
                .with_flags(flags.without_internal_framing())
                .with_payload(meta.pack_payload(x, y)),
            payload_bytes,
        )
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_start(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
        payload_bytes: &[u8],
    ) {
        let _ = self.try_push_drag_event(
            surface,
            node,
            timestamp,
            DragDropEvent::DragStart,
            x,
            y,
            meta,
            flags,
            payload_bytes,
        );
    }

    /// Pushes a zero-arena-byte `DragMove` event (0 heap allocations in steady state).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_move(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NVE_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragMove,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_end(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NVE_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragEnd,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_enter(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
        payload_bytes: &[u8],
    ) {
        let _ = self.try_push_drag_event(
            surface,
            node,
            timestamp,
            DragDropEvent::DragEnter,
            x,
            y,
            meta,
            flags,
            payload_bytes,
        );
    }

    /// Pushes a zero-arena-byte `DragOver` event (0 heap allocations in steady state).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_over(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NVE_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragOver,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    /// Pushes a zero-arena-byte `DragLeave` event (0 heap allocations in steady state).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drag_leave(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
    ) {
        self.push_event(
            NVE_TABLE_DRAG_DROP,
            surface,
            node,
            timestamp,
            DragDropEvent::DragLeave,
            flags,
            meta.pack_payload(x, y),
            &[],
        );
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_drop(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        x: f32,
        y: f32,
        meta: DragEventMeta,
        flags: EventFlags,
        payload_bytes: &[u8],
    ) {
        let _ = self.try_push_drag_event(
            surface,
            node,
            timestamp,
            DragDropEvent::Drop,
            x,
            y,
            meta,
            flags,
            payload_bytes,
        );
    }
}

impl ValidatedEvent<'_> {
    #[inline(always)]
    pub fn drag_drop(&self) -> Option<DragDropEvent> {
        self.as_event(NVE_TABLE_DRAG_DROP)
    }

    #[inline(always)]
    pub const fn drag_session_id(&self) -> DragSessionId {
        DragSessionId(self.payload_u32(2))
    }

    #[inline(always)]
    pub const fn drag_source_kind(&self) -> DragSourceKind {
        DragSourceKind::from_u8((self.payload_u32(3) & 0xFF) as u8)
    }

    #[inline(always)]
    pub const fn drag_drop_effect(&self) -> u8 {
        ((self.payload_u32(3) >> 8) & 0xFF) as u8
    }

    #[inline(always)]
    pub const fn drag_allowed_effects(&self) -> u8 {
        ((self.payload_u32(3) >> 16) & 0xFF) as u8
    }

    #[inline(always)]
    pub const fn drag_outcome_flags(&self) -> DragOutcomeFlags {
        DragOutcomeFlags(((self.payload_u32(3) >> 24) & 0xFF) as u8)
    }

    #[inline(always)]
    pub const fn drag_dropped(&self) -> bool {
        self.drag_outcome_flags().dropped()
    }

    #[inline(always)]
    pub const fn drag_cancelled(&self) -> bool {
        self.drag_outcome_flags().cancelled()
    }

    #[inline(always)]
    pub const fn drag_source_node(&self) -> NodeId {
        NodeId::from_raw_or_null(self.payload_u32(4))
    }

    #[inline(always)]
    pub const fn drag_item_count(&self) -> u32 {
        self.payload_u32(5)
    }

    #[inline(always)]
    pub const fn drag_meta(&self) -> DragEventMeta {
        DragEventMeta::unpack_payload(self.payload())
    }

    #[inline]
    pub fn decode_drag_payload(&self) -> Result<DragPayload, CodecError> {
        DragPayload::decode_bounded(self.bytes())
    }

    #[inline]
    pub fn decode_drag_payload_into(&self, out: &mut DragPayload) -> Result<(), CodecError> {
        DragPayload::decode_into(self.bytes(), out)
    }
}
