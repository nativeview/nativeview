//! Drag-and-drop event constants, packed 64-byte [`NvEvent`] payload helpers, and bounded
//! `#[derive(NvCodec)]` [`DragPayload`] / [`DragFileEntry`] binary codec.
//!
//! # `NvEvent` 6-Word Payload Layout (`table == NV_TABLE_DRAG_DROP`)
//! - `payload[0]`: `x.to_bits()` (logical surface X)
//! - `payload[1]`: `y.to_bits()` (logical surface Y)
//! - `payload[2]`: `drag_session_id: u32` (monotonic per drag gesture)
//! - `payload[3]`: `(source_kind as u32) | ((drop_effect as u32) << 8) | ((allowed_effects as u32) << 16) | ((outcome_flags as u32) << 24)`
//! - `payload[4]`: `source_node: u32` (`NodeId::raw()` for internal drags, `0` for external OS drops)
//! - `payload[5]`: `item_count: u32`
//! - `bytes`: MUST be empty (`0` arena bytes) on `DragMove`, `DragOver`, and `DragLeave`; populated
//!   on `DragStart`, `DragEnter`, and `Drop` via [`DragPayload`] bounded by
//!   [`MAX_DRAG_PAYLOAD_BYTES`] (256 KiB) and [`MAX_DRAG_FILES`] (256).

mod events;

pub use events::DragEventInput;

use nativeview_abi_macros::ReprEnum;
use nativeview_codec::{ByteReader, ByteWriter, CodecError, NvCodec, NvEncode};

use crate::id::NodeId;
use crate::table::Word;

use super::DragDropEvent;

nativeview_abi_macros::abi_consts! {
    pub(crate) const DRAG_ABI_CONSTS;

    /// Drag gesture originated inside an NV surface (`source_node != 0`).
    pub const NV_DRAG_SOURCE_INTERNAL: u8 = 0;
    /// Drag gesture originated from an external OS application (e.g. Finder, Explorer, Nautilus).
    pub const NV_DRAG_SOURCE_EXTERNAL_OS: u8 = 1;
    /// Drop effect: drop disallowed / none (`0`).
    pub const NV_DROP_EFFECT_NONE: u8 = 0;
    /// Drop effect: copy data (`1`).
    pub const NV_DROP_EFFECT_COPY: u8 = 1;
    /// Drop effect: move data (`2`).
    pub const NV_DROP_EFFECT_MOVE: u8 = 2;
    /// Drop effect: link to data (`3`).
    pub const NV_DROP_EFFECT_LINK: u8 = 3;
    /// `DragEnd` outcome bit 0: drag concluded with an accepted drop.
    #[nativeview_abi(hex)]
    pub const NV_DRAG_OUTCOME_DROPPED: u8 = 1 << 0;
    /// `DragEnd` outcome bit 1: drag was cancelled (`Escape`, focus loss, or OS abort).
    #[nativeview_abi(hex)]
    pub const NV_DRAG_OUTCOME_CANCELLED: u8 = 1 << 1;
    /// Hard ingress cap on file entries or URI entries inside one [`DragPayload`].
    pub const NV_DRAG_MAX_FILES: u32 = 256;
    /// Hard ingress cap on serialized [`DragPayload`] byte size (`256 KiB`).
    pub const NV_DRAG_MAX_PAYLOAD_BYTES: u32 = 256 * 1024;
}

/// Hard ingress cap on [`DragPayload::files`] and [`DragPayload::uris`] counts (`256`).
pub const MAX_DRAG_FILES: usize = NV_DRAG_MAX_FILES as usize;

/// Hard ingress cap on serialized [`DragPayload`] byte length (`256 KiB`).
pub const MAX_DRAG_PAYLOAD_BYTES: usize = NV_DRAG_MAX_PAYLOAD_BYTES as usize;

/// Origin of a drag-and-drop gesture packed into `NvEvent::payload[3]` bits `0..=7`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr_enum(fallback = Internal)]
pub enum DragSourceKind {
    /// Drag originated from an NV node inside the application.
    #[default]
    Internal = 0,
    /// Drag originated from an external OS application or file manager.
    ExternalOs = 1,
}

/// Monotonic per-gesture drag session handle (`0` = none).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DragSessionId(pub u32);
impl DragSessionId {
    /// Sentinel value (`0`) representing no active drag session.
    pub const NONE: Self = Self(0);
    /// Returns the raw `u32` drag session identifier.
    #[inline(always)] pub const fn raw(self) -> u32 { self.0 }
}

