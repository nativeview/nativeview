//! Fixed-capacity multi-pointer table with W3C Pointer Events capture semantics.
//!
//! One [`PointerSlot`] per *active* pointer (a pressed mouse button, a pen or touch contact),
//! keyed by `(kind, id)` so ids of different device kinds never collide. The table is a plain
//! array of [`MAX_ACTIVE_POINTERS`] slots: lookups scan at most 10 keys, nothing allocates, and a
//! contact beyond capacity is refused instead of spilling to the heap. Refused keys are remembered
//! in a second fixed array so their later samples are dropped until they end (W3C: nothing
//! follows a `pointercancel`).
//!
//! Capture follows W3C: [`PointerTable::set_capture`] / [`PointerTable::release_capture`] write a
//! *pending* target that [`PointerTable::process_pending_capture`] applies before the pointer's
//! next event (returning the lost / got targets); ending a pointer releases only its own capture.

use nativeview_abi::{
    NodeId, NvPointerCaptureRequest, ReprEnum, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH,
};

use nativeview_abi::ffi::{NV_CAPTURE_CLAIM, NV_CAPTURE_PRESS, NV_CAPTURE_RELEASE};
pub use nativeview_abi::runtime::MAX_ACTIVE_POINTERS;

/// W3C `pointerType` (`NV_POINTER_TYPE_*`; `try_from_u8` rejects unknown codes).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum)]
pub enum PointerType {
    /// Mouse or trackpad pointer (`0`).
    #[default]
    Mouse = 0,
    /// Stylus or pen input device (`1`).
    Pen = 1,
    /// Direct touch finger contact (`2`).
    Touch = 2,
}

const _: () = assert!(
    PointerType::Mouse as u8 == NV_POINTER_TYPE_MOUSE
        && PointerType::Pen as u8 == NV_POINTER_TYPE_PEN
        && PointerType::Touch as u8 == NV_POINTER_TYPE_TOUCH
);

impl PointerType {

    /// Whether the device reports position without contact (drives `:hover`).
    #[inline]
    pub const fn hovers(self) -> bool {
        !matches!(self, Self::Touch)
    }

    /// Direct-manipulation devices implicitly capture their down target (W3C).
    #[inline]
    pub const fn captures_implicitly(self) -> bool {
        !matches!(self, Self::Mouse)
    }
}

/// Identity of one pointer: its device kind plus the host's pointer id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PointerKey {
    /// Physical device class (`Mouse`, `Pen`, or `Touch`).
    pub kind: PointerType,
    /// Host-assigned pointer identifier unique within `kind`.
    pub id: u32,
}

impl PointerKey {
    /// The system mouse (pointer id 1, as every host reports it).
    pub const MOUSE: Self = Self::new(PointerType::Mouse, 1);

    /// Constructs a [`PointerKey`] from device `kind` and host `id`.
    #[inline]
    pub const fn new(kind: PointerType, id: u32) -> Self {
        Self { kind, id }
    }
}

/// An app's W3C `setPointerCapture` (`capture`) / `releasePointerCapture` call, collected during
/// dispatch and applied by the runtime as the pointer's pending capture. A release of
/// `node = NULL` releases whichever node holds the pending capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PointerCaptureRequest {
    /// Target pointer to capture or release.
    pub key: PointerKey,
    /// Target node to capture (or `NodeId::NULL` when releasing any pending capture).
    pub node: NodeId,
    /// `true` for `setPointerCapture`, `false` for `releasePointerCapture`.
    pub capture: bool,
    /// Capture acquired by a gesture after the initial press. Unlike routing on
    /// down, this also retires a pending context menu when capture settles.
    pub after_down: bool,
}

/// The capture requests of one dispatch: the latest per pointer, in request order, inline and
/// bounded by [`MAX_ACTIVE_POINTERS`] (only active pointers can be captured, so a request for an
/// 11th distinct pointer evicts the oldest one, which no table slot could hold anyway).
///
/// The one buffer apps queue into and every applier (runtime, skia-desktop) drains through
/// [`Self::collect`] before borrowing the scene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PointerCaptureRequests {
    reqs: [PointerCaptureRequest; MAX_ACTIVE_POINTERS],
    len: u8,
}

