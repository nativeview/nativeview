//! The `nv.res.presence` flat resource ([`PresenceMotion`]) on [`crate::Motion`]: a node's enter
//! spec, exit preset, and the [`ExitToken`] set while [`crate::Presence`] removes it.

use core::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, NodeId, NodeStore, TxCore, ValidatedWords};

use crate::pose::{decode_pose, encode_pose, validate_pose_words, MotionPose, POSE_WORDS};
use crate::table::{write_motion_field, Motion, MotionField, TransitionSpec, TRANSITION_STRIDE};
use crate::table_linear::{
    decode_transition_words_bytes_pooled, decode_transition_words_pooled,
    encode_transition_words_pooled, validate_transition_words_pooled, LinearStopPoolValidator,
    LinearStopPoolWriter,
};

const HAS_ENTER: u32 = 1 << 0;
const HAS_EXIT: u32 = 1 << 1;
const EXITING: u32 = 1 << 2;
const POP_PINNED: u32 = 1 << 3;
const FLAG_MASK: u32 = HAS_ENTER | HAS_EXIT | EXITING | POP_PINNED;
const ENTER: usize = 3;
const EXIT_SPEC: usize = ENTER + TRANSITION_STRIDE;
const EXIT_POSE: usize = EXIT_SPEC + TRANSITION_STRIDE;
/// `[flags, token_lo, token_hi, enter_spec(7), exit_spec(7), exit_pose(23)]`.
const PRESENCE_WORDS: usize = EXIT_POSE + POSE_WORDS;

/// Identifier of one exit request.
///
/// Motion backends report the end of the exit with [`crate::settle_exit`]; a cancelled or
/// replaced exit gets a fresh token, so late reports for an old one are ignored.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExitToken(NonZeroU64);

/// Next token of this image.
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

impl ExitToken {
    /// Allocates the next token (increasing within one image).
    #[inline]
    pub fn next() -> Self {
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
/// Written by the `.entering(...)` / `.exiting(...)` modifiers and by `Presence`; read by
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
    /// Set on exiting child roots of a `PresenceMode::PopLayout` group so DOM/native backends can
    /// take the element out of flow at its exact pre-exit, transform-free layout geometry.
    pub pop_pinned: bool,
}

impl PresenceMotion {
    /// Whether no field is set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.enter.is_none() && self.exit.is_none() && self.exiting.is_none() && !self.pop_pinned
    }

    /// Spec governing the return from an interrupted exit: `enter`, else the exit spec.
    #[inline]
    pub fn return_spec(&self) -> Option<TransitionSpec> {
        self.enter.or(self.exit.map(|(_, spec)| spec))
    }

    /// Decodes native-endian resource payload `bytes` (C-ABI commit views) with zero heap
    /// allocations on steady-state payloads, or `None` when invalid.
    pub fn decode_bytes(bytes: &[u8]) -> Option<Self> {
        let (chunks, rest) = bytes.as_chunks::<4>();
        if !rest.is_empty() || chunks.len() < PRESENCE_WORDS {
            return None;
        }
        let w: [u32; PRESENCE_WORDS] = core::array::from_fn(|i| u32::from_ne_bytes(chunks[i]));
        let pool_bytes = &bytes[PRESENCE_WORDS * 4..];
        let mut validator = LinearStopPoolValidator::from_ne_bytes(pool_bytes)?;
        if !validate_presence_header(&w, &mut validator) || !validator.finish() {
            return None;
        }
        let spec_at = |at: usize| {
            decode_transition_words_bytes_pooled(core::array::from_fn(|i| w[at + i]), pool_bytes)
        };
        let enter = if w[0] & HAS_ENTER != 0 { Some(spec_at(ENTER)?) } else { None };
        let exit = if w[0] & HAS_EXIT != 0 {
            Some((decode_pose(&w[EXIT_POSE..PRESENCE_WORDS]), spec_at(EXIT_SPEC)?))
        } else {
            None
        };
        let exiting = if w[0] & EXITING != 0 {
            ExitToken::from_raw(u64::from(w[1]) | (u64::from(w[2]) << 32))
        } else {
            None
        };
        Some(Self {
            enter,
            exit,
            exiting,
            pop_pinned: w[0] & POP_PINNED != 0,
        })
    }
}

