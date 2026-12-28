//! Multi-key chord sequences (`g` then `p`), shortcut metadata (`group`, `label`, `alternatives`),
//! subtree scoping (`within`, `capture`), and live introspection ([`ActiveShortcutInfo`]) with
//! zero-allocation steady-state dispatch.

use std::borrow::Cow;

use nativeview_abi::{DurationMs, NodeId};

use crate::keys::{ModFlags, NamedShortcutKey, PlatformKeyStyle};
use crate::registry::{PackedShortcutRule, ShortcutId, ShortcutInput, ShortcutScopeId, ShortcutSpec};

/// Maximum number of sequential keystrokes in a single chord (e.g. `g` then `p`).
pub const MAX_CHORD_STEPS: usize = 4;

/// Default chord timeout in milliseconds before an incomplete prefix resets automatically.
pub const DEFAULT_CHORD_TIMEOUT_MS: u32 = 1_000;

/// Fixed-capacity `Copy` key sequence representing either a single shortcut (`len == 1`) or a
/// multi-key chord (`len == 2..=MAX_CHORD_STEPS`, e.g. `g` then `p`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutSequence {
    steps: [ShortcutSpec; MAX_CHORD_STEPS],
    len: u8,
    timeout_ms: DurationMs,
}

impl ShortcutSequence {
    /// Creates a single-key sequence from `spec`.
    #[inline]
    pub const fn single(spec: ShortcutSpec) -> Self {
        let placeholder = ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape);
        Self {
            steps: [spec, placeholder, placeholder, placeholder],
            len: 1,
            timeout_ms: DurationMs(DEFAULT_CHORD_TIMEOUT_MS),
        }
    }

    /// Appends another keystroke step to this sequence (forming a chord such as `g` then `p`).
    /// Steps beyond [`MAX_CHORD_STEPS`] are ignored in release builds (`debug_assert`ed in debug).
    #[inline]
    pub const fn then(mut self, next: ShortcutSpec) -> Self {
        let idx = self.len as usize;
        debug_assert!(idx < MAX_CHORD_STEPS, "chord exceeds MAX_CHORD_STEPS");
        if idx < MAX_CHORD_STEPS {
            self.steps[idx] = next;
            self.len += 1;
        }
        self
    }

    /// Sets the timeout window (in milliseconds) allowed between consecutive steps of a chord.
    #[inline]
    pub const fn timeout_ms(mut self, ms: u32) -> Self {
        self.timeout_ms = DurationMs(ms);
        self
    }

    /// Returns the number of steps (`1..=MAX_CHORD_STEPS`).
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns `true` when this sequence has zero steps (always `false` for constructed sequences).
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns `true` when this sequence is a multi-key chord (`len > 1`).
    #[inline]
    pub const fn is_chord(&self) -> bool {
        self.len > 1
    }

    /// Returns the active slice of [`ShortcutSpec`] steps.
    #[inline]
    pub fn steps(&self) -> &[ShortcutSpec] {
        &self.steps[..self.len as usize]
    }

    /// Returns the chord timeout window in milliseconds.
    #[inline]
    pub const fn chord_timeout_ms(&self) -> u32 {
        self.timeout_ms.raw()
    }

    /// Packs this sequence into a zero-alloc [`PackedChord`].
    #[inline]
    pub const fn pack(&self) -> PackedChord {
        let mut rules = [self.steps[0].pack(); MAX_CHORD_STEPS];
        let mut i = 1;
        while i < MAX_CHORD_STEPS {
            rules[i] = self.steps[i].pack();
            i += 1;
        }
        PackedChord {
            rules,
            len: self.len,
            timeout_ms: self.timeout_ms,
        }
    }

    /// Formats this sequence into `out` (joining chord steps with `" then "`).
    pub fn format_into(&self, platform: PlatformKeyStyle, out: &mut String) {
        for (i, step) in self.steps().iter().enumerate() {
            if i > 0 {
                out.push_str(" then ");
            }
            step.format_into(platform, out);
        }
    }
}

impl From<ShortcutSpec> for ShortcutSequence {
    #[inline]
    fn from(spec: ShortcutSpec) -> Self {
        Self::single(spec)
    }
}

