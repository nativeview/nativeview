//! Declarative transitions: [`TransitionProperty`], [`TransitionSpec`], the flat
//! [`Transitions`] resource (7 words/spec), the [`Motion`] (`nv.motion`) word table, and its
//! field writers ([`write_transitions`], [`write_animations`], [`write_starting_pose`],
//! [`crate::write_layout_projection`]).

use std::sync::Arc;

use nativeview_abi::{DurationMs, Key64};
use nativeview_store::{FlatResource, NodeId, NvTable, Res, TxCore, ValidatedWords, WordEnum};

use nativeview_physics::{EasingCurve, SpringSpec, StepPosition};

use crate::keyframes::{AnimationSpec, Animations};
use crate::pose::{MotionPose, StartingPose};
use crate::presence::PresenceMotion;
use crate::projection::LayoutProjection;
use crate::scroll_anim::ScrollAnimations;

/// Strictly typed animatable style property (`#[repr(u8)]`, zero arbitrary strings).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, WordEnum)]
pub enum TransitionProperty {
    /// Matches every animatable property.
    #[default]
    All = 0,
    /// Background fill color (`Visual::background`).
    BackgroundColor = 1,
    /// Foreground text color (`Typography::color`).
    Color = 2,
    /// Border stroke color (`Visual::border_color`).
    BorderColor = 3,
    /// Layer opacity (`Visual::opacity`).
    Opacity = 4,
    /// Corner border radius (`Visual::border_radius`).
    BorderRadius = 5,
    /// 2D affine transform (`Transform`).
    Transform = 6,
    /// Layout box width (`Layout::width`).
    Width = 7,
    /// Layout box height (`Layout::height`).
    Height = 8,
    /// Layout inner padding (`Layout::padding_*`).
    Padding = 9,
    /// Layout flex/grid gap (`Layout::row_gap` / `column_gap`).
    Gap = 10,
    /// Positioned/anchored box inset (`inset` on Web; published `(x, y)` on native hosts).
    Inset = 11,
    /// Corner geometry: the per-corner radii and corner shapes of a rect-like
    /// `Visual::border_shape`, and `Visual::corner_curve` (`corner-shape` on Web).
    CornerShape = 12,
    /// The `filter` list (`Visual::filter`), interpolated per Filter Effects §14.1.
    Filter = 13,
    /// The `backdrop-filter` list (`Visual::backdrop_filter`).
    BackdropFilter = 14,
}

impl TransitionProperty {
    /// Returns `true` when `self` governs `target` (`All` matches every property).
    #[inline]
    pub const fn matches(self, target: Self) -> bool {
        matches!(self, Self::All) || (self as u8) == (target as u8)
    }
}

/// Declarative style transition: compiled to native CSS `transition` on Web and driven by
/// [`crate::MotionClock`]-style interpolation on native backends.
///
/// # Examples
///
/// ```rust
/// use nativeview_motion::{EasingCurve, TransitionProperty, TransitionSpec};
///
/// let spec = TransitionSpec::new(TransitionProperty::Opacity, 200)
///     .delay_ms(50)
///     .easing(EasingCurve::EaseInOut);
/// assert_eq!(spec.duration_s(), 0.2);
/// assert_eq!(spec.delay_s(), 0.05);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionSpec {
    /// Style property governed by this transition.
    pub property: TransitionProperty,
    /// Active transition duration in milliseconds.
    pub duration_ms: DurationMs,
    /// Initial delay before interpolation begins, in milliseconds.
    pub delay_ms: DurationMs,
    /// Timing curve (linear, cubic bezier, step, or spring).
    pub easing: EasingCurve,
    /// Whether `prefers-reduced-motion` snaps this transition instantly.
    pub reduced_motion_instant: bool,
}

impl Default for TransitionSpec {
    #[inline]
    fn default() -> Self {
        Self::all(180)
    }
}