/// Zero-copy view over validated [`PresenceMotion`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceMotionView<'a>(&'a [u32]);

impl PresenceMotionView<'_> {
    /// Decodes the resource.
    pub fn get(self) -> PresenceMotion {
        let w = self.0;
        let pool = w.get(PRESENCE_WORDS..).unwrap_or(&[]);
        let spec_at = |at: usize| {
            decode_transition_words_pooled(core::array::from_fn(|i| w[at + i]), pool)
        };
        PresenceMotion {
            enter: if w[0] & HAS_ENTER != 0 { spec_at(ENTER) } else { None },
            exit: if w[0] & HAS_EXIT != 0 {
                spec_at(EXIT_SPEC).map(|spec| (decode_pose(&w[EXIT_POSE..PRESENCE_WORDS]), spec))
            } else {
                None
            },
            exiting: if w[0] & EXITING != 0 { self.token() } else { None },
            pop_pinned: w[0] & POP_PINNED != 0,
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
            | flag(self.exiting.is_some(), EXITING)
            | flag(self.pop_pinned, POP_PINNED);
        let token = self.exiting.map_or(0, ExitToken::get);
        out.extend_from_slice(&[flags, token as u32, (token >> 32) as u32]);
        let mut pool = LinearStopPoolWriter::new();
        let none = [0u32; TRANSITION_STRIDE];
        let enter_w = self
            .enter
            .as_ref()
            .map_or(none, |s| encode_transition_words_pooled(s, &mut pool));
        let exit_w = self
            .exit
            .as_ref()
            .map_or(none, |(_, s)| encode_transition_words_pooled(s, &mut pool));
        out.extend_from_slice(&enter_w);
        out.extend_from_slice(&exit_w);
        out.extend_from_slice(&self.exit.map_or([0; POSE_WORDS], |(p, _)| encode_pose(&p)));
        if !pool.is_empty() {
            out.extend_from_slice(pool.words());
        }
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(header) = words
            .get(..PRESENCE_WORDS)
            .and_then(|s| <&[u32; PRESENCE_WORDS]>::try_from(s).ok())
        else {
            return false;
        };
        let Some(mut validator) = LinearStopPoolValidator::new(&words[PRESENCE_WORDS..]) else {
            return false;
        };
        validate_presence_header(header, &mut validator) && validator.finish()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> PresenceMotionView<'_> {
        PresenceMotionView(words.as_slice())
    }
}

fn validate_presence_header(
    words: &[u32; PRESENCE_WORDS],
    validator: &mut LinearStopPoolValidator<'_>,
) -> bool {
    if words[0] == 0 || words[0] & !FLAG_MASK != 0 {
        return false;
    }
    let mut spec_ok = |flag: u32, at: usize| {
        let w: [u32; TRANSITION_STRIDE] = core::array::from_fn(|i| words[at + i]);
        if words[0] & flag != 0 {
            validate_transition_words_pooled(w, validator)
        } else {
            w == [0; TRANSITION_STRIDE]
        }
    };
    let token_ok = (words[0] & EXITING != 0) == (words[1] != 0 || words[2] != 0);
    let pose = &words[EXIT_POSE..PRESENCE_WORDS];
    let pose_ok = if words[0] & HAS_EXIT != 0 {
        validate_pose_words(pose)
    } else {
        pose == [0; POSE_WORDS]
    };
    token_ok && spec_ok(HAS_ENTER, ENTER) && spec_ok(HAS_EXIT, EXIT_SPEC) && pose_ok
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
