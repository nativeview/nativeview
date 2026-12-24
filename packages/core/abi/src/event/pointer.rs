//! Pointer sample ABI: device kinds, the `payload[3]` word (`buttons | type << 16 | isPrimary <<
//! 24`), untargeted core-routed samples ([`EventFlags::RAW_POINTER`]) and the optional
//! [`NvPointerExt`] record ([`EventFlags::POINTER_EXT`]) carried in an event's `bytes`.
//!
//! Every pointer kind (`PointerDown..PointerLeave`, `PointerCancel`, `Got/LostPointerCapture`)
//! shares the 6-word payload `[x, y, pointer_id, word3, norm_x, norm_y]`; ingress validation
//! ([`validate_pointer_event`]) rejects an unknown type, reserved `word3` bits, a targeted raw
//! sample and a malformed extension record.

use core::num::NonZeroU32;

use nativeview_abi_macros::NvAbi;

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};

use super::{
    EventBatchBuf, EventValidationError, InteractionEvent, NvEvent, ValidatedEvent,
    NV_TABLE_INTERACTION,
};

nativeview_abi_macros::abi_consts! {
    pub(crate) const POINTER_ABI_CONSTS;

    /// Pointer device type: mouse (`payload[3]` bits 16..=23).
    pub const NV_POINTER_TYPE_MOUSE: u8 = 0;
    /// Pointer device type: pen / stylus.
    pub const NV_POINTER_TYPE_PEN: u8 = 1;
    /// Pointer device type: touch contact.
    pub const NV_POINTER_TYPE_TOUCH: u8 = 2;
    /// Bit shift of the pointer type inside `payload[3]`.
    pub const NV_POINTER_TYPE_SHIFT: u32 = 16;
    /// Mask of the pressed-buttons bitmask inside `payload[3]` (bits 0..=15).
    #[nativeview_abi(hex)]
    pub const NV_POINTER_BUTTONS_MASK: u32 = 0xFFFF;
    /// W3C `isPrimary` bit inside `payload[3]` (bit 24). The core computes it for raw samples.
    #[nativeview_abi(hex)]
    pub const NV_POINTER_PRIMARY_BIT: u32 = 1 << 24;
    /// `payload[3]` bits that must be zero (25..=31).
    #[nativeview_abi(hex)]
    pub const NV_POINTER_RESERVED_MASK: u32 = 0xFE00_0000;
    /// Byte size of one [`NvPointerExt`] record.
    pub const NV_POINTER_EXT_SIZE: usize = 32;
    /// Byte size of one coalesced [`NvPointerSample`].
    pub const NV_POINTER_SAMPLE_SIZE: usize = 24;
    /// Maximum coalesced samples one [`NvPointerExt`] may carry.
    pub const NV_POINTER_MAX_COALESCED: u32 = 64;
    /// Pointer id of a raw `PointerCancel` that cancels every active pointer (window blur).
    #[nativeview_abi(hex)]
    pub const NV_POINTER_ID_ALL: u32 = 0xFFFF_FFFF;
}

/// Optional per-sample pointer properties (`EventFlags::POINTER_EXT`), followed in `bytes` by
/// `coalesced_count` [`NvPointerSample`]s (oldest first). Values follow W3C Pointer Events:
/// `pressure` and `tangential_pressure` in `[0, 1]` / `[-1, 1]`, tilt in degrees `[-90, 90]`,
/// `twist` in `[0, 359]`, contact `width` / `height` in logical pixels (`>= 0`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
#[nativeview_abi(size = 32)]
pub struct NvPointerExt {
    /// Normalized contact pressure in `[0.0, 1.0]`.
    #[nativeview_abi(offset = 0)]
    pub pressure: f32,
    /// Normalized barrel/tangential pressure in `[-1.0, 1.0]`.
    #[nativeview_abi(offset = 4)]
    pub tangential_pressure: f32,
    /// Stylus X-axis tilt in degrees `[-90.0, 90.0]`.
    #[nativeview_abi(offset = 8)]
    pub tilt_x: f32,
    /// Stylus Y-axis tilt in degrees `[-90.0, 90.0]`.
    #[nativeview_abi(offset = 12)]
    pub tilt_y: f32,
    /// Clockwise stylus barrel rotation in degrees `[0.0, 359.0]`.
    #[nativeview_abi(offset = 16)]
    pub twist: f32,
    /// Contact geometry width in logical pixels (`>= 0.0`).
    #[nativeview_abi(offset = 20)]
    pub width: f32,
    /// Contact geometry height in logical pixels (`>= 0.0`).
    #[nativeview_abi(offset = 24)]
    pub height: f32,
    /// Number of trailing [`NvPointerSample`] records (`<= NV_POINTER_MAX_COALESCED`).
    #[nativeview_abi(offset = 28)]
    pub coalesced_count: u32,
}

