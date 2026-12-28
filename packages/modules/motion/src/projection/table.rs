//! Declarative layout-projection spec ([`LayoutProjection`], `nv.res.layout_projection`) stored in
//! the `projection` field of [`crate::Motion`] (`nv.motion`): the FLIP mode, the shared-element
//! `layout_id`, its [`SharedElementConfig`], and an optional flight spring.

use nativeview_abi::{DurationMs, Key64};
use nativeview_physics::SpringSpec;
use nativeview_store::{FlatResource, NodeId, TxCore, ValidatedWords, WordEnum};

use crate::table::{write_motion_field, Motion, MotionField};
use nativeview_tables::transform::Transform2D;

use super::engine::ProjectionSource;

/// How a node animates its own layout box when it moves or resizes between two layouts.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum LayoutAnimMode {
    /// Layout changes apply instantly (a `layout_id` still takes part in shared transitions).
    #[default]
    None = 0,
    /// Animates position and size with a compositor `translate + scale` and a compensated corner
    /// radius (`layout`).
    Bounds = 1,
    /// Animates position only; the size changes instantly (`layout_position`).
    Position = 2,
    /// Never animates its own box; instead cancels the scale of every animating ancestor so the
    /// node keeps its aspect ratio (`layout_preserve_aspect`).
    PreserveAspect = 3,
    /// Animates position only for intra-parent shifts (such as `TransitionText` glyph slots
    /// re-centering when a digit is added or removed), riding rigidly without detaching whenever
    /// the parent container itself translates or reflows (`layout_position_local`).
    LocalPosition = 4,
}

/// How a shared element's content is fitted to the flying rectangle.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum SharedContentMode {
    /// Non-uniform `translate + scale` with a compensated corner radius; `PreserveAspect`
    /// descendants are counter-scaled.
    #[default]
    ScaleCorrect = 0,
    /// Uniform scale covering the flying rectangle plus an animated clip rect (`OVERRIDE_CLIP_RECT`
    /// natively, `clip-path: inset(...)` on Web), so images and video never stretch.
    ClipMorph = 1,
    /// One node that moves between containers (reparented, same `NodeId`) flies from its previous
    /// position in the top layer instead of being handed off between two nodes.
    LiveTransfer = 2,
}

/// Which nodes are visible while a shared element flies.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum SharedTransitionMode {
    /// Only the incoming node is shown; a still-mounted source stays hidden.
    #[default]
    Morph = 0,
    /// A still-mounted source flies along the same trajectory and cross-fades with the incoming
    /// node ([`nativeview_physics::alpha_compensated_crossfade`]: combined coverage stays `1.0`).
    CrossFade = 1,
}

/// Where a shared element paints while it flies.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum SharedLayer {
    /// The flying node paints in the top layer (`OVERRIDE_TOP_LAYER_PROMOTE` natively, a lifted
    /// `position: fixed` element on Web): it escapes ancestor clips and passes over every sibling,
    /// e.g. a photo leaving a scrolling grid for a detail card.
    #[default]
    TopLayer = 0,
    /// The flying node keeps its place in the stacking order and its ancestors' clips, e.g. a
    /// tab-bar indicator that must stay underneath the tab labels while it moves.
    InPlace = 1,
}

/// Shared-element behavior under `prefers-reduced-motion`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum ReducedMotionSharedMode {
    /// The incoming node appears at its own position immediately.
    #[default]
    Instant = 0,
    /// No movement: the incoming node fades in (and a still-mounted source fades out) over
    /// [`REDUCED_MOTION_FADE_MS`].
    CrossFade = 1,
}

/// Duration of the [`ReducedMotionSharedMode::CrossFade`] fade.
pub const REDUCED_MOTION_FADE_MS: u32 = 120;

/// Default time a departed shared element stays matchable by a later mount (async routes,
/// Suspense boundaries).
pub const DEFAULT_DEPARTED_TTL_MS: u32 = 150;

/// Default projection flight spring: [`SpringSpec::snappy`] with dp-scale rest thresholds
/// (`0.05` dp, `0.5` dp/s) so a flight settles once the remaining motion is invisible.
pub const DEFAULT_PROJECTION_SPRING: SpringSpec = SpringSpec {
    rest_displacement: 0.05,
    rest_velocity: 0.5,
    ..SpringSpec::snappy()
};

/// Shared-element options for a `layout_id` node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SharedElementConfig {
    /// Content fitting during the flight.
    pub content: SharedContentMode,
    /// Single-node morph or source/target cross-fade.
    pub transition: SharedTransitionMode,
    /// Behavior under `prefers-reduced-motion`.
    pub reduced_motion: ReducedMotionSharedMode,
    /// Top-layer or in-place painting during the flight.
    pub layer: SharedLayer,
    /// How long this node stays matchable after it unmounts, in milliseconds.
    pub departed_ttl_ms: DurationMs,
}

