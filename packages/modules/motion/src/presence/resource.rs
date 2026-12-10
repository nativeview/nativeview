//! The `nv.res.presence` flat resource ([`PresenceMotion`]) on [`crate::Motion`]: a node's enter
//! spec, exit preset, and the [`ExitToken`] set while [`crate::Presence`] removes it.

use core::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, NodeId, NodeStore, TxCore, ValidatedWords};

use crate::pose::{decode_pose, encode_pose, validate_pose_words, MotionPose, POSE_WORDS};
use crate::table::{
    decode_transition_words, encode_transition_words, write_motion_field, Motion, MotionField,
    TransitionSpec, TRANSITION_STRIDE,
};

const HAS_ENTER: u32 = 1 << 0;
const HAS_EXIT: u32 = 1 << 1;
const EXITING: u32 = 1 << 2;
const FLAG_MASK: u32 = HAS_ENTER | HAS_EXIT | EXITING;
const ENTER: usize = 3;
const EXIT_SPEC: usize = ENTER + TRANSITION_STRIDE;
const EXIT_POSE: usize = EXIT_SPEC + TRANSITION_STRIDE;
/// `[flags, token_lo, token_hi, enter_spec(7), exit_spec(7), exit_pose(13)]`.
const PRESENCE_WORDS: usize = EXIT_POSE + POSE_WORDS;

/// Identifier of one exit request, unique across the images loaded in a process and across their
/// reloads.
///
/// Motion backends report the end of the exit with [`crate::settle_exit`]; a cancelled or
/// replaced exit gets a fresh token, so late reports for an old one are ignored. The high 32 bits
/// are a per-image salt, so a settled-exit event broadcast from `libnv_motion` never matches a
/// token of another app image (or of the previous generation of a hot-reloaded one).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExitToken(NonZeroU64);

/// Next token of this image; `0` until the first [`ExitToken::next`] seeds it with the salt.
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(0);

/// Per-image salt in the high 32 bits: this image's address of [`NEXT_TOKEN`] mixed with the
/// wall clock (a reloaded image may land at the same address).
fn image_salt() -> u64 {
    let addr = (&raw const NEXT_TOKEN) as usize as u64;
    #[cfg(not(target_arch = "wasm32"))]
    let clock = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    #[cfg(target_arch = "wasm32")]
    let clock = 0u64;
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&addr.to_le_bytes());
    bytes[8..].copy_from_slice(&clock.to_le_bytes());
    // Never zero: every token of this image carries the salt.
    u64::from((nativeview_abi::xxh64(&bytes, 0) as u32).max(1)) << 32
}

impl ExitToken {
    /// Allocates the next token (increasing within one image).
    #[inline]
    pub fn next() -> Self {
        if NEXT_TOKEN.load(Ordering::Relaxed) == 0 {
            let _ = NEXT_TOKEN.compare_exchange(0, image_salt() | 1, Ordering::Relaxed, Ordering::Relaxed);
        }
        let raw = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        Self(NonZeroU64::new(raw).unwrap_or(NonZeroU64::MIN))
    }

    /// Raw token value (never `0`).
    #[inline]
    pub const fn get(self) -> u64 {
        self.0.get()
    }

    /// Rebuilds a token from [`Self::get`] (`None` for `0`).
    #[inline]
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(v) => Some(Self(v)),
            None => None,
        }
    }
}

/// A node's enter/exit presence motion (`nv.res.presence` on [`Motion`]).
///
/// Written by the `.entering(...)` / `.exiting(...)` modifiers and by [`crate::Presence`]; read by
/// every motion backend:
///
/// - `enter` animates the node's [`crate::StartingPose`] entry (instead of its
///   [`crate::Transitions`]) and its return to the authored values when an exit is interrupted.
/// - `exit` is the pose the node animates to while `exiting` is set. With `exiting` set and no
///   `exit`, the exit is a keyframe animation on the node's [`crate::Animations`] and backends wait
///   for it to finish.
/// - `exiting` is set while the node is being removed. Once the exit settles (or immediately when
///   nothing animates, e.g. under reduced motion), backends call [`crate::settle_exit`] and keep
///   presenting the exited values until the node is removed. Clearing it returns the node to its
///   authored values from wherever the exit currently is, keeping spring velocity.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PresenceMotion {
    /// Spec for the mount entry and for returning from an interrupted exit.
    pub enter: Option<TransitionSpec>,
    /// Exit pose and the spec animating every channel toward it.
    pub exit: Option<(MotionPose, TransitionSpec)>,
    /// Set while the node is exiting.
    pub exiting: Option<ExitToken>,
}