impl PointerCaptureRequests {
    /// Collects every request `drain` emits (e.g. `|sink| app.drain_pointer_capture_requests(sink)`).
    pub fn collect(drain: impl FnOnce(&mut dyn FnMut(PointerCaptureRequest))) -> Self {
        let mut out = Self::default();
        drain(&mut |r| out.push(r));
        out
    }

    /// Returns the number of queued pointer-capture requests.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns `true` when no pointer-capture requests are queued.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The queued requests, oldest first.
    #[inline]
    pub fn as_slice(&self) -> &[PointerCaptureRequest] {
        &self.reqs[..self.len()]
    }

    /// The queued request of `key`.
    #[inline]
    pub fn get(&self, key: PointerKey) -> Option<PointerCaptureRequest> {
        self.as_slice().iter().copied().find(|r| r.key == key)
    }

    /// Queues `r`, replacing `r.key`'s earlier request (evicting the oldest pointer's when full).
    pub fn push(&mut self, r: PointerCaptureRequest) {
        let len = self.len();
        let drop_at = self.as_slice().iter().position(|q| q.key == r.key).or((len == MAX_ACTIVE_POINTERS).then_some(0));
        let len = match drop_at {
            Some(i) => {
                self.reqs.copy_within(i + 1..len, i);
                len - 1
            }
            None => len,
        };
        self.reqs[len] = r;
        self.len = (len + 1) as u8;
    }

    /// Hands every queued request to `sink` (oldest first) and empties the queue.
    pub fn drain(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        let n = core::mem::take(&mut self.len) as usize;
        for &r in &self.reqs[..n] {
            sink(r);
        }
    }
}

impl PointerCaptureRequest {
    /// The C ABI record (`NvPointerApi`).
    #[inline]
    pub const fn to_abi(self) -> NvPointerCaptureRequest {
        NvPointerCaptureRequest {
            node: self.node,
            id: self.key.id,
            kind: self.key.kind.as_u8(),
            capture: if !self.capture {
                NV_CAPTURE_RELEASE
            } else if self.after_down {
                NV_CAPTURE_CLAIM
            } else {
                NV_CAPTURE_PRESS
            },
            _pad: 0,
        }
    }

    /// The request of C ABI record `r` (`None`: unknown pointer type, unknown capture action or nonzero
    /// padding).
    #[inline]
    pub fn from_abi(r: NvPointerCaptureRequest) -> Option<Self> {
        let kind = PointerType::try_from_u8(r.kind)?;
        (r.capture <= NV_CAPTURE_CLAIM && r._pad == 0).then_some(Self {
            key: PointerKey::new(kind, r.id),
            node: r.node,
            capture: r.capture != NV_CAPTURE_RELEASE,
            after_down: r.capture == NV_CAPTURE_CLAIM,
        })
    }
}

/// Why a capture request was refused (W3C `setPointerCapture` exceptions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureError {
    /// The pointer is not active (no pressed button / contact): W3C `NotFoundError`.
    InvalidPointer,
    /// The target is disabled or not connected: W3C `InvalidStateError`.
    InvalidTarget,
}

/// The table is full: the contact was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointerOverflow;

/// Capture targets that changed when a pending capture was processed (`NULL` = none).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaptureTransition {
    /// Node that lost pointer capture (`NodeId::NULL` if none).
    pub lost: NodeId,
    /// Node that gained pointer capture (`NodeId::NULL` if none).
    pub got: NodeId,
}

impl CaptureTransition {
    /// Returns `true` when neither capture loss nor capture gain occurred.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.lost.is_null() && self.got.is_null()
    }
}