impl Default for SharedElementConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl SharedElementConfig {
    /// `ScaleCorrect` morph in the top layer, instant under reduced motion,
    /// [`DEFAULT_DEPARTED_TTL_MS`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            content: SharedContentMode::ScaleCorrect,
            transition: SharedTransitionMode::Morph,
            reduced_motion: ReducedMotionSharedMode::Instant,
            layer: SharedLayer::TopLayer,
            departed_ttl_ms: DurationMs(DEFAULT_DEPARTED_TTL_MS),
        }
    }

    /// Sets [`Self::content`].
    #[inline]
    pub const fn content(mut self, content: SharedContentMode) -> Self {
        self.content = content;
        self
    }

    /// Sets [`Self::transition`].
    #[inline]
    pub const fn transition(mut self, transition: SharedTransitionMode) -> Self {
        self.transition = transition;
        self
    }

    /// Sets [`Self::reduced_motion`].
    #[inline]
    pub const fn reduced_motion(mut self, mode: ReducedMotionSharedMode) -> Self {
        self.reduced_motion = mode;
        self
    }

    /// Sets [`Self::layer`].
    #[inline]
    pub const fn layer(mut self, layer: SharedLayer) -> Self {
        self.layer = layer;
        self
    }

    /// Sets [`Self::departed_ttl_ms`].
    #[inline]
    pub const fn departed_ttl_ms(mut self, ms: u32) -> Self {
        self.departed_ttl_ms = DurationMs(ms);
        self
    }
}

/// A node's layout-projection spec (`nv.motion` `projection` field, 9 words).
///
/// `layout_id == Key64(0)` means the node takes no part in shared-element transitions.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayoutProjection {
    /// Own layout animation.
    pub mode: LayoutAnimMode,
    /// Shared-element identity (already namespaced by any enclosing `LayoutGroup`).
    pub layout_id: Key64,
    /// Shared-element options (used when `layout_id` is set).
    pub shared: SharedElementConfig,
    /// Flight spring; `None` uses [`DEFAULT_PROJECTION_SPRING`].
    pub spring: Option<SpringSpec>,
}

impl LayoutProjection {
    /// Projection with `mode` and no `layout_id`.
    #[inline]
    pub const fn new(mode: LayoutAnimMode) -> Self {
        Self { mode, layout_id: Key64(0), shared: SharedElementConfig::new(), spring: None }
    }

    /// `true` when the spec does nothing (`None` mode and no `layout_id`).
    #[inline]
    pub const fn is_empty(&self) -> bool {
        matches!(self.mode, LayoutAnimMode::None) && self.layout_id.0 == 0
    }

    /// `true` when a `layout_id` is set.
    #[inline]
    pub const fn is_shared(&self) -> bool {
        self.layout_id.0 != 0
    }

    /// The flight spring ([`DEFAULT_PROJECTION_SPRING`] when unset).
    #[inline]
    pub fn spring_or_default(&self) -> SpringSpec {
        self.spring.unwrap_or(DEFAULT_PROJECTION_SPRING)
    }

    /// Decodes native-endian resource payload `bytes` (C-ABI commit views), or `None` when they
    /// are not valid words.
    pub fn decode_bytes(bytes: &[u8]) -> Option<Self> {
        let (chunks, rest) = bytes.as_chunks::<4>();
        if !rest.is_empty() || chunks.len() != WORDS {
            return None;
        }
        let w: [u32; WORDS] = core::array::from_fn(|i| u32::from_ne_bytes(chunks[i]));
        Self::validate(&w).then(|| decode(&w))
    }
}

const WORDS: usize = 9;
const HAS_SPRING: u32 = 1 << 16;
const HDR_KNOWN: u32 = 0xF1_FFFF;

fn decode(w: &[u32]) -> LayoutProjection {
    let nib = |shift: u32| (w[0] >> shift) & 0xF;
    let f = |i: usize| f32::from_bits(w[i]);
    LayoutProjection {
        mode: LayoutAnimMode::try_from_word(nib(0)).unwrap_or_default(),
        layout_id: Key64::from_halves(w[1], w[2]),
        shared: SharedElementConfig {
            content: SharedContentMode::try_from_word(nib(4)).unwrap_or_default(),
            transition: SharedTransitionMode::try_from_word(nib(8)).unwrap_or_default(),
            reduced_motion: ReducedMotionSharedMode::try_from_word(nib(12)).unwrap_or_default(),
            layer: SharedLayer::try_from_word(nib(20)).unwrap_or_default(),
            departed_ttl_ms: DurationMs(w[3]),
        },
        spring: (w[0] & HAS_SPRING != 0).then(|| SpringSpec {
            stiffness: f(4),
            damping: f(5),
            mass: f(6),
            rest_displacement: f(7),
            rest_velocity: f(8),
        }),
    }
}

