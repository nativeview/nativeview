//! Pure, deterministic, zero-allocation steady-state state machine for [`crate::widgets::glide`].
//!
//! Solves the four universal edge cases of gliding selection and hover highlights once at the root:
//! 1. **Cold appear (snap + fade)**: entering from hidden or after the warm window expires snaps
//!    geometry immediately to the target with opacity fade only (zero fly-in from `(0, 0)` or a
//!    stale previous position).
//! 2. **Warm retarget (spring glide)**: moving between sibling targets directly or within
//!    `warm_window_ms` glides `(x, y, width, height)` smoothly with velocity-preserving springs.
//! 3. **In-place exit**: leaving all targets retains `last_anchor` while fading opacity to `0`
//!    using `FadeOnly` (`fade_ms` ease-out) so the indicator never teleports or overshoots.
//! 4. **Target unmount safety**: if the currently anchored target unmounts or hides while exiting
//!    (e.g., a collapsible subtree closes under the pointer), the track hides immediately with no
//!    ghost.

use nativeview_abi::{NV_POINTER_TYPE_TOUCH, xxh64};
use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch};

/// Default warm-handoff window in milliseconds after leaving a target during which re-entering
/// another target glides from the previous anchor instead of cold-snapping.
pub const DEFAULT_GLIDE_WARM_WINDOW_MS: u32 = 180;

/// Default brief grace in milliseconds after leaving a single target inside a `glide::Scope`,
/// bridging small layout gaps (e.g. `2–6px`) between adjacent rows without flickering off.
/// Leaving the enclosing `glide::Scope` clears immediately (0 ms).
pub const DEFAULT_GLIDE_LEAVE_GRACE_MS: u32 = 40;

/// Default opacity fade duration (ms) used for cold appear and in-place exit.
pub const DEFAULT_GLIDE_FADE_MS: u32 = 140;

/// Returns `true` when `pointer_type` represents a hover-capable pointer (mouse or pen).
/// Touch contacts never trigger hover glide so taps do not leave sticky hover highlights behind.
#[inline]
pub const fn is_glide_hover_pointer(pointer_type: u8) -> bool {
    pointer_type != NV_POINTER_TYPE_TOUCH
}

/// Writes the CSS-safe deterministic anchor identifier (`nv-g-<16hex>`) for arbitrary user `key`
/// into `out` without allocating when `out` has capacity `>= 21`.
///
/// Uses canonical `const fn xxh64` so arbitrary user identifiers containing slashes, spaces, or
/// non-ASCII characters always lower to valid CSS `<dashed-ident>`s without collisions.
#[inline]
pub fn write_glide_anchor_name(key: &str, out: &mut String) {
    use core::fmt::Write as _;
    out.clear();
    let hash = xxh64(key.as_bytes(), 0);
    let _ = write!(out, "nv-g-{hash:016x}");
}

/// Returns the CSS-safe deterministic anchor identifier (`nv-g-<16hex>`) for `key`.
#[must_use]
pub fn glide_anchor_name(key: &str) -> String {
    let mut out = String::with_capacity(21);
    write_glide_anchor_name(key, &mut out);
    out
}

/// Which channel(s) of a [`super::GlideGroupContext`] drive a [`super::Indicator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GlideSource {
    /// Tracks the group's active / selected target key.
    #[default]
    Active,
    /// Tracks the group's pointer-hovered target key (ignoring touch contacts).
    Hover,
    /// Tracks the group's keyboard-focused target key.
    Focus,
    /// Tracks `hovered` when present, gliding smoothly back to `active` when hover leaves.
    HoverOrActive,
    /// Tracks `hovered` except when hovering the already-active item, where the hover highlight
    /// quietly hides so an elevated `Active` indicator and subtle `Hover` indicator never
    /// double-stack.
    HoverExcludingActive,
    /// Tracks `hovered` when present, falling back to keyboard `focused`.
    HoverOrFocus,
}