impl TransitionSpec {
    /// Transition for `property` lasting `duration_ms` with `EaseOut`, snapping under reduced
    /// motion.
    #[inline]
    pub const fn new(property: TransitionProperty, duration_ms: u32) -> Self {
        Self {
            property,
            duration_ms: DurationMs(duration_ms),
            delay_ms: DurationMs(0),
            easing: EasingCurve::EaseOut,
            reduced_motion_instant: true,
        }
    }

    /// Shorthand for `TransitionSpec::new(TransitionProperty::All, duration_ms)`.
    #[inline]
    pub const fn all(duration_ms: u32) -> Self {
        Self::new(TransitionProperty::All, duration_ms)
    }

    /// Spring-driven transition whose duration is the spring's settle time.
    pub fn spring(property: TransitionProperty, spring: SpringSpec) -> Self {
        let duration_ms = (spring.settle_duration_s() * 1000.0).round() as u32;
        Self::new(property, duration_ms).easing(EasingCurve::Spring(spring))
    }

    /// Shorthand for `TransitionSpec::new(TransitionProperty::Inset, duration_ms)`.
    #[inline]
    pub const fn inset(duration_ms: u32) -> Self {
        Self::new(TransitionProperty::Inset, duration_ms)
    }

    /// Stack-allocated `[Inset, Width, Height]` timed transition bundle for `anchor-fill`
    /// geometry glide/morph without animating unrelated style properties.
    #[inline]
    pub const fn geometry(duration_ms: u32) -> [Self; 3] {
        [
            Self::new(TransitionProperty::Inset, duration_ms),
            Self::new(TransitionProperty::Width, duration_ms),
            Self::new(TransitionProperty::Height, duration_ms),
        ]
    }

    /// Stack-allocated `[Inset, Width, Height]` spring transition bundle for interruptible
    /// `anchor-fill` geometry glide/morph (`matchedGeometryEffect` / `layoutId`).
    pub fn geometry_spring(spring: SpringSpec) -> [Self; 3] {
        [
            Self::spring(TransitionProperty::Inset, spring),
            Self::spring(TransitionProperty::Width, spring),
            Self::spring(TransitionProperty::Height, spring),
        ]
    }

    /// Sets the start delay in milliseconds.
    #[inline]
    pub const fn delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = DurationMs(delay_ms);
        self
    }

    /// Sets the [`EasingCurve`] used to sample progress.
    #[inline]
    pub const fn easing(mut self, easing: EasingCurve) -> Self {
        self.easing = easing;
        self
    }

    /// Controls whether reduced motion snaps this transition instantly (`true` by default).
    #[inline]
    pub const fn reduced_motion_instant(mut self, instant: bool) -> Self {
        self.reduced_motion_instant = instant;
        self
    }

    /// Returns [`Self::duration_ms`] converted to seconds.
    #[inline]
    pub fn duration_s(&self) -> f32 {
        self.duration_ms.0 as f32 / 1000.0
    }

    /// Returns [`Self::delay_ms`] converted to seconds.
    #[inline]
    pub fn delay_s(&self) -> f32 {
        self.delay_ms.0 as f32 / 1000.0
    }
}

/// Resolves the winning [`TransitionSpec`] for `prop` using CSS last-match-wins order.
pub fn resolve_transition_for(
    specs: impl DoubleEndedIterator<Item = TransitionSpec>,
    prop: TransitionProperty,
) -> Option<TransitionSpec> {
    specs.rev().find(|s| s.property.matches(prop))
}

/// Attaches `specs` as `node`'s [`Motion`] transitions (empty = none), keeping every other
/// [`Motion`] field and detaching the row once all fields are empty.
pub fn write_transitions(tx: &mut TxCore<'_>, node: NodeId, specs: &[TransitionSpec]) {
    let res = (!specs.is_empty()).then(|| Transitions::new(specs));
    write_motion_field(tx, node, MotionField::Transitions, res.is_some(), |m| {
        m.transitions(res.as_ref());
    });
}