/// Zero-copy view over validated [`LayoutProjection`] words: `[hdr, id_lo, id_hi, ttl_ms,
/// stiffness, damping, mass, rest_displacement, rest_velocity]`, `hdr = mode | content << 4 |
/// transition << 8 | reduced_motion << 12 | has_spring << 16 | layer << 20`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutProjectionView<'a>(&'a [u32]);

impl LayoutProjectionView<'_> {
    /// Decodes the spec.
    #[inline]
    pub fn get(self) -> LayoutProjection {
        decode(self.0)
    }
}

impl FlatResource for LayoutProjection {
    const KIND: Key64 = Key64::of("nv.res.layout_projection");
    type View<'a> = LayoutProjectionView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let s = self.shared;
        let spring = self.spring.unwrap_or(SpringSpec {
            stiffness: 0.0,
            damping: 0.0,
            mass: 0.0,
            rest_displacement: 0.0,
            rest_velocity: 0.0,
        });
        let hdr = u32::from(self.mode as u8)
            | u32::from(s.content as u8) << 4
            | u32::from(s.transition as u8) << 8
            | u32::from(s.reduced_motion as u8) << 12
            | if self.spring.is_some() { HAS_SPRING } else { 0 }
            | u32::from(s.layer as u8) << 20;
        let start = out.len();
        out.extend_from_slice(&[hdr, self.layout_id.lo(), self.layout_id.hi(), s.departed_ttl_ms.raw()]);
        out.extend(
            [spring.stiffness, spring.damping, spring.mass, spring.rest_displacement, spring.rest_velocity]
                .map(f32::to_bits),
        );
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let [hdr, .., s0, s1, s2, s3, s4] = *words else {
            return false;
        };
        if words.len() != WORDS || hdr & !HDR_KNOWN != 0 {
            return false;
        }
        let nib = |shift: u32| (hdr >> shift) & 0xF;
        let enums_ok = LayoutAnimMode::try_from_word(nib(0)).is_some()
            && SharedContentMode::try_from_word(nib(4)).is_some()
            && SharedTransitionMode::try_from_word(nib(8)).is_some()
            && ReducedMotionSharedMode::try_from_word(nib(12)).is_some()
            && SharedLayer::try_from_word(nib(20)).is_some();
        let f = f32::from_bits;
        let spring_ok = if hdr & HAS_SPRING != 0 {
            [s0, s1, s2].iter().all(|&w| f(w).is_finite() && f(w) > 0.0)
                && [s3, s4].iter().all(|&w| f(w).is_finite() && f(w) >= 0.0)
        } else {
            [s0, s1, s2, s3, s4].iter().all(|&w| w == 0)
        };
        enums_ok && spring_ok
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> LayoutProjectionView<'_> {
        LayoutProjectionView(words.as_slice())
    }
}

/// Sets `node`'s [`Motion`] layout projection (`None` or an empty spec clears it), keeping every
/// other [`Motion`] field and detaching the row once all fields are empty.
pub fn write_layout_projection(tx: &mut TxCore<'_>, node: NodeId, projection: Option<LayoutProjection>) {
    let res = projection.filter(|p| !p.is_empty());
    write_motion_field(tx, node, MotionField::Projection, res.is_some(), |m| {
        m.projection(res.as_ref());
    });
}

/// `node`'s current layout projection spec (`None` when unset).
pub fn read_layout_projection(store: &nativeview_store::NodeStore, node: NodeId) -> Option<LayoutProjection> {
    let row = store.try_row::<Motion>(node)?;
    store.resource::<LayoutProjection>(row.projection()).map(LayoutProjectionView::get)
}

impl ProjectionSource for nativeview_store::NodeStore {
    fn text_owners(&self) -> &[NodeId] {
        self.row_owners::<nativeview_tables::tables::TextContent>()
    }

    fn box_parent(&self, id: NodeId) -> Option<NodeId> {
        if self.is_inline(id) { None } else { self.parent(id) }
    }

    #[inline]
    fn is_live(&self, id: NodeId) -> bool {
        nativeview_store::NodeStore::is_live(self, id)
    }

    #[inline]
    fn projection(&self, id: NodeId) -> Option<LayoutProjection> {
        read_layout_projection(self, id).filter(|p| !p.is_empty())
    }

    #[inline]
    fn border_radius(&self, id: NodeId) -> f32 {
        self.try_row::<nativeview_tables::tables::Visual>(id).map_or(0.0, |v| v.border_radius())
    }

    #[inline]
    fn opacity(&self, id: NodeId) -> f32 {
        self.try_row::<nativeview_tables::tables::Visual>(id).map_or(1.0, |v| v.opacity())
    }

    #[inline]
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        authored_transform(self, id)
    }
}

/// `id`'s authored `Transform` row as a [`Transform2D`].
pub fn authored_transform(store: &nativeview_store::NodeStore, id: NodeId) -> Option<Transform2D> {
    store.try_row::<nativeview_tables::tables::Transform>(id).map(Transform2D::from_ref)
}