/// Geometry fit describing how a [`super::Indicator`] aligns inside and sizes against its anchor
/// target.
///
/// Every bar variant renders **inside** the target's bounding box (never overflowing outside into
/// clipped rail edges or sibling margins) using start-edge coordinates with zero centering
/// transforms.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum GlideFit {
    /// Matches the target's full bounding box (`AnchorPlacement::Inset`, `AnchorSizeMatch::Both`).
    #[default]
    Fill,
    /// Horizontal bar inset along the target's bottom edge matching target width.
    BottomBar {
        /// Bar thickness in logical px (e.g. `2.0`).
        thickness_px: f32,
    },
    /// Horizontal bar inset along the target's top edge matching target width.
    TopBar {
        /// Bar thickness in logical px (e.g. `2.0`).
        thickness_px: f32,
    },
    /// Vertical bar inset along the target's logical leading edge (left in LTR, right in RTL)
    /// matching target height.
    LeadingBar {
        /// Bar thickness in logical px (e.g. `3.0`).
        thickness_px: f32,
    },
    /// Vertical bar inset along the target's logical trailing edge (right in LTR, left in RTL)
    /// matching target height.
    TrailingBar {
        /// Bar thickness in logical px (e.g. `3.0`).
        thickness_px: f32,
    },
}

impl GlideFit {
    /// Resolves the engine [`AnchorPlacement`] for this fit given `is_rtl`.
    ///
    /// - `Fill`, `TopBar`, `LeadingBar` (LTR), and `TrailingBar` (RTL) use pure
    ///   [`AnchorPlacement::Inset`] (`top: anchor(top); left: anchor(left)`).
    /// - `BottomBar` uses [`AnchorPlacement::BottomStart`] with `-thickness_px` offset so the bar
    ///   sits flush inside the target's bottom edge at `(anchor.left, anchor.bottom - thickness)`.
    /// - `LeadingBar` (RTL) and `TrailingBar` (LTR) use [`AnchorPlacement::RightStart`] with
    ///   `-thickness_px` offset so the bar sits flush inside the target's right edge.
    #[inline]
    pub const fn anchor_placement(self, is_rtl: bool) -> AnchorPlacement {
        match self {
            Self::Fill | Self::TopBar { .. } => AnchorPlacement::Inset,
            Self::BottomBar { .. } => AnchorPlacement::BottomStart,
            Self::LeadingBar { .. } => {
                if is_rtl {
                    AnchorPlacement::RightStart
                } else {
                    AnchorPlacement::Inset
                }
            }
            Self::TrailingBar { .. } => {
                if is_rtl {
                    AnchorPlacement::Inset
                } else {
                    AnchorPlacement::RightStart
                }
            }
        }
    }

    /// Resolves the engine `anchor_offset_px` needed to tuck edge-aligned bars flush inside the
    /// target's bounds (`0.0` for `Inset` placements, `-thickness_px` for `BottomStart` /
    /// `RightStart`).
    #[inline]
    pub const fn anchor_offset_px(self, is_rtl: bool) -> f32 {
        match self {
            Self::Fill | Self::TopBar { .. } => 0.0,
            Self::BottomBar { thickness_px } => -thickness_px,
            Self::LeadingBar { thickness_px } => {
                if is_rtl {
                    -thickness_px
                } else {
                    0.0
                }
            }
            Self::TrailingBar { thickness_px } => {
                if is_rtl {
                    0.0
                } else {
                    -thickness_px
                }
            }
        }
    }

    /// Returns `true` when this fit uses an adjacent engine placement (`BottomStart` /
    /// `RightStart`) rather than [`AnchorPlacement::Inset`].
    #[inline]
    pub const fn uses_adjacent_placement(self, is_rtl: bool) -> bool {
        !matches!(self.anchor_placement(is_rtl), AnchorPlacement::Inset)
    }