/// Compact `Copy` packed representation of a single rule or chord (`<= MAX_CHORD_STEPS` rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PackedChord {
    pub(crate) rules: [PackedShortcutRule; MAX_CHORD_STEPS],
    pub(crate) len: u8,
    pub(crate) timeout_ms: DurationMs,
}

impl PackedChord {
    #[inline]
    pub(crate) const fn len(self) -> usize {
        self.len as usize
    }

    #[inline]
    pub(crate) const fn is_single(self) -> bool {
        self.len == 1
    }

    #[inline]
    pub(crate) const fn first(self) -> PackedShortcutRule {
        self.rules[0]
    }

    #[inline]
    pub(crate) fn unpack(self) -> Option<ShortcutSequence> {
        let first = self.rules[0].unpack()?;
        let mut seq = ShortcutSequence::single(first).timeout_ms(self.timeout_ms.raw());
        for rule in self.rules.iter().take(self.len as usize).skip(1) {
            seq = seq.then(rule.unpack()?);
        }
        Some(seq)
    }
}

/// Declarative registration with metadata (`group`, `label`, `alternatives`), optional `capture`
/// phase priority, optional `within` subtree guard, and single-key or multi-key chord trigger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutRegistration {
    /// Primary key or chord trigger.
    pub primary: ShortcutSequence,
    /// Optional alternative triggers invoking the same command (e.g. `Cmd+K` and `/`).
    pub alternatives: Vec<ShortcutSequence>,
    /// Logical category/group label for help overlays & command palettes (e.g. `"Navigation"`).
    pub group: Cow<'static, str>,
    /// Human-readable command label for help overlays & introspection (e.g. `"Go to Projects"`).
    pub label: Cow<'static, str>,
    /// When `true`, evaluated in the capture pass before non-capture bindings.
    pub capture: bool,
    /// When `Some(root)`, fires only when the event target resides inside `root`'s subtree.
    pub within: Option<NodeId>,
}

impl ShortcutRegistration {
    /// Creates a registration from a [`ShortcutSpec`] or [`ShortcutSequence`].
    #[inline]
    pub fn new(primary: impl Into<ShortcutSequence>) -> Self {
        Self {
            primary: primary.into(),
            alternatives: Vec::new(),
            group: Cow::Borrowed(""),
            label: Cow::Borrowed(""),
            capture: false,
            within: None,
        }
    }

    /// Sets the logical group/category name for introspection.
    #[inline]
    pub fn group(mut self, group: impl Into<Cow<'static, str>>) -> Self {
        self.group = group.into();
        self
    }

    /// Sets the human-readable command label for introspection.
    #[inline]
    pub fn label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.label = label.into();
        self
    }

    /// Adds an alternative key or chord trigger for this command.
    #[inline]
    pub fn alternative(mut self, alt: impl Into<ShortcutSequence>) -> Self {
        self.alternatives.push(alt.into());
        self
    }

    /// Marks whether this binding runs in the capture pass before regular bindings.
    #[inline]
    pub fn capture(mut self, enabled: bool) -> Self {
        self.capture = enabled;
        self
    }

    /// Guards this binding so it only fires when the event target is inside `root`'s subtree.
    #[inline]
    pub fn within(mut self, root: Option<NodeId>) -> Self {
        self.within = root;
        self
    }
}

impl From<ShortcutSpec> for ShortcutRegistration {
    #[inline]
    fn from(spec: ShortcutSpec) -> Self {
        Self::new(spec)
    }
}

impl From<ShortcutSequence> for ShortcutRegistration {
    #[inline]
    fn from(seq: ShortcutSequence) -> Self {
        Self::new(seq)
    }
}

/// Live introspection snapshot of one active reachable shortcut binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveShortcutInfo {
    /// Registered binding handle.
    pub id: ShortcutId,
    /// Owning scope handle.
    pub scope: ShortcutScopeId,
    /// Scope dispatch priority.
    pub priority: i16,
    /// Primary key or chord sequence.
    pub primary: ShortcutSequence,
    /// Alternative key or chord sequences.
    pub alternatives: Vec<ShortcutSequence>,
    /// Logical group/category name.
    pub group: Cow<'static, str>,
    /// Human-readable command label.
    pub label: Cow<'static, str>,
    /// Whether the binding runs in the capture pass.
    pub capture: bool,
    /// Optional subtree root guard.
    pub within: Option<NodeId>,
}