/// One coalesced sample of an [`NvPointerExt`] record (W3C `getCoalescedEvents()`): when it was
/// taken, its position and its pressure.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
#[nativeview_abi(size = 24)]
pub struct NvPointerSample {
    /// Monotonic sample timestamp in microseconds.
    #[nativeview_abi(offset = 0)]
    pub timestamp: TimestampUs,
    /// Surface-space X coordinate in logical pixels.
    #[nativeview_abi(offset = 8)]
    pub x: f32,
    /// Surface-space Y coordinate in logical pixels.
    #[nativeview_abi(offset = 12)]
    pub y: f32,
    /// Normalized contact pressure in `[0.0, 1.0]`.
    #[nativeview_abi(offset = 16)]
    pub pressure: f32,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 20)]
    pub _pad: u32,
}

const _: () = {
    assert!(core::mem::size_of::<NvPointerExt>() == NV_POINTER_EXT_SIZE);
    assert!(core::mem::size_of::<NvPointerSample>() == NV_POINTER_SAMPLE_SIZE);
    assert!(EventFlags::RAW_POINTER.0 & EventFlags::POINTER_EXT.0 == 0);
};

/// `N` little-endian `u32` words as `B = 4 * N` bytes.
fn le_words<const N: usize, const B: usize>(words: [u32; N]) -> [u8; B] {
    const { assert!(B == 4 * N) };
    let mut out = [0u8; B];
    for (chunk, w) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *chunk = w.to_le_bytes();
    }
    out
}

#[inline]
fn f32_at(bytes: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

impl NvPointerExt {
    /// The record's little-endian bytes (the `bytes` span layout).
    pub fn to_le_bytes(&self) -> [u8; NV_POINTER_EXT_SIZE] {
        le_words([
            self.pressure.to_bits(),
            self.tangential_pressure.to_bits(),
            self.tilt_x.to_bits(),
            self.tilt_y.to_bits(),
            self.twist.to_bits(),
            self.width.to_bits(),
            self.height.to_bits(),
            self.coalesced_count,
        ])
    }

    /// Decodes the record at the start of an already validated `bytes` span.
    pub fn from_le_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < NV_POINTER_EXT_SIZE {
            return None;
        }
        Some(Self {
            pressure: f32_at(bytes, 0),
            tangential_pressure: f32_at(bytes, 4),
            tilt_x: f32_at(bytes, 8),
            tilt_y: f32_at(bytes, 12),
            twist: f32_at(bytes, 16),
            width: f32_at(bytes, 20),
            height: f32_at(bytes, 24),
            coalesced_count: u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]),
        })
    }

    fn is_valid(&self) -> bool {
        let all_finite = [
            self.pressure,
            self.tangential_pressure,
            self.tilt_x,
            self.tilt_y,
            self.twist,
            self.width,
            self.height,
        ]
        .iter()
        .all(|v| v.is_finite());
        all_finite
            && (0.0..=1.0).contains(&self.pressure)
            && (-1.0..=1.0).contains(&self.tangential_pressure)
            && (-90.0..=90.0).contains(&self.tilt_x)
            && (-90.0..=90.0).contains(&self.tilt_y)
            && (0.0..360.0).contains(&self.twist)
            && self.width >= 0.0
            && self.height >= 0.0
            && self.coalesced_count <= NV_POINTER_MAX_COALESCED
    }
}