/// One active pointer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PointerSlot {
    /// Identity `(kind, id)` of this active pointer.
    pub key: PointerKey,
    /// W3C `isPrimary`, fixed when the pointer became active.
    pub primary: bool,
    /// A modal swallowed the press, or a gesture took the pointer over: its events are dropped
    /// until it ends.
    pub blocked: bool,
    /// A core or host gesture took the pointer over (the app saw `pointercancel`).
    pub consumed: bool,
    /// The pressed pointer buttons the table tracks (bit `b`: pointer button `b`, `0` primary);
    /// the slot lives while any is down.
    pub buttons: u16,
    /// Button that started this pointer slot (`0` primary, `2` secondary, etc.).
    pub down_button: u8,
    /// More than one button was pressed during this pointer's lifetime (chorded).
    pub chorded: bool,
    /// Non-owning button downs consumed while cancelling a held-secondary menu scrub (cleared on
    /// release so only those consumed buttons suppress orphan `PointerUp`).
    pub scrub_consumed_buttons: u16,
    /// `true` when this pointer's held-secondary menu scrub was cancelled by a chorded button.
    pub scrub_chorded: bool,
    /// Hit target of the down (the press target; `NULL` when nothing was hit).
    pub down_target: NodeId,
    /// Deepest painted node under the down point (preserves nested non-listening triggers).
    pub down_painted: NodeId,
    /// Hit target of the latest uncaptured sample (per-pointer enter / leave).
    pub last_target: NodeId,
    /// Current capture target (`NULL` = none).
    pub capture: NodeId,
    /// Pending capture target applied before the pointer's next event.
    pub pending_capture: NodeId,
    /// The pending target holds an explicit claim (declarative or app-requested).
    pub claimed: bool,
    /// A capture target pruned (disconnected / disabled) since the pointer's last sample: it is
    /// owed a `LostPointerCapture` ([`PointerTable::take_lost`]).
    pub lost: NodeId,
    /// Surface-space `[x, y]` position where the pointer first went down.
    pub down_xy: [f32; 2],
    /// Most recently observed surface-space `[x, y]` position.
    pub last_xy: [f32; 2],
    /// Timestamp when the pointer first went down.
    pub down_ts: TimestampUs,
}

/// Fixed-capacity active pointer table (see the module docs).
#[derive(Debug, Clone, Default)]
pub struct PointerTable {
    slots: [PointerSlot; MAX_ACTIVE_POINTERS],
    /// Bit `i` set: `slots[i]` is live.
    live: u16,
    /// Settings-imposed capacity (`<= MAX_ACTIVE_POINTERS`; `0` = full capacity).
    limit: u8,
    /// Keys refused while the table was full (dropped until they end).
    refused: [PointerKey; MAX_ACTIVE_POINTERS],
    /// Bit `i` set: `refused[i]` is live.
    refused_live: u16,
    /// The refused entry a full refused set overwrites next (oldest first).
    refused_evict: u8,
}

/// The pointer-button bit of `button` (buttons beyond 15 share the top bit).
#[inline]
pub const fn button_bit(button: u8) -> u16 {
    1 << if button < 16 { button } else { 15 }
}

const _: () = assert!(MAX_ACTIVE_POINTERS <= u16::BITS as usize);

impl PointerTable {
    /// Returns the number of currently active pointer slots.
    #[inline]
    pub const fn len(&self) -> usize {
        self.live.count_ones() as usize
    }