/// Outcome of stateful resolution ([`crate::ShortcutRegistry::resolve_ex`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutResolution {
    /// No shortcut or chord matched.
    None,
    /// A valid chord prefix matched; awaiting the next keystroke within the chord timeout.
    PendingChord {
        /// Whether any matched prefix step requested host `preventDefault()`.
        prevent_default: bool,
    },
    /// Unmodified `Escape` cancelled a pending chord (consumed; must not also dismiss a dialog).
    CancelledChord,
    /// A complete single-key shortcut or chord matched and should invoke its handler.
    Matched {
        /// Identifier of the winning binding.
        id: ShortcutId,
        /// Exact `prevent_default` flag of the specific matched rule / final chord step.
        prevent_default: bool,
    },
}

impl ShortcutResolution {
    /// Returns the matched [`ShortcutId`] when `self` is [`Self::Matched`].
    #[inline]
    pub const fn matched_id(self) -> Option<ShortcutId> {
        match self {
            Self::Matched { id, .. } => Some(id),
            _ => None,
        }
    }

    /// Returns whether host dispatch should call `preventDefault()` for this resolution.
    #[inline]
    pub const fn prevent_default(self) -> bool {
        match self {
            Self::Matched { prevent_default, .. } | Self::PendingChord { prevent_default } => {
                prevent_default
            }
            Self::CancelledChord => true,
            Self::None => false,
        }
    }
}

/// One live prefix-matched chord candidate carrying its originating binding/scope/subtree identity
/// and its own expiration deadline (so distinct timeouts and `within` panels never cross-pollinate).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ChordCandidate {
    pub(crate) binding_id: ShortcutId,
    pub(crate) scope: ShortcutScopeId,
    pub(crate) alt_index: u32,
    pub(crate) within: Option<NodeId>,
    pub(crate) deadline_ms: u64,
}

/// Reusable, capacity-retaining chord-sequence state owned by [`crate::ShortcutRegistry`]
/// (zero allocations in steady state, with unbounded prefix candidate capacity).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ChordState {
    pub(crate) step_len: u8,
    pub(crate) last_rule: PackedShortcutRule,
    pub(crate) candidates: Vec<ChordCandidate>,
}

impl ChordState {
    #[inline]
    pub(crate) fn is_pending(&self) -> bool {
        !self.candidates.is_empty() && self.step_len > 0
    }

    #[inline]
    pub(crate) fn active_candidates(&self) -> &[ChordCandidate] {
        &self.candidates
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.step_len = 0;
        self.candidates.clear();
        self.last_rule = PackedShortcutRule::default();
    }

    #[inline]
    pub(crate) fn prune_expired(&mut self, now_ms: u64) {
        if self.candidates.is_empty() {
            return;
        }
        self.candidates.retain(|c| now_ms <= c.deadline_ms);
        if self.candidates.is_empty() {
            self.step_len = 0;
        }
    }

    #[inline]
    pub(crate) fn swap_candidates(
        &mut self,
        step_len: u8,
        last_rule: PackedShortcutRule,
        next: &mut Vec<ChordCandidate>,
    ) {
        if next.is_empty() {
            self.clear();
            return;
        }
        self.step_len = step_len;
        self.last_rule = last_rule;
        core::mem::swap(&mut self.candidates, next);
        next.clear();
    }

    #[inline]
    pub(crate) fn is_standalone_modifier(input: &ShortcutInput<'_>) -> bool {
        matches!(
            input.key,
            "Meta"
                | "Control"
                | "Shift"
                | "Alt"
                | "AltGraph"
                | "Super"
                | "OS"
                | "CapsLock"
                | "NumLock"
                | "ScrollLock"
        )
    }

    #[inline]
    pub(crate) fn is_ignored_repeat(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> bool {
        if !self.is_pending() || !input.repeat || self.last_rule.allow_repeat() {
            return false;
        }
        let non_repeat = ShortcutInput {
            repeat: false,
            ..*input
        };
        self.last_rule.matches_non_ime(&non_repeat, platform)
    }

    #[inline]
    pub(crate) fn is_cancel_key(input: &ShortcutInput<'_>) -> bool {
        matches!(input.key, "Escape" | "Esc") && !input.meta && !input.ctrl && !input.alt
    }
}