    /// Resolves the engine [`AnchorSizeMatch`] for this fit.
    #[inline]
    pub const fn size_match(self) -> AnchorSizeMatch {
        match self {
            Self::Fill => AnchorSizeMatch::Both,
            Self::BottomBar { .. } | Self::TopBar { .. } => AnchorSizeMatch::Width,
            Self::LeadingBar { .. } | Self::TrailingBar { .. } => AnchorSizeMatch::Height,
        }
    }

    /// Fixed cross-axis width in logical px for vertical bar fits (`None` for fill/horizontal bars).
    #[inline]
    pub const fn fixed_width_px(self) -> Option<f32> {
        match self {
            Self::LeadingBar { thickness_px } | Self::TrailingBar { thickness_px } => {
                Some(thickness_px)
            }
            _ => None,
        }
    }

    /// Fixed cross-axis height in logical px for horizontal bar fits (`None` for fill/vertical bars).
    #[inline]
    pub const fn fixed_height_px(self) -> Option<f32> {
        match self {
            Self::BottomBar { thickness_px } | Self::TopBar { thickness_px } => Some(thickness_px),
            _ => None,
        }
    }
}

/// Motion curve applied when a [`super::Indicator`] glides warmly between anchors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlideMotion {
    /// Crisp, responsive spring (`SpringSpec::snappy()`).
    #[default]
    Snappy,
    /// Smooth, softer spring (`SpringSpec::gentle()`).
    Gentle,
    /// Expressive spring with slight overshoot (`SpringSpec::bouncy()`).
    Bouncy,
    /// Timed CSS `ease-out` transition in milliseconds.
    EaseOut {
        /// Transition duration in milliseconds.
        duration_ms: u32,
    },
    /// Timed linear transition in milliseconds.
    Linear {
        /// Transition duration in milliseconds.
        duration_ms: u32,
    },
    /// Disables all glide and fade interpolation and snaps immediately.
    Instant,
}

/// Lifecycle phase of a single [`GlideTrackState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlidePhase {
    /// No anchor target yet; indicator is invisible and unanchored.
    #[default]
    Hidden,
    /// Cold-appeared directly onto `anchor_key` (geometry snapped, opacity fades in).
    Snapped,
    /// Warmly gliding across anchors (geometry + opacity animated).
    Gliding,
    /// No current target; anchored in place on the last target while fading opacity to `0`.
    Exiting,
}

impl GlidePhase {
    /// Stable `data-glide-state` attribute string for styling and testing.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Snapped => "snapped",
            Self::Gliding => "gliding",
            Self::Exiting => "exiting",
        }
    }
}

/// Which CSS / native motion transition set should be attached to the indicator node right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlideTransitionKind {
    /// No transitions (`transition-none`); used when hidden, under `GlideMotion::Instant`, or
    /// under reduced motion.
    None,
    /// Opacity transition only (`transition-opacity`); geometry snaps immediately on cold appear
    /// and fades out cleanly in place on exit without spring overshoot.
    FadeOnly,
    /// Full geometry + opacity transition (`transition-all`); glides smoothly between anchors.
    GlideAndFade,
}

/// Read-only view of the resolved indicator presentation returned by [`GlideTrackState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlideSnapshot<'a> {
    /// User key currently anchored to, if any (retained during [`GlidePhase::Exiting`] for
    /// in-place fade-out).
    pub anchor_key: Option<&'a str>,
    /// CSS-safe anchor identifier (`nv-g-<16hex>`) currently targeted, if any.
    pub anchor_name: Option<&'a str>,
    /// Whether the indicator should paint at full opacity (`true`) or hidden (`false`).
    pub visible: bool,
    /// Current lifecycle phase.
    pub phase: GlidePhase,
    /// Transition mode to emit on the indicator node.
    pub transition: GlideTransitionKind,
}

/// Pure, zero-allocation steady-state state machine for one gliding indicator track.
///
/// Reuses its internal `String` buffers across updates so sweeping the pointer across items
/// performs **0 heap allocations** after the first target is seen.
#[derive(Debug, Clone, PartialEq)]
pub struct GlideTrackState {
    phase: GlidePhase,
    has_anchor: bool,
    anchor_key: String,
    anchor_name: String,
    left_at_ms: Option<f64>,
    warm_window_ms: u32,
}