    /// Returns `true` when no pointers are currently active.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Caps simultaneously tracked pointers (`1..=MAX_ACTIVE_POINTERS`); live slots stay.
    #[inline]
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.clamp(1, MAX_ACTIVE_POINTERS) as u8;
    }

    #[inline]
    fn capacity(&self) -> usize {
        if self.limit == 0 { MAX_ACTIVE_POINTERS } else { self.limit as usize }
    }

    #[inline]
    fn index_of(&self, key: PointerKey) -> Option<usize> {
        (0..MAX_ACTIVE_POINTERS).find(|&i| self.live & (1 << i) != 0 && self.slots[i].key == key)
    }

    /// Borrows the active slot for `key`, if present.
    #[inline]
    pub fn get(&self, key: PointerKey) -> Option<&PointerSlot> {
        self.index_of(key).map(|i| &self.slots[i])
    }

    /// Mutably borrows the active slot for `key`, if present.
    #[inline]
    pub fn get_mut(&mut self, key: PointerKey) -> Option<&mut PointerSlot> {
        self.index_of(key).map(|i| &mut self.slots[i])
    }

    /// Live slots in slot order.
    pub fn iter(&self) -> impl Iterator<Item = &PointerSlot> {
        (0..MAX_ACTIVE_POINTERS).filter(|&i| self.live & (1 << i) != 0).map(|i| &self.slots[i])
    }

    /// The first active primary slot.
    pub fn primary(&self) -> Option<&PointerSlot> {
        self.iter().find(|s| s.primary)
    }

    /// W3C primary rule: the mouse is always primary; a pen or touch contact is primary when no
    /// other pointer of its kind is active.
    pub fn would_be_primary(&self, key: PointerKey) -> bool {
        if let Some(slot) = self.get(key) {
            return slot.primary;
        }
        key.kind == PointerType::Mouse || !self.iter().any(|s| s.key.kind == key.kind)
    }

    /// Presses `button` of `key` on `target`: activates `key`, or starts a new press on its live
    /// slot (another button is held; capture and `blocked` stay). A full table refuses a new key
    /// and remembers it ([`Self::is_refused`]). Callers end a slot whose `button` is already down
    /// (a lost release) before pressing it again.
    pub fn begin(
        &mut self,
        key: PointerKey,
        button: u8,
        at: [f32; 2],
        ts: TimestampUs,
        target: NodeId,
    ) -> Result<&mut PointerSlot, PointerOverflow> {
        let (i, existed) = match self.index_of(key) {
            Some(i) => (i, true),
            None => {
                let free = (0..MAX_ACTIVE_POINTERS).find(|&i| self.live & (1 << i) == 0);
                let Some(i) = free.filter(|_| self.len() < self.capacity()) else {
                    self.refuse(key);
                    return Err(PointerOverflow);
                };
                let primary = self.would_be_primary(key);
                self.live |= 1 << i;
                self.slots[i] = PointerSlot { key, primary, down_button: button, ..PointerSlot::default() };
                (i, false)
            }
        };
        let slot = &mut self.slots[i];
        if existed {
            slot.chorded = true;
        }
        slot.buttons |= button_bit(button);
        slot.down_target = target;
        slot.last_target = target;
        slot.down_xy = at;
        slot.last_xy = at;
        slot.down_ts = ts;
        Ok(slot)
    }

    /// Releases `button` of `key`, returning the buttons still held (`None`: not active).
    pub fn release_button(&mut self, key: PointerKey, button: u8) -> Option<u16> {
        let slot = self.get_mut(key)?;
        slot.buttons &= !button_bit(button);
        Some(slot.buttons)
    }

    /// Ends `key`, returning its final slot.
    pub fn end(&mut self, key: PointerKey) -> Option<PointerSlot> {
        let i = self.index_of(key)?;
        self.live &= !(1 << i);
        Some(core::mem::take(&mut self.slots[i]))
    }

    /// Whether `key` was refused (table full) and has not ended since.
    #[inline]
    pub fn is_refused(&self, key: PointerKey) -> bool {
        self.refused_index(key).is_some()
    }

    /// Forgets `key`'s refusal (its release or cancel ended it); returns whether it was refused.
    pub fn end_refused(&mut self, key: PointerKey) -> bool {
        let Some(i) = self.refused_index(key) else {
            return false;
        };
        self.refused_live &= !(1 << i);
        true
    }

    #[inline]
    fn refused_index(&self, key: PointerKey) -> Option<usize> {
        (0..MAX_ACTIVE_POINTERS).find(|&i| self.refused_live & (1 << i) != 0 && self.refused[i] == key)
    }

    /// Remembers refused `key`; a full refused set forgets its oldest entry.
    fn refuse(&mut self, key: PointerKey) {
        if self.is_refused(key) {
            return;
        }
        let i = match (0..MAX_ACTIVE_POINTERS).find(|&i| self.refused_live & (1 << i) == 0) {
            Some(i) => i,
            None => {
                let i = self.refused_evict as usize;
                self.refused_evict = ((i + 1) % MAX_ACTIVE_POINTERS) as u8;
                i
            }
        };
        self.refused[i] = key;
        self.refused_live |= 1 << i;
    }

    /// Captures `key` to `node` immediately (implicit / declarative capture at down).
    pub fn capture_now(&mut self, key: PointerKey, node: NodeId, claimed: bool) -> Result<(), CaptureError> {
        let slot = self.get_mut(key).ok_or(CaptureError::InvalidPointer)?;
        slot.capture = node;
        slot.pending_capture = node;
        slot.claimed = claimed && !node.is_null();
        Ok(())
    }

    /// W3C `setPointerCapture`: sets `key`'s pending capture target (`node` must be valid for
    /// the caller, see [`CaptureError::InvalidTarget`]).
    pub fn set_capture(&mut self, key: PointerKey, node: NodeId) -> Result<(), CaptureError> {
        if node.is_null() {
            return Err(CaptureError::InvalidTarget);
        }
        let slot = self.get_mut(key).ok_or(CaptureError::InvalidPointer)?;
        slot.pending_capture = node;
        slot.claimed = true;
        Ok(())
    }

    /// W3C `releasePointerCapture`: clears `key`'s pending capture when `node` holds it (or any
    /// node when `node` is `NULL`).
    pub fn release_capture(&mut self, key: PointerKey, node: NodeId) -> Result<(), CaptureError> {
        let slot = self.get_mut(key).ok_or(CaptureError::InvalidPointer)?;
        if node.is_null() || slot.pending_capture == node {
            slot.pending_capture = NodeId::NULL;
            slot.claimed = false;
        }
        Ok(())
    }

    /// W3C `hasPointerCapture`: `node` is `key`'s pending capture target.
    #[inline]
    pub fn has_capture(&self, key: PointerKey, node: NodeId) -> bool {
        !node.is_null() && self.get(key).is_some_and(|s| s.pending_capture == node)
    }

    /// Current capture target of `key`.
    #[inline]
    pub fn capture_of(&self, key: PointerKey) -> Option<NodeId> {
        self.get(key).map(|s| s.capture).filter(|n| !n.is_null())
    }

    /// Applies `key`'s pending capture; an app request (anything but the implicit target)
    /// becomes a claim.
    pub fn process_pending_capture(&mut self, key: PointerKey) -> CaptureTransition {
        let Some(slot) = self.get_mut(key) else {
            return CaptureTransition::default();
        };
        if slot.pending_capture == slot.capture {
            return CaptureTransition::default();
        }
        let t = CaptureTransition { lost: slot.capture, got: slot.pending_capture };
        slot.capture = slot.pending_capture;
        slot.claimed = !slot.capture.is_null();
        t
    }

    /// Drops capture (current and pending) on every slot where `drop(node)` holds; returns
    /// whether anything changed. A dropped current capture is remembered as the slot's
    /// [`PointerSlot::lost`].
    pub fn prune_captures(&mut self, mut drop: impl FnMut(NodeId) -> bool) -> bool {
        let mut changed = false;
        for i in 0..MAX_ACTIVE_POINTERS {
            if self.live & (1 << i) != 0 {
                changed |= Self::prune_slot(&mut self.slots[i], &mut drop);
            }
        }
        changed
    }

    /// [`Self::prune_captures`] for `key` only.
    pub fn prune_capture_of(&mut self, key: PointerKey, mut drop: impl FnMut(NodeId) -> bool) -> bool {
        self.get_mut(key).is_some_and(|s| Self::prune_slot(s, &mut drop))
    }

    fn prune_slot(s: &mut PointerSlot, drop: &mut impl FnMut(NodeId) -> bool) -> bool {
        let current = !s.capture.is_null() && drop(s.capture);
        let pending = if s.pending_capture == s.capture {
            current
        } else {
            !s.pending_capture.is_null() && drop(s.pending_capture)
        };
        if current {
            if s.lost.is_null() {
                s.lost = s.capture;
            }
            s.capture = NodeId::NULL;
        }
        // The claim belongs to the pending target. A transfer can outlive its old owner.
        if pending {
            s.pending_capture = NodeId::NULL;
            s.claimed = false;
        }
        current || pending
    }

    /// Takes the pruned capture target `key` is owed a `LostPointerCapture` for.
    pub fn take_lost(&mut self, key: PointerKey) -> Option<NodeId> {
        let lost = core::mem::take(&mut self.get_mut(key)?.lost);
        (!lost.is_null()).then_some(lost)
    }

    /// Ends every slot and refusal.
    #[inline]
    pub fn clear(&mut self) {
        self.live = 0;
        self.refused_live = 0;
    }

    /// Keys of every live slot (copied out so callers can mutate while iterating).
    pub fn keys(&self) -> ([PointerKey; MAX_ACTIVE_POINTERS], usize) {
        let mut out = [PointerKey::default(); MAX_ACTIVE_POINTERS];
        let mut n = 0;
        for s in self.iter() {
            out[n] = s.key;
            n += 1;
        }
        (out, n)
    }
}