impl NvPointerSample {
    /// The sample's little-endian bytes.
    pub fn to_le_bytes(&self) -> [u8; NV_POINTER_SAMPLE_SIZE] {
        let ts = self.timestamp.0;
        le_words([ts as u32, (ts >> 32) as u32, self.x.to_bits(), self.y.to_bits(), self.pressure.to_bits(), 0])
    }

    /// Decodes coalesced sample `index` following the [`NvPointerExt`] record in `bytes`.
    pub fn read(bytes: &[u8], index: usize) -> Option<Self> {
        let off = NV_POINTER_EXT_SIZE + index * NV_POINTER_SAMPLE_SIZE;
        let s = bytes.get(off..off + NV_POINTER_SAMPLE_SIZE)?;
        let (ts, _) = s.split_first_chunk::<8>()?;
        Some(Self {
            timestamp: TimestampUs(u64::from_le_bytes(*ts)),
            x: f32_at(s, 8),
            y: f32_at(s, 12),
            pressure: f32_at(s, 16),
            _pad: 0,
        })
    }
}

/// Packs `payload[3]`: `buttons | type << 16 | isPrimary << 24`.
#[inline]
pub const fn pointer_word3(buttons: u16, pointer_type: u8, primary: bool) -> u32 {
    (buttons as u32)
        | ((pointer_type as u32) << NV_POINTER_TYPE_SHIFT)
        | if primary { NV_POINTER_PRIMARY_BIT } else { 0 }
}

/// Whether `kind` uses the shared pointer payload (and its `payload[3]` validation).
#[inline]
pub const fn is_pointer_kind(kind: InteractionEvent) -> bool {
    matches!(
        kind,
        InteractionEvent::PointerDown
            | InteractionEvent::PointerMove
            | InteractionEvent::PointerUp
            | InteractionEvent::PointerEnter
            | InteractionEvent::PointerLeave
            | InteractionEvent::PointerCancel
            | InteractionEvent::GotPointerCapture
            | InteractionEvent::LostPointerCapture
    )
}

/// Whether `kind` may arrive as an untargeted raw sample.
#[inline]
pub const fn is_raw_pointer_kind(kind: InteractionEvent) -> bool {
    matches!(
        kind,
        InteractionEvent::PointerDown
            | InteractionEvent::PointerMove
            | InteractionEvent::PointerUp
            | InteractionEvent::PointerLeave
            | InteractionEvent::PointerCancel
    )
}

/// Whether `kind` may carry [`EventFlags::SCRUB`].
#[inline]
pub const fn is_scrub_pointer_kind(kind: InteractionEvent) -> bool {
    is_raw_pointer_kind(kind) && !matches!(kind, InteractionEvent::PointerLeave)
}

/// The target a scrub sample ([`EventFlags::SCRUB`]) names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrubTarget {
    /// An NV node: core drives its `:active` / `:hover` state and its `Press`.
    Node(NodeId),
    /// A host-owned row (a native menu item) named by a host-chosen token: the host highlights
    /// and activates it.
    Host(NonZeroU32),
}