/// Bitmask of `DragEnd`/`Drop` outcome flags (`NV_DRAG_OUTCOME_*`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DragOutcomeFlags(pub u8);
impl DragOutcomeFlags {
    /// Empty outcome flags (`0`).
    pub const EMPTY: Self = Self(0);
    /// Drag concluded with an accepted drop ([`NV_DRAG_OUTCOME_DROPPED`]).
    pub const DROPPED: Self = Self(NV_DRAG_OUTCOME_DROPPED);
    /// Drag was cancelled before dropping ([`NV_DRAG_OUTCOME_CANCELLED`]).
    pub const CANCELLED: Self = Self(NV_DRAG_OUTCOME_CANCELLED);
    /// Returns the raw `u8` outcome bitmask.
    #[inline(always)] pub const fn raw(self) -> u8 { self.0 }
    /// Returns `true` when [`Self::DROPPED`] is set.
    #[inline(always)] pub const fn dropped(self) -> bool { (self.0 & NV_DRAG_OUTCOME_DROPPED) != 0 }
    /// Returns `true` when [`Self::CANCELLED`] is set.
    #[inline(always)] pub const fn cancelled(self) -> bool { (self.0 & NV_DRAG_OUTCOME_CANCELLED) != 0 }
}

/// Monotonic host handle for sandboxed dropped files (`0` when path-addressed).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DragFileHandle(pub u64);
impl DragFileHandle {
    /// Sentinel value (`0`) when no host file handle is attached.
    pub const NONE: Self = Self(0);
    /// Returns the raw `u64` host file handle.
    #[inline(always)] pub const fn raw(self) -> u64 { self.0 }
    /// Returns `true` when this handle is non-zero (`self != Self::NONE`).
    #[inline(always)] pub const fn is_valid(self) -> bool { self.0 != 0 }
}

/// Compact unpacked POD metadata stored inside `NvEvent::payload[2..=5]` for `DragDropEvent`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragEventMeta {
    /// Monotonic drag gesture session identifier.
    pub session_id: DragSessionId,
    /// Origin of the drag (`Internal` vs `ExternalOs`).
    pub source_kind: DragSourceKind,
    /// Active drop effect (`NV_DROP_EFFECT_*`).
    pub drop_effect: u8,
    /// Bitmask of permitted drop effects advertised by the source.
    pub allowed_effects: u8,
    /// Terminal outcome flags (`DROPPED` / `CANCELLED`).
    pub outcome_flags: DragOutcomeFlags,
    /// Source node ID for internal drags (`NodeId::NULL` for external OS drops).
    pub source_node: NodeId,
    /// Number of dragged items/files represented by this gesture.
    pub item_count: u32,
}

impl DragEventMeta {
    /// Packs coordinates `(x, y)` and this drag metadata into the 6-word [`super::NvEvent::payload`].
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

    /// Unpacks [`DragEventMeta`] from a 6-word [`super::NvEvent::payload`].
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

    /// Returns `true` when [`DragOutcomeFlags::DROPPED`] is set.
    #[inline(always)]
    pub const fn dropped(self) -> bool {
        self.outcome_flags.dropped()
    }

    /// Returns `true` when [`DragOutcomeFlags::CANCELLED`] is set.
    #[inline(always)]
    pub const fn cancelled(self) -> bool {
        self.outcome_flags.cancelled()
    }
}

/// One dropped or hovered OS/browser file entry encoded inside [`DragPayload::files`].
#[derive(Debug, Clone, Default, PartialEq, Eq, NvCodec)]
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

    /// Exact serialized byte length under `#[derive(NvCodec)]`.
    #[inline]
    pub fn encoded_len(&self) -> usize {
        Self::MIN_WIRE_BYTES
            .saturating_add(self.name.len())
            .saturating_add(self.path.as_ref().map_or(0, |p| 4usize.saturating_add(p.len())))
            .saturating_add(self.mime.len())
    }

    /// Decodes one [`DragFileEntry`] from `r` while bounding string fields by [`MAX_DRAG_PAYLOAD_BYTES`].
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
#[derive(Debug, Clone, Default, PartialEq, Eq, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DragPayload {
    /// Primary MIME type of the drag payload (e.g. `"text/plain"`, `"application/x-nv-card"`).
    pub mime: String,
    /// Optional plain UTF-8 text payload.
    pub text: Option<String>,
    /// List of dragged URIs (`text/uri-list`, bounded by [`MAX_DRAG_FILES`]).
    pub uris: Vec<String>,
    /// Arbitrary application-defined binary payload bytes.
    pub custom: Vec<u8>,
    /// Dropped or hovered file descriptors (bounded by [`MAX_DRAG_FILES`]).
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

    /// Returns `true` when every field of this payload is empty/`None`.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.mime.is_empty()
            && self.text.is_none()
            && self.uris.is_empty()
            && self.custom.is_empty()
            && self.files.is_empty()
    }

    /// Exact serialized byte length under `#[derive(NvCodec)]`.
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
