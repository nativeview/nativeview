//! Per-container sparse [`ScrollPhysics`] table (`nv.scroll_physics`) and typed override enums.
//!
//! Containers without an attached [`ScrollPhysics`] row pay **0 bytes** of memory and inherit the
//! active surface physics engine's defaults (while still honoring `Scroll::paging` and
//! `Scroll::bounce`).

use nativeview_store::{NvTable, WordEnum};

/// Per-container boundary resistance override for [`ScrollPhysics`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollBoundaryMode {
    /// Inherit the surface physics engine's boundary behavior (and `Scroll::bounce`).
    #[default]
    Inherit = 0,
    /// Hard clamp at `[0..=max]` with zero rubber-band overscroll.
    Clamp = 1,
    /// Enable rubber-band overscroll bounce (still subject to `OverscrollBehavior::None`).
    Bounce = 2,
}

/// Per-container snap-point mode override for [`ScrollPhysics`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollSnapMode {
    /// Inherit the surface physics engine's snap behavior (auto-honoring `Scroll::paging`).
    #[default]
    Inherit = 0,
    /// Free scrolling with snapping disabled (overrides both engine snap and `Scroll::paging`).
    None = 1,
    /// Snap to multiples of the container's viewport extent (`PageSnap`).
    Page = 2,
    /// Snap to multiples of [`ScrollPhysics::snap_extent`] (falling back to viewport when `<= 0`).
    FixedExtent = 3,
}

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` per-millisecond momentum deceleration factor in `(0.0, 1.0)`
    /// (`<= 0.0` inherits the active surface physics engine's default).
    pub struct ScrollDecelerationPerMs(pub f32);
}

impl ScrollDecelerationPerMs {
    /// Returns the raw `f32` per-millisecond deceleration factor.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> f32 {
        self.0
    }

    /// Returns the raw `f32` per-millisecond deceleration factor.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> f32 {
        self.0
    }

    /// Encodes the deceleration factor into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0.to_bits()
    }
}

/// Optional per-container scroll physics overrides (`nv.scroll_physics`, sparse, 0 B when absent).
///
/// Attach via `nv_table:` on any scroll container (`VirtualList`, paging carousel, bottom sheet)
/// to customize bounce, snapping, deceleration, return spring stiffness, or smooth-wheel easing
/// independently from ancestor containers.
///
/// # Examples
///
/// ```rust
/// use nativeview_scroll_physics::{ScrollBoundaryMode, ScrollPhysics, ScrollSnapMode};
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let carousel = tx.create();
/// tx.set_children(NodeId::ROOT, &[carousel]);
/// tx.edit::<ScrollPhysics>(carousel)
///     .boundary(ScrollBoundaryMode::Bounce)
///     .snap_mode(ScrollSnapMode::Page);
/// tx.commit_into(&mut ChangeSet::default());
///
/// let row = store.try_row::<ScrollPhysics>(carousel).unwrap();
/// assert_eq!(row.snap_mode(), ScrollSnapMode::Page);
/// ```
#[derive(NvTable)]
#[nv_table(name = "nv.scroll_physics", storage = "sparse", flags = "publish")]
pub struct ScrollPhysics {
    /// Boundary resistance override (`Inherit | Clamp | Bounce`).
    #[effect(composite)]
    pub boundary: ScrollBoundaryMode,
    /// Snap-point mode override (`Inherit | None | Page | FixedExtent`).
    #[effect(composite)]
    pub snap_mode: ScrollSnapMode,
    /// Item extent in logical px for `ScrollSnapMode::FixedExtent` (`<= 0.0` = inherit/viewport).
    #[effect(composite)]
    pub snap_extent: f32,
    /// Per-millisecond momentum deceleration factor in `(0.0, 1.0)` (`<= 0.0` = inherit).
    #[effect(composite)]
    pub deceleration_per_ms: ScrollDecelerationPerMs,
    /// Critically-damped return/snap spring angular frequency in rad/s (`<= 0.0` = inherit).
    #[effect(composite)]
    pub spring_omega: f32,
    /// Smooth-wheel exponential easing time constant in seconds (`< 0.0` = inherit; `0.0` = instant).
    #[effect(composite)]
    #[default(-1.0)]
    pub wheel_smooth_tau: f32,
}

const _: () = assert!(ScrollPhysics::DESC.defaults.len() == 5);