/// Ingress checks of a pointer event (called by `validate_one_event` with the event's `bytes`).
pub(super) fn validate_pointer_event(
    index: usize,
    ev: &NvEvent,
    slice: &[u8],
) -> Result<(), EventValidationError> {
    let raw = ev.flags.contains(EventFlags::RAW_POINTER);
    let ext = ev.flags.contains(EventFlags::POINTER_EXT);
    let scrub = ev.flags.contains(EventFlags::SCRUB);
    let kind = (ev.table == NV_TABLE_INTERACTION)
        .then(|| InteractionEvent::from_event_id(ev.event))
        .flatten()
        .filter(|&k| is_pointer_kind(k));
    let Some(kind) = kind else {
        // Raw trackpad samples are checked by `validate_gesture_event`.
        let trackpad = (ev.table == NV_TABLE_INTERACTION)
            .then(|| InteractionEvent::from_event_id(ev.event))
            .flatten()
            .is_some_and(super::is_trackpad_kind);
        return if (raw && !trackpad) || ext || scrub {
            Err(EventValidationError::InvalidPointer { index })
        } else {
            Ok(())
        };
    };
    let word3 = ev.payload[3];
    if word3 & NV_POINTER_RESERVED_MASK != 0
        || ((word3 >> NV_POINTER_TYPE_SHIFT) & 0xFF) as u8 > NV_POINTER_TYPE_TOUCH
        || !ev.payload_f32(0).is_finite()
        || !ev.payload_f32(1).is_finite()
    {
        return Err(EventValidationError::InvalidPointer { index });
    }
    if raw && (!is_raw_pointer_kind(kind) || !NodeId::from_raw_or_null(ev.node.raw()).is_null()) {
        return Err(EventValidationError::InvalidPointer { index });
    }
    let two_targets = ev.payload[4] != 0 && !NodeId::from_raw_or_null(ev.node.raw()).is_null();
    if scrub && (raw || ext || two_targets || !is_scrub_pointer_kind(kind)) {
        return Err(EventValidationError::InvalidPointer { index });
    }
    let framing = EventFlags::UTF8_BYTES.0
        | EventFlags::INLINE_KEY_UTF8.0
        | EventFlags::CUSTOM_NAMED.0
        | EventFlags::KEY_SPLIT_BYTES.0;
    if ext {
        let rec = NvPointerExt::from_le_bytes(slice).filter(NvPointerExt::is_valid);
        let Some(rec) = rec else {
            return Err(EventValidationError::InvalidPointerExt { index });
        };
        let want = NV_POINTER_EXT_SIZE + rec.coalesced_count as usize * NV_POINTER_SAMPLE_SIZE;
        // Oldest first, none newer than the event itself (W3C `getCoalescedEvents()`).
        let mut newest = TimestampUs(0);
        let samples_ok = (0..rec.coalesced_count as usize).all(|i| {
            NvPointerSample::read(slice, i).is_some_and(|s| {
                let ordered = newest <= s.timestamp && s.timestamp <= ev.timestamp;
                newest = s.timestamp;
                ordered && s.x.is_finite() && s.y.is_finite() && (0.0..=1.0).contains(&s.pressure)
            })
        });
        if ev.flags.0 & framing != 0 || slice.len() != want || !samples_ok {
            return Err(EventValidationError::InvalidPointerExt { index });
        }
    }
    Ok(())
}