impl PresenceMotion {
    /// Whether no field is set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.enter.is_none() && self.exit.is_none() && self.exiting.is_none()
    }

    /// Spec governing the return from an interrupted exit: `enter`, else the exit spec.
    #[inline]
    pub fn return_spec(&self) -> Option<TransitionSpec> {
        self.enter.or(self.exit.map(|(_, spec)| spec))
    }

    /// Decodes native-endian resource payload `bytes` (C-ABI commit views), or `None` when they
    /// are not valid [`PresenceMotion`] words.
    pub fn decode_bytes(bytes: &[u8]) -> Option<Self> {
        let (chunks, rest) = bytes.as_chunks::<4>();
        if !rest.is_empty() || chunks.len() != PRESENCE_WORDS {
            return None;
        }
        let w: [u32; PRESENCE_WORDS] = core::array::from_fn(|i| u32::from_ne_bytes(chunks[i]));
        Self::validate(&w).then(|| PresenceMotionView(&w).get())
    }
}

/// Zero-copy view over validated [`PresenceMotion`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceMotionView<'a>(&'a [u32]);

impl PresenceMotionView<'_> {
    /// Decodes the resource.
    pub fn get(self) -> PresenceMotion {
        let w = self.0;
        let spec_at = |at: usize| decode_transition_words(core::array::from_fn(|i| w[at + i]));
        PresenceMotion {
            enter: if w[0] & HAS_ENTER != 0 { spec_at(ENTER) } else { None },
            exit: if w[0] & HAS_EXIT != 0 {
                spec_at(EXIT_SPEC).map(|spec| (decode_pose(&w[EXIT_POSE..]), spec))
            } else {
                None
            },
            exiting: if w[0] & EXITING != 0 { self.token() } else { None },
        }
    }

    /// The exit token, when the node is exiting.
    #[inline]
    pub fn token(self) -> Option<ExitToken> {
        let raw = u64::from(self.0[1]) | (u64::from(self.0[2]) << 32);
        if self.0[0] & EXITING != 0 { ExitToken::from_raw(raw) } else { None }
    }
}

impl FlatResource for PresenceMotion {
    const KIND: Key64 = Key64::of("nv.res.presence");
    type View<'a> = PresenceMotionView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        let flag = |set: bool, bit: u32| if set { bit } else { 0 };
        let flags = flag(self.enter.is_some(), HAS_ENTER)
            | flag(self.exit.is_some(), HAS_EXIT)
            | flag(self.exiting.is_some(), EXITING);
        let token = self.exiting.map_or(0, ExitToken::get);
        out.extend_from_slice(&[flags, token as u32, (token >> 32) as u32]);
        let none = [0u32; TRANSITION_STRIDE];
        out.extend_from_slice(&self.enter.as_ref().map_or(none, encode_transition_words));
        out.extend_from_slice(&self.exit.as_ref().map_or(none, |(_, s)| encode_transition_words(s)));
        out.extend_from_slice(&self.exit.map_or([0; POSE_WORDS], |(p, _)| encode_pose(&p)));
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() != PRESENCE_WORDS || words[0] == 0 || words[0] & !FLAG_MASK != 0 {
            return false;
        }
        let spec_ok = |flag: u32, at: usize| {
            let w: [u32; TRANSITION_STRIDE] = core::array::from_fn(|i| words[at + i]);
            if words[0] & flag != 0 { decode_transition_words(w).is_some() } else { w == [0; TRANSITION_STRIDE] }
        };
        let token_ok = (words[0] & EXITING != 0) == (words[1] != 0 || words[2] != 0);
        let pose = &words[EXIT_POSE..];
        let pose_ok = if words[0] & HAS_EXIT != 0 { validate_pose_words(pose) } else { pose == [0; POSE_WORDS] };
        token_ok && spec_ok(HAS_ENTER, ENTER) && spec_ok(HAS_EXIT, EXIT_SPEC) && pose_ok
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> PresenceMotionView<'_> {
        PresenceMotionView(words.as_slice())
    }
}

/// `node`'s [`PresenceMotion`] (`None` without one).
pub fn read_presence_motion(store: &NodeStore, node: NodeId) -> Option<PresenceMotion> {
    let row = store.try_row::<Motion>(node)?;
    store.resource::<PresenceMotion>(row.presence()).map(PresenceMotionView::get)
}

/// Sets `node`'s [`PresenceMotion`] (an empty value clears it), keeping every other [`Motion`]
/// field and detaching the row once all fields are empty.
pub fn write_presence_motion(tx: &mut TxCore<'_>, node: NodeId, presence: PresenceMotion) {
    let res = (!presence.is_empty()).then_some(presence);
    write_motion_field(tx, node, MotionField::Presence, res.is_some(), |m| {
        m.presence(res.as_ref());
    });
}

/// Applies `edit` to `node`'s current [`PresenceMotion`] and writes the result when it changed.
pub fn update_presence_motion(tx: &mut TxCore<'_>, node: NodeId, edit: impl FnOnce(&mut PresenceMotion)) {
    let prev = read_presence_motion(tx.store(), node).unwrap_or_default();
    let mut next = prev;
    edit(&mut next);
    if next != prev {
        write_presence_motion(tx, node, next);
    }
}