impl Default for GlideTrackState {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl GlideTrackState {
    /// Creates a hidden track with [`DEFAULT_GLIDE_WARM_WINDOW_MS`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            phase: GlidePhase::Hidden,
            has_anchor: false,
            anchor_key: String::new(),
            anchor_name: String::new(),
            left_at_ms: None,
            warm_window_ms: DEFAULT_GLIDE_WARM_WINDOW_MS,
        }
    }

    /// Configures the warm-handoff window in milliseconds (`0` disables warm re-entry after leave).
    #[must_use]
    pub const fn with_warm_window_ms(mut self, ms: u32) -> Self {
        self.warm_window_ms = ms;
        self
    }

    /// Seeds the track directly at `initial` in [`GlidePhase::Snapped`] so an already-active item
    /// paints immediately on first frame without flying in from `(0, 0)`.
    #[must_use]
    pub fn with_initial(mut self, initial: Option<&str>) -> Self {
        if let Some(key) = initial.filter(|k| !k.is_empty()) {
            self.set_anchor_buf(key);
            self.phase = GlidePhase::Snapped;
            self.left_at_ms = None;
        }
        self
    }

    /// Updates the configured warm-handoff window in milliseconds.
    #[inline]
    pub fn set_warm_window_ms(&mut self, ms: u32) {
        self.warm_window_ms = ms;
    }

    /// Returns the configured warm-handoff window in milliseconds.
    #[inline]
    pub const fn warm_window_ms(&self) -> u32 {
        self.warm_window_ms
    }

    /// Returns the current lifecycle phase.
    #[inline]
    pub const fn phase(&self) -> GlidePhase {
        self.phase
    }

    /// Returns the current anchored user key, if any.
    #[inline]
    pub fn anchor_key(&self) -> Option<&str> {
        self.has_anchor.then_some(self.anchor_key.as_str())
    }

    /// Returns the current CSS-safe anchor name, if any.
    #[inline]
    pub fn anchor_name(&self) -> Option<&str> {
        self.has_anchor.then_some(self.anchor_name.as_str())
    }

    /// Returns `true` when applying `update(desired, ...)` would leave `phase` and `anchor_key`
    /// completely unchanged (used by reactive effects to skip redundant writes).
    #[inline]
    pub fn is_noop_update(&self, desired: Option<&str>) -> bool {
        let desired = desired.filter(|k| !k.is_empty());
        match desired {
            Some(key) => {
                self.has_anchor
                    && self.anchor_key.as_str() == key
                    && matches!(self.phase, GlidePhase::Snapped | GlidePhase::Gliding)
            }
            None => matches!(self.phase, GlidePhase::Hidden | GlidePhase::Exiting),
        }
    }

    /// Advances the track toward `desired` at monotonic timestamp `now_ms`, honoring
    /// `reduced_motion`, and returns the updated [`GlideSnapshot`].
    pub fn update(
        &mut self,
        desired: Option<&str>,
        now_ms: f64,
        reduced_motion: bool,
    ) -> GlideSnapshot<'_> {
        let desired = desired.filter(|k| !k.is_empty());
        match desired {
            Some(key) => {
                if !self.has_anchor || self.phase == GlidePhase::Hidden {
                    self.set_anchor_buf(key);
                    self.phase = GlidePhase::Snapped;
                    self.left_at_ms = None;
                } else if self.anchor_key.as_str() == key {
                    if self.phase == GlidePhase::Exiting {
                        // Only re-enter warmly within `warm_window_ms`; if layout moved while
                        // expired, snap cleanly instead of flying from a stale position.
                        self.phase = if !reduced_motion && self.is_warm_at(now_ms) {
                            GlidePhase::Gliding
                        } else {
                            GlidePhase::Snapped
                        };
                    }
                    self.left_at_ms = None;
                } else {
                    let warm = !reduced_motion
                        && match self.phase {
                            GlidePhase::Snapped | GlidePhase::Gliding => true,
                            GlidePhase::Exiting => self.is_warm_at(now_ms),
                            GlidePhase::Hidden => false,
                        };
                    self.set_anchor_buf(key);
                    self.phase = if warm {
                        GlidePhase::Gliding
                    } else {
                        GlidePhase::Snapped
                    };
                    self.left_at_ms = None;
                }
            }
            None => match self.phase {
                GlidePhase::Hidden | GlidePhase::Exiting => {}
                GlidePhase::Snapped | GlidePhase::Gliding => {
                    self.phase = GlidePhase::Exiting;
                    self.left_at_ms = Some(now_ms);
                }
            },
        }
        self.snapshot(reduced_motion)
    }

    /// Immediately resets the track to [`GlidePhase::Hidden`] if its currently anchored target
    /// (`key`) unmounts or hides (preventing any ghost indicator pointing at a dead anchor).
    pub fn on_target_unmounted(&mut self, key: &str) -> bool {
        if self.has_anchor && self.anchor_key.as_str() == key {
            self.force_hide();
            true
        } else {
            false
        }
    }

    /// Immediately resets the track to [`GlidePhase::Hidden`] with no retained anchor.
    pub fn force_hide(&mut self) {
        self.phase = GlidePhase::Hidden;
        self.has_anchor = false;
        self.anchor_key.clear();
        self.anchor_name.clear();
        self.left_at_ms = None;
    }

    /// Builds a read-only [`GlideSnapshot`] for the current state under `reduced_motion`.
    #[inline]
    pub fn snapshot(&self, reduced_motion: bool) -> GlideSnapshot<'_> {
        let visible = matches!(self.phase, GlidePhase::Snapped | GlidePhase::Gliding);
        let transition = if reduced_motion {
            GlideTransitionKind::None
        } else {
            match self.phase {
                GlidePhase::Hidden => GlideTransitionKind::None,
                GlidePhase::Snapped | GlidePhase::Exiting => GlideTransitionKind::FadeOnly,
                GlidePhase::Gliding => GlideTransitionKind::GlideAndFade,
            }
        };
        GlideSnapshot {
            anchor_key: self.anchor_key(),
            anchor_name: self.anchor_name(),
            visible,
            phase: self.phase,
            transition,
        }
    }

    #[inline]
    fn is_warm_at(&self, now_ms: f64) -> bool {
        if self.warm_window_ms == 0 {
            return false;
        }
        let Some(left) = self.left_at_ms else {
            return false;
        };
        let elapsed = now_ms - left;
        elapsed.is_finite() && elapsed >= 0.0 && elapsed <= f64::from(self.warm_window_ms)
    }

    #[inline]
    fn set_anchor_buf(&mut self, key: &str) {
        self.anchor_key.clear();
        self.anchor_key.push_str(key);
        write_glide_anchor_name(key, &mut self.anchor_name);
        self.has_anchor = true;
    }
}

/// Resolves which user key a [`GlideSource`] selects from `(active, hovered, focused)`.
#[inline]
pub fn resolve_glide_source<'a>(
    source: GlideSource,
    active: Option<&'a str>,
    hovered: Option<&'a str>,
    focused: Option<&'a str>,
) -> Option<&'a str> {
    let active = active.filter(|s| !s.is_empty());
    let hovered = hovered.filter(|s| !s.is_empty());
    let focused = focused.filter(|s| !s.is_empty());
    match source {
        GlideSource::Active => active,
        GlideSource::Hover => hovered,
        GlideSource::Focus => focused,
        GlideSource::HoverOrActive => hovered.or(active),
        GlideSource::HoverExcludingActive => hovered.filter(|&h| active != Some(h)),
        GlideSource::HoverOrFocus => hovered.or(focused),
    }
}