impl ValidatedEvent<'_> {
    /// W3C `isPrimary` (`payload[3]` bit 24).
    #[inline(always)]
    pub const fn is_primary(&self) -> bool {
        self.raw().payload[3] & NV_POINTER_PRIMARY_BIT != 0
    }

    /// An untargeted host sample the core resolves ([`EventFlags::RAW_POINTER`]).
    #[inline(always)]
    pub const fn is_raw_pointer(&self) -> bool {
        self.flags().contains(EventFlags::RAW_POINTER)
    }

    /// A press-drag-release scrub sample ([`EventFlags::SCRUB`]).
    #[inline(always)]
    pub const fn is_scrub_pointer(&self) -> bool {
        self.flags().contains(EventFlags::SCRUB)
    }

    /// The target a scrub sample names (`None`: the contact is over nothing).
    #[inline]
    pub fn scrub_target(&self) -> Option<ScrubTarget> {
        let node = self.node();
        if node.is_null() {
            NonZeroU32::new(self.raw().payload[4]).map(ScrubTarget::Host)
        } else {
            Some(ScrubTarget::Node(node))
        }
    }

    /// The validated [`NvPointerExt`] record, when [`EventFlags::POINTER_EXT`] is set.
    #[inline]
    pub fn pointer_ext(&self) -> Option<NvPointerExt> {
        self.flags()
            .contains(EventFlags::POINTER_EXT)
            .then(|| NvPointerExt::from_le_bytes(self.bytes()))
            .flatten()
    }

    /// Coalesced sample `index` of the [`NvPointerExt`] record (oldest first).
    #[inline]
    pub fn coalesced_sample(&self, index: usize) -> Option<NvPointerSample> {
        let count = self.pointer_ext()?.coalesced_count as usize;
        (index < count).then(|| NvPointerSample::read(self.bytes(), index)).flatten()
    }

    /// W3C click count (`UIEvent.detail`) stored in `payload[2]` of `InteractionEvent::Press`
    /// (always `>= 1`: `0` from callers that did not supply a detail defaults to `1`).
    #[inline(always)]
    pub const fn click_count(&self) -> u32 {
        let n = self.raw().payload[2];
        if n == 0 { 1 } else { n }
    }

    /// A non-composing, non-repeat `KeyDown` that requests a context menu (`ContextMenu` with no
    /// modifiers, or `Shift+F10` with no other modifiers).
    #[inline]
    pub fn is_context_menu_key_down(&self) -> bool {
        self.interaction() == Some(InteractionEvent::KeyDown)
            && !self.is_composing()
            && !self.repeat()
            && !self.meta()
            && !self.ctrl()
            && !self.alt()
            && ((self.key() == "ContextMenu" && !self.shift())
                || (self.key() == "F10" && self.shift()))
    }
}

/// Input fields for constructing or pushing a targeted pointer [`InteractionEvent`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerEventInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Pointer interaction event kind (e.g. `PointerDown`, `PointerMove`, `PointerUp`).
    pub event: InteractionEvent,
    /// Surface-space X coordinate in logical pixels.
    pub x: f32,
    /// Surface-space Y coordinate in logical pixels.
    pub y: f32,
    /// Pointer identifier.
    pub pointer_id: u32,
    /// Pressed-buttons bitmask (`payload[3]` bits 0..=15).
    pub buttons: u16,
    /// Pointer device type (`NV_POINTER_TYPE_MOUSE`, `PEN`, or `TOUCH`).
    pub pointer_type: u8,
    /// W3C `isPrimary` flag (`payload[3]` bit 24).
    pub primary: bool,
    /// Event modifier, button, and framing flags.
    pub flags: EventFlags,
    /// Optional target-local normalized `(norm_x, norm_y)` coordinates.
    pub norm: Option<(f32, f32)>,
}

impl PointerEventInput {
    /// Creates a pointer event input at `(x, y)` with zeroed metadata, empty flags, and no norm.
    #[inline]
    pub const fn at(
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        event: InteractionEvent,
        x: f32,
        y: f32,
    ) -> Self {
        Self {
            surface,
            node,
            timestamp,
            event,
            x,
            y,
            pointer_id: 0,
            buttons: 0,
            pointer_type: 0,
            primary: false,
            flags: EventFlags::EMPTY,
            norm: None,
        }
    }
}

/// Input fields for pushing an untargeted raw pointer sample (`node = NULL`, `RAW_POINTER`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawPointerInput {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Raw pointer interaction event kind.
    pub event: InteractionEvent,
    /// Surface-space X coordinate in logical pixels.
    pub x: f32,
    /// Surface-space Y coordinate in logical pixels.
    pub y: f32,
    /// Pointer identifier.
    pub pointer_id: u32,
    /// Pressed-buttons bitmask.
    pub buttons: u16,
    /// Pointer device type (`NV_POINTER_TYPE_MOUSE`, `PEN`, or `TOUCH`).
    pub pointer_type: u8,
    /// Event modifier, button, and framing flags.
    pub flags: EventFlags,
}