/// Attaches `specs` as `node`'s [`Motion`] keyframe animations (empty = none), keeping every
/// other [`Motion`] field and detaching the row once all fields are empty.
pub fn write_animations(tx: &mut TxCore<'_>, node: NodeId, specs: &[AnimationSpec]) {
    let res = (!specs.is_empty()).then(|| Animations::new(specs));
    write_motion_field(tx, node, MotionField::Animations, res.is_some(), |m| {
        m.animations(res.as_ref());
    });
}

/// Sets `node`'s [`Motion`] mount entry pose (`None` or an empty pose clears it), keeping every
/// other [`Motion`] field and detaching the row once all fields are empty.
pub fn write_starting_pose(tx: &mut TxCore<'_>, node: NodeId, pose: Option<MotionPose>) {
    let res = pose.filter(|p| *p != MotionPose::new()).map(StartingPose);
    write_motion_field(tx, node, MotionField::StartingPose, res.is_some(), |m| {
        m.starting_pose(res.as_ref());
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MotionField {
    Transitions,
    ScrollAnimations,
    Animations,
    StartingPose,
    Presence,
    Projection,
}

/// Sets one [`Motion`] field through `set`. When the new value is empty (`!present`) and no other
/// field is set, the row is detached instead (and never created).
pub(crate) fn write_motion_field(
    tx: &mut TxCore<'_>,
    node: NodeId,
    field: MotionField,
    present: bool,
    set: impl FnOnce(MotionMut<'_>),
) {
    let Some(row) = tx.store().try_row::<Motion>(node) else {
        if present {
            set(tx.edit::<Motion>(node));
        }
        return;
    };
    let others_set = [
        (MotionField::Transitions, row.transitions()),
        (MotionField::ScrollAnimations, row.scroll_animations()),
        (MotionField::Animations, row.animations()),
        (MotionField::StartingPose, row.starting_pose()),
        (MotionField::Presence, row.presence()),
        (MotionField::Projection, row.projection()),
    ]
    .into_iter()
    .any(|(f, r)| f != field && !r.is_none());
    if present || others_set {
        set(tx.edit::<Motion>(node));
    } else {
        tx.detach::<Motion>(node);
    }
}

/// Declarative transitions, scroll-driven animations, keyframe animations, the mount entry pose,
/// enter/exit presence motion, and the layout projection attached to a node (`nv.motion`).
#[derive(NvTable)]
#[nv_table(name = "nv.motion", storage = "sparse", flags = "publish")]
pub struct Motion {
    /// Flat resource handle containing ordered [`TransitionSpec`] entries.
    #[effect(composite, paint)]
    pub transitions: Res<Transitions>,
    /// Flat resource handle containing ordered scroll-driven animation specs.
    #[effect(composite, paint)]
    pub scroll_animations: Res<ScrollAnimations>,
    /// Flat resource handle containing ordered `@keyframes` animations.
    #[effect(composite, paint)]
    pub animations: Res<Animations>,
    /// Flat resource handle containing the `@starting-style` mount entry pose.
    #[effect(composite, paint)]
    pub starting_pose: Res<StartingPose>,
    /// Flat resource handle containing the enter spec, exit preset, and exit token
    /// ([`crate::PresenceMotion`]).
    #[effect(composite, paint)]
    pub presence: Res<PresenceMotion>,
    /// Flat resource handle containing the FLIP layout / shared-element projection spec.
    #[effect(composite, paint)]
    pub projection: Res<LayoutProjection>,
}

pub(crate) const TRANSITION_STRIDE: usize = 7;
const MAX_TRANSITIONS: usize = 4096;
const EASING_CUBIC: u32 = 5;
const EASING_SPRING: u32 = 6;
const EASING_STEP: u32 = 7;
const PRESET_EASINGS: [EasingCurve; 5] = [
    EasingCurve::Linear,
    EasingCurve::Ease,
    EasingCurve::EaseIn,
    EasingCurve::EaseOut,
    EasingCurve::EaseInOut,
];

/// Owned transition list (`nv.res.transitions`).
#[derive(Debug, Clone, PartialEq)]
pub struct Transitions(
    /// Ordered slice of declarative transition specifications.
    pub Arc<[TransitionSpec]>,
);

impl Transitions {
    /// Wraps `specs` into an immutable [`Transitions`] resource.
    pub fn new(specs: impl Into<Arc<[TransitionSpec]>>) -> Self {
        Self(specs.into())
    }

    /// Timed `[Inset, Width, Height]` geometry glide/morph transition bundle.
    pub fn geometry(duration_ms: u32) -> Self {
        Self::new(TransitionSpec::geometry(duration_ms))
    }

    /// Interruptible spring `[Inset, Width, Height]` geometry glide/morph transition bundle.
    pub fn geometry_spring(spring: SpringSpec) -> Self {
        Self::new(TransitionSpec::geometry_spring(spring))
    }
}

/// Zero-copy view over validated [`Transitions`] words: `[count, (hdr, duration_ms, delay_ms,
/// c0..c3)*]` with `hdr = property | easing_tag << 8 | reduced_motion_instant << 16`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransitionsView<'a>(&'a [u32]);

#[inline]
pub(crate) fn encode_easing_words(easing: EasingCurve) -> (u32, [u32; 4]) {
    match easing.sanitized() {
        EasingCurve::Linear => (0, [0u32; 4]),
        EasingCurve::Ease => (1, [0u32; 4]),
        EasingCurve::EaseIn => (2, [0u32; 4]),
        EasingCurve::EaseOut => (3, [0u32; 4]),
        EasingCurve::EaseInOut => (4, [0u32; 4]),
        EasingCurve::CubicBezier(x1, y1, x2, y2) => {
            (EASING_CUBIC, [x1, y1, x2, y2].map(f32::to_bits))
        }
        EasingCurve::Spring(s) => (
            EASING_SPRING,
            [s.stiffness, s.damping, s.mass, 0.0].map(f32::to_bits),
        ),
        EasingCurve::Step { count, position } => {
            (EASING_STEP, [count, u32::from(position as u8), 0, 0])
        }
    }
}

#[inline]
pub(crate) fn decode_easing_words(tag: u32, payload: [u32; 4]) -> Option<EasingCurve> {
    let c = |i: usize| f32::from_bits(payload[i]);
    if let Some(&preset) = PRESET_EASINGS.get(tag as usize) {
        if payload.iter().any(|&x| x != 0) {
            return None;
        }
        Some(preset)
    } else if tag == EASING_CUBIC {
        if !(0..4).all(|i| c(i).is_finite())
            || !(0.0..=1.0).contains(&c(0))
            || !(0.0..=1.0).contains(&c(2))
        {
            return None;
        }
        Some(EasingCurve::CubicBezier(c(0), c(1), c(2), c(3)))
    } else if tag == EASING_SPRING {
        if !(0..3).all(|i| c(i).is_finite() && c(i) > 0.0) || payload[3] != 0 {
            return None;
        }
        Some(EasingCurve::Spring(SpringSpec::new(c(0), c(1), c(2))))
    } else if tag == EASING_STEP {
        let pos = *StepPosition::ALL.get(usize::try_from(payload[1]).ok()?)?;
        let min_count = if pos == StepPosition::JumpNone { 2 } else { 1 };
        if payload[0] < min_count || payload[2] != 0 || payload[3] != 0 {
            return None;
        }
        Some(EasingCurve::Step {
            count: payload[0],
            position: pos,
        })
    } else {
        None
    }
}

#[inline]
pub(crate) fn validate_easing_words(tag: u32, payload: [u32; 4]) -> bool {
    decode_easing_words(tag, payload).is_some()
}

/// Encodes one [`TransitionSpec`] as `[hdr, duration_ms, delay_ms, c0..c3]`.
#[inline]
pub(crate) fn encode_transition_words(t: &TransitionSpec) -> [u32; TRANSITION_STRIDE] {
    let (tag, payload) = encode_easing_words(t.easing);
    let hdr = u32::from(t.property as u8) | (tag << 8) | (u32::from(t.reduced_motion_instant) << 16);
    [hdr, t.duration_ms.0, t.delay_ms.0, payload[0], payload[1], payload[2], payload[3]]
}

#[inline]
pub(crate) fn decode_transition_words(w: [u32; TRANSITION_STRIDE]) -> Option<TransitionSpec> {
    let hdr = w[0];
    if ((hdr >> 16) & 0xFF) > 1 || (hdr >> 24) != 0 {
        return None;
    }
    let easing = decode_easing_words((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]])?;
    Some(TransitionSpec {
        property: TransitionProperty::try_from_word(u32::from(hdr as u8))?,
        duration_ms: DurationMs(w[1]),
        delay_ms: DurationMs(w[2]),
        easing,
        reduced_motion_instant: ((hdr >> 16) & 0xFF) != 0,
    })
}

/// Resolves the winning [`TransitionSpec`] for `prop` (CSS last-match-wins) directly from raw
/// flat-word [`Transitions`] payload bytes without heap allocation or alignment assumptions.
pub fn resolve_transition_from_bytes(
    bytes: &[u8],
    prop: TransitionProperty,
) -> Option<TransitionSpec> {
    if bytes.len() < 4 || (bytes.len() & 3) != 0 {
        return None;
    }
    let read_u32 = |word_idx: usize| -> u32 {
        let o = word_idx * 4;
        u32::from_ne_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
    };
    let count = read_u32(0) as usize;
    let total_words = bytes.len() / 4;
    if count > MAX_TRANSITIONS || total_words != 1 + count * TRANSITION_STRIDE {
        return None;
    }
    for i in (0..count).rev() {
        let base = 1 + i * TRANSITION_STRIDE;
        let words = core::array::from_fn(|k| read_u32(base + k));
        let spec = decode_transition_words(words)?;
        if spec.property.matches(prop) {
            return Some(spec);
        }
    }
    None
}

impl<'a> TransitionsView<'a> {
    /// Returns the number of encoded [`TransitionSpec`] entries.
    #[inline(always)]
    pub fn len(self) -> usize {
        self.0.len().saturating_sub(1) / TRANSITION_STRIDE
    }

    /// Returns `true` when there are no encoded transitions.
    #[inline(always)]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Validated flat words (a content key for caches).
    #[inline(always)]
    pub fn words(self) -> &'a [u32] {
        self.0
    }

    /// Decodes the [`TransitionSpec`] at `index`, or `None` if out of bounds.
    pub fn get(self, index: usize) -> Option<TransitionSpec> {
        let b = 1 + index.checked_mul(TRANSITION_STRIDE)?;
        let w = self.0.get(b..b + TRANSITION_STRIDE)?;
        decode_transition_words(w.try_into().ok()?)
    }

    /// Returns a double-ended zero-allocation iterator over every decoded [`TransitionSpec`].
    #[inline]
    pub fn iter(self) -> impl DoubleEndedIterator<Item = TransitionSpec> + Clone + 'a {
        (0..self.len()).filter_map(move |i| self.get(i))
    }
}

impl FlatResource for Transitions {
    const KIND: Key64 = Key64::of("nv.res.transitions");
    type View<'a> = TransitionsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_TRANSITIONS {
            return false;
        }
        let start = out.len();
        out.reserve(1 + self.0.len() * TRANSITION_STRIDE);
        out.push(self.0.len() as u32);
        for t in self.0.iter() {
            out.extend_from_slice(&encode_transition_words(t));
        }
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count) = words.first() else {
            return false;
        };
        let count = count as usize;
        if count > MAX_TRANSITIONS || words.len() != 1 + count * TRANSITION_STRIDE {
            return false;
        }
        words[1..].as_chunks::<TRANSITION_STRIDE>().0.iter().all(|w| {
            let hdr = w[0];
            validate_easing_words((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]])
                && TransitionProperty::try_from_word(u32::from(hdr as u8)).is_some()
                && ((hdr >> 16) & 0xFF) <= 1
                && (hdr >> 24) == 0
        })
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> TransitionsView<'_> {
        TransitionsView(words.as_slice())
    }
}