impl RawPointerInput {
    /// Creates a raw pointer input at `(x, y)` with zeroed metadata and empty flags.
    #[inline]
    pub const fn at(
        surface: SurfaceId,
        timestamp: TimestampUs,
        event: InteractionEvent,
        x: f32,
        y: f32,
    ) -> Self {
        Self {
            surface,
            timestamp,
            event,
            x,
            y,
            pointer_id: 0,
            buttons: 0,
            pointer_type: 0,
            flags: EventFlags::EMPTY,
        }
    }
}

/// Resolved target metadata for promoting a raw pointer sample into a targeted event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedPointerTarget {
    /// Resolved interaction event kind to emit.
    pub kind: InteractionEvent,
    /// Resolved target node identifier.
    pub target: NodeId,
    /// Pointer identifier.
    pub pointer_id: u32,
    /// Pointer device type (`NV_POINTER_TYPE_MOUSE`, `PEN`, or `TOUCH`).
    pub pointer_type: u8,
    /// W3C `isPrimary` flag computed by the core resolver.
    pub primary: bool,
    /// Extra dispatch flags (e.g. `CAPTURE`, `NO_BUBBLE`).
    pub extra: EventFlags,
}

impl EventBatchBuf {
    /// Pushes the core's targeted event resolved from raw sample `raw` using `target`: `raw`'s
    /// position, buttons, modifiers, pointer button and extension record, with `target.target`,
    /// W3C `isPrimary` and `target.extra` flags (`CAPTURE`, `NO_BUBBLE`). Only a `PointerMove`
    /// keeps the coalesced samples (W3C `getCoalescedEvents()` is empty for every other kind).
    /// Norms are attached later by the shared norm stage. Fails only past the batch's `u32` limits.
    pub fn try_push_resolved_pointer(
        &mut self,
        raw: &ValidatedEvent<'_>,
        target: ResolvedPointerTarget,
    ) -> Result<(), EventValidationError> {
        let r = raw.raw();
        let mut payload = r.payload;
        payload[2] = target.pointer_id;
        payload[3] = pointer_word3(raw.pointer_buttons(), target.pointer_type, target.primary);
        payload[4] = 0;
        payload[5] = 0;
        let mut flags = r.flags.without_internal_framing().union(target.extra);
        flags.0 &= !(EventFlags::RAW_POINTER.0
            | EventFlags::TARGET_LOCAL_NORM.0
            | EventFlags::POINTER_EXT.0
            | EventFlags::SCRUB.0);
        let ev = NvEvent::new(NV_TABLE_INTERACTION, raw.surface(), target.target, r.timestamp, target.kind.event_id())
            .with_payload(payload)
            .with_flags(flags);
        match raw.pointer_ext() {
            Some(_) if target.kind == InteractionEvent::PointerMove => {
                self.try_push_raw(ev.with_flags(flags.union(EventFlags::POINTER_EXT)), raw.bytes())
            }
            ext => self.try_push_pointer(ev, ext, &[]),
        }
    }

    /// Pushes an untargeted raw pointer sample (`node = NULL`, [`EventFlags::RAW_POINTER`]) for
    /// the core pointer-resolution stage; `isPrimary` is decided by the core.
    #[inline]
    pub fn push_pointer_raw(&mut self, input: RawPointerInput) {
        let _ = self.try_push_pointer_raw_ext(input, None, &[]);
    }

    /// Pushes a press-drag-release scrub sample ([`EventFlags::SCRUB`]) over `target`
    /// (`input.node` is ignored).
    pub fn push_pointer_scrub(&mut self, input: PointerEventInput, target: Option<ScrubTarget>) {
        let (node, host) = match target {
            Some(ScrubTarget::Node(node)) => (node, 0),
            Some(ScrubTarget::Host(token)) => (NodeId::NULL, token.get()),
            None => (NodeId::NULL, 0),
        };
        let mut ev = NvEvent::pointer(PointerEventInput { node, norm: None, ..input });
        ev.payload[4] = host;
        let _ = self.try_push_raw(ev.with_flags(ev.flags.union(EventFlags::SCRUB)), &[]);
    }

    /// [`Self::push_pointer_raw`] carrying an [`NvPointerExt`] record plus its coalesced samples
    /// (`ext.coalesced_count` is set from `coalesced`).
    pub fn try_push_pointer_raw_ext(
        &mut self,
        input: RawPointerInput,
        ext: Option<NvPointerExt>,
        coalesced: &[NvPointerSample],
    ) -> Result<(), EventValidationError> {
        let ev = NvEvent::pointer(PointerEventInput {
            surface: input.surface,
            node: NodeId::NULL,
            timestamp: input.timestamp,
            event: input.event,
            x: input.x,
            y: input.y,
            pointer_id: input.pointer_id,
            buttons: input.buttons,
            pointer_type: input.pointer_type,
            primary: false,
            flags: input.flags,
            norm: None,
        });
        self.try_push_pointer(ev.with_flags(ev.flags.union(EventFlags::RAW_POINTER)), ext, coalesced)
    }

    /// Pushes pointer record `ev` (see [`NvEvent::pointer`]), with an [`NvPointerExt`] record plus
    /// its coalesced samples in `bytes` when `ext` is set ([`EventFlags::POINTER_EXT`];
    /// `ext.coalesced_count` is set from `coalesced`).
    pub fn try_push_pointer(
        &mut self,
        ev: NvEvent,
        ext: Option<NvPointerExt>,
        coalesced: &[NvPointerSample],
    ) -> Result<(), EventValidationError> {
        let Some(mut rec) = ext else {
            return self.try_push_raw(ev, &[]);
        };
        if coalesced.len() > NV_POINTER_MAX_COALESCED as usize {
            return Err(EventValidationError::InvalidPointerExt { index: self.len() });
        }
        rec.coalesced_count = coalesced.len() as u32;
        let len = NV_POINTER_EXT_SIZE + coalesced.len() * NV_POINTER_SAMPLE_SIZE;
        // Written straight into the arena (no staging buffer), validated there.
        self.try_push_raw_in_place(ev.with_flags(ev.flags.union(EventFlags::POINTER_EXT)), len, |bytes| {
            let (head, samples) = bytes.split_at_mut(NV_POINTER_EXT_SIZE);
            head.copy_from_slice(&rec.to_le_bytes());
            for (chunk, s) in samples.as_chunks_mut::<NV_POINTER_SAMPLE_SIZE>().0.iter_mut().zip(coalesced) {
                chunk.copy_from_slice(&s.to_le_bytes());
            }
        })
    }
}

impl NvEvent {
    /// A pointer event record: payload `[x, y, pointer_id, pointer_word3(..), norm_x, norm_y]`.
    /// A finite `norm` sets [`EventFlags::TARGET_LOCAL_NORM`]; the framing, `RAW_POINTER` and
    /// `POINTER_EXT` bits of `flags` are cleared (the builders set them).
    #[inline]
    pub fn pointer(input: PointerEventInput) -> Self {
        let word3 = pointer_word3(input.buttons, input.pointer_type, input.primary);
        let mut base = input.flags.without_internal_framing();
        base.0 &= !(EventFlags::TARGET_LOCAL_NORM.0 | EventFlags::RAW_POINTER.0 | EventFlags::POINTER_EXT.0);
        let (flags, nx, ny) = match input.norm.filter(|(nx, ny)| nx.is_finite() && ny.is_finite()) {
            Some((nx, ny)) => (base.union(EventFlags::TARGET_LOCAL_NORM), nx.to_bits(), ny.to_bits()),
            None => (base, 0, 0),
        };
        Self::new(NV_TABLE_INTERACTION, input.surface, input.node, input.timestamp, input.event.event_id())
            .with_payload([input.x.to_bits(), input.y.to_bits(), input.pointer_id, word3, nx, ny])
            .with_flags(flags)
    }
}
