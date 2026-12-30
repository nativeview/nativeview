//! Configuration, lifecycle events, registration descriptors, overlay pose, and pure list
//! reorder/transfer helpers for [`super::engine::DragDropEngine`].

use nativeview_abi::Key64;
use nativeview_physics::SpringSpec;
use nativeview_store::NodeId;

use super::activation::PointerActivationConfig;
use super::auto_scroll::{AutoScrollConfig, ScrollContainerState};
use super::collision::{CollisionDetector, CollisionHit};
use super::geometry::{
    DndAxis, DndContainerId, DndItemId, DndPoint, DndRect, DropPosition, DropZoneConfig,
};
use super::hover_expand::DEFAULT_HOVER_EXPAND_DELAY_MS;

/// Default drag-overlay elevation scale when an item is lifted.
pub const DEFAULT_LIFT_SCALE: f32 = 1.02;

/// Default maximum velocity-coupled tilt angle in degrees for the lifted overlay.
pub const DEFAULT_MAX_TILT_DEG: f32 = 3.5;

/// Default fade drop animation duration in milliseconds (also used under reduced motion).
pub const DEFAULT_DROP_FADE_MS: u32 = 140;

/// Drop settlement animation style when a drag ends or cancels.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DropAnimationKind {
    /// Spring-driven 4D FLIP fly-back from release pose to destination (or origin on cancel).
    #[default]
    SpringFlyBack = 0,
    /// Smooth opacity fade-out in place without spatial travel.
    Fade = 1,
    /// Immediate dismissal with zero animation frames.
    None = 2,
}

/// Input modality that initiated the active drag.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DragInputMode {
    /// Mouse, pen, or touch long-press pointer drag.
    #[default]
    Pointer = 0,
    /// Keyboard Space/Enter + Arrow-key drag.
    Keyboard = 1,
}

/// Configuration for [`super::engine::DragDropEngine`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragDropConfig {
    /// Collision algorithm used to resolve active drop targets.
    pub detector: CollisionDetector,
    /// Pointer activation distance and touch long-press disambiguation rules.
    pub activation: PointerActivationConfig,
    /// Edge auto-scroll velocity ramp and edge-band depth.
    pub auto_scroll: AutoScrollConfig,
    /// Dwell delay in milliseconds before hovering a collapsible target emits `HoverExpand`.
    pub hover_expand_delay_ms: u32,
    /// Settlement animation played when dropping or cancelling.
    pub drop_animation: DropAnimationKind,
    /// Spring parameters used by [`DropAnimationKind::SpringFlyBack`].
    pub drop_spring: SpringSpec,
    /// Duration in milliseconds used by [`DropAnimationKind::Fade`] and reduced-motion drops.
    pub fade_duration_ms: u32,
    /// Whether OS `prefers-reduced-motion` is active (suppresses tilt and spring travel).
    pub reduced_motion: bool,
    /// Visual scale applied while lifted (`1.0` under reduced motion).
    pub lift_scale: f32,
    /// Peak subtle horizontal-velocity tilt in degrees (`0.0` under reduced motion).
    pub max_tilt_deg: f32,
}

impl Default for DragDropConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl DragDropConfig {
    /// Creates standard Apple-grade DnD defaults.
    #[inline]
    pub const fn new() -> Self {
        Self {
            detector: CollisionDetector::PointerWithinThenClosestCenter,
            activation: PointerActivationConfig::new(),
            auto_scroll: AutoScrollConfig::new(),
            hover_expand_delay_ms: DEFAULT_HOVER_EXPAND_DELAY_MS,
            drop_animation: DropAnimationKind::SpringFlyBack,
            drop_spring: SpringSpec::from_raw(520.0, 38.0, 1.0),
            fade_duration_ms: DEFAULT_DROP_FADE_MS,
            reduced_motion: false,
            lift_scale: DEFAULT_LIFT_SCALE,
            max_tilt_deg: DEFAULT_MAX_TILT_DEG,
        }
    }

    /// Sets the collision detector.
    #[inline]
    pub const fn detector(mut self, detector: CollisionDetector) -> Self {
        self.detector = detector;
        self
    }

    /// Sets the pointer/touch activation configuration.
    #[inline]
    pub const fn activation(mut self, activation: PointerActivationConfig) -> Self {
        self.activation = activation;
        self
    }

    /// Sets the edge auto-scroll configuration.
    #[inline]
    pub const fn auto_scroll(mut self, auto_scroll: AutoScrollConfig) -> Self {
        self.auto_scroll = auto_scroll;
        self
    }

    /// Sets the hover-hold auto-expand delay in milliseconds (`0` disables auto-expand).
    #[inline]
    pub const fn hover_expand_delay_ms(mut self, ms: u32) -> Self {
        self.hover_expand_delay_ms = ms;
        self
    }

    /// Sets the drop settlement animation style.
    #[inline]
    pub const fn drop_animation(mut self, kind: DropAnimationKind) -> Self {
        self.drop_animation = kind;
        self
    }

    /// Sets whether reduced motion is active.
    #[inline]
    pub const fn reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        self
    }

    /// Returns a copy with all floating-point parameters sanitized against `NaN`, infinities,
    /// and out-of-range negatives so downstream physics and clamp operations can never panic.
    #[inline]
    pub fn sanitized(mut self) -> Self {
        self.activation = self.activation.sanitized();
        self.auto_scroll = self.auto_scroll.sanitized();
        self.lift_scale = if self.lift_scale.is_finite() && self.lift_scale > 0.0 {
            self.lift_scale.clamp(0.5, 2.0)
        } else {
            DEFAULT_LIFT_SCALE
        };
        self.max_tilt_deg = if self.max_tilt_deg.is_finite() && self.max_tilt_deg >= 0.0 {
            self.max_tilt_deg.clamp(0.0, 45.0)
        } else {
            DEFAULT_MAX_TILT_DEG
        };
        self
    }
}

/// Live visual pose of the floating drag overlay (during drag and during drop settlement).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragOverlayPose {
    /// `true` while either dragging or playing a drop settlement animation.
    pub visible: bool,
    /// Active or settling item identifier.
    pub item: DndItemId,
    /// Current surface-space bounding rectangle of the lifted preview.
    pub rect: DndRect,
    /// Offset from `rect`'s top-left corner to the pointer grab point.
    pub grab_offset: DndPoint,
    /// Whether the preview makes room for the name that it is over, see [`ContainerDescriptor::is_label`].
    pub is_aside: bool,
    /// Uniform visual scale factor (`1.0` at rest, `lift_scale` while held).
    pub scale: f32,
    /// Subtle Z-rotation tilt in degrees (`0.0` under reduced motion or keyboard drag).
    pub tilt_deg: f32,
    /// Opacity in `0.0..=1.0`.
    pub opacity: f32,
    /// `true` while settling after release or cancel.
    pub is_dropping: bool,
    /// `true` when the settlement animation is returning after cancellation.
    pub cancelled: bool,
}

impl DragOverlayPose {
    /// How large a preview is while it is aside, and how far below the pointer it starts then.
    const ASIDE: (f32, f32) = (0.5, 28.0);

    /// Makes room for something that the preview would cover: how far it goes to the side and down from its place in
    /// the hand, and how large it is there. It stays under the pointer where people hold it.
    pub fn aside(&self) -> (f32, f32, f32) {
        let (scale, below) = Self::ASIDE;
        (self.grab_offset.x * (1.0 - scale), self.grab_offset.y + below, scale)
    }
}

impl Default for DragOverlayPose {
    fn default() -> Self {
        Self {
            visible: false,
            item: DndItemId::NULL,
            rect: DndRect::ZERO,
            grab_offset: DndPoint::ZERO,
            is_aside: false,
            scale: 1.0,
            tilt_deg: 0.0,
            opacity: 0.0,
            is_dropping: false,
            cancelled: false,
        }
    }
}

/// Lifecycle event emitted by [`super::engine::DragDropEngine`] transitions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DndEvent {
    /// Drag initiated via pointer threshold, touch long-press, or keyboard lift.
    DragStart {
        /// Dragged item identifier.
        item: DndItemId,
        /// Origin container identifier.
        from_container: DndContainerId,
        /// Original zero-based index in `from_container`.
        from_index: usize,
        /// Input modality (`Pointer` or `Keyboard`).
        mode: DragInputMode,
    },
    /// Active drop target changed (or cleared to `None`).
    DragOver {
        /// Dragged item identifier.
        item: DndItemId,
        /// New collision hit, if any.
        hit: Option<CollisionHit>,
    },
    /// Hovered collapsible container or item held continuously for `hover_expand_delay_ms`.
    HoverExpand {
        /// Key of the container or item to expand.
        target: Key64,
    },
    /// Drag committed cleanly onto a destination.
    DragEnd {
        /// Dragged item identifier.
        item: DndItemId,
        /// Origin container identifier.
        from_container: DndContainerId,
        /// Origin index in `from_container`.
        from_index: usize,
        /// Destination container identifier.
        to_container: DndContainerId,
        /// Resolved destination insertion index in `to_container`.
        to_index: usize,
        /// Directional drop position relative to `target_item` (or `On` for empty containers).
        position: DropPosition,
        /// Matched target item, or `None` when dropped onto an empty container surface.
        target_item: Option<DndItemId>,
    },
    /// Drag cancelled via Escape, pointer cancel, capture loss, or unmount.
    DragCancel {
        /// Dragged item identifier.
        item: DndItemId,
        /// Origin container to which the item returns.
        origin_container: DndContainerId,
        /// Original index inside `origin_container`.
        origin_index: usize,
    },
}

/// Outcome of one [`super::engine::DragDropEngine::tick`] frame advance.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DndTickOutcome {
    /// A pending touch long-press matured and activated drag on this tick.
    pub activated: bool,
    /// Exact [`DndEvent::DragStart`] emitted when a pending touch long-press matured on this tick.
    pub drag_start: Option<DndEvent>,
    /// A collapsible target matured its hover-hold dwell and should expand.
    pub hover_expand: Option<Key64>,
    /// Target changed due to auto-scroll shifting items beneath a stationary pointer.
    pub drag_over: Option<DndEvent>,
    /// Number of [`super::auto_scroll::ScrollStep`] entries written into the caller's slice.
    pub scroll_count: usize,
    /// `true` when the overlay pose changed (drop animation stepped or settled).
    pub overlay_changed: bool,
    /// `true` when a drop settlement animation finished on this tick.
    pub drop_settled: bool,
}

/// Registration metadata for one droppable / sortable container.
#[derive(Debug, Clone)]
pub struct ContainerDescriptor {
    /// Stable container identifier.
    pub id: DndContainerId,
    /// Backing scene node identifier (`NodeId::NULL` in pure unit tests).
    pub node_id: NodeId,
    /// Optional enclosing parent container identifier for nested scroll translation.
    pub parent_container: Option<DndContainerId>,
    /// Human-readable accessible name used in ARIA announcements (e.g. `"In Progress"`).
    pub label: String,
    /// Sorting axis (`Vertical`, `Horizontal`, `Grid`).
    pub axis: DndAxis,
    /// Right-to-left layout flag.
    pub rtl: bool,
    /// Where the layout put it on the surface, as if nothing was scrolled. The viewport of `scroll` is the same.
    pub rect: DndRect,
    /// Bitmask of accepted item groups (`u64::MAX` accepts all groups).
    pub accept_groups: u64,
    /// Whether dropping into this container is disabled.
    pub disabled: bool,
    /// Whether hovering this container triggers hover-hold auto-expand.
    pub collapsible: bool,
    /// Whether it is only the name of a place that people see elsewhere or not at all, like that of a closed folder.
    ///
    /// The preview would cover it. So it becomes small and hangs below the pointer while it is over the name, and goes
    /// into it on a drop.
    pub is_label: bool,
    /// Directional drop zone policy for container-level drops.
    pub zone: DropZoneConfig,
    /// Optional scroll state when this container is scrollable.
    pub scroll: Option<ScrollContainerState>,
}

impl ContainerDescriptor {
    /// Creates an enabled vertical container accepting all groups.
    pub fn new(id: DndContainerId, label: impl Into<String>) -> Self {
        Self {
            id,
            node_id: NodeId::NULL,
            parent_container: None,
            label: label.into(),
            axis: DndAxis::Vertical,
            rtl: false,
            rect: DndRect::ZERO,
            accept_groups: u64::MAX,
            disabled: false,
            collapsible: false,
            is_label: false,
            zone: DropZoneConfig::CONTAINER_ONLY,
            scroll: None,
        }
    }
}

/// Registration metadata for one draggable / sortable item.
#[derive(Debug, Clone)]
pub struct ItemDescriptor {
    /// Stable item identifier.
    pub id: DndItemId,
    /// Backing scene node identifier (`NodeId::NULL` in pure unit tests).
    pub node_id: NodeId,
    /// Owning container identifier.
    pub container: DndContainerId,
    /// Zero-based index inside `container`.
    pub index: usize,
    /// Human-readable accessible name used in ARIA announcements (e.g. `"Draft spec"`).
    pub label: String,
    /// Where the layout put it on the surface, as if nothing was scrolled.
    pub rect: DndRect,
    /// Whether dragging and dropping onto this item is disabled.
    pub disabled: bool,
    /// Directional drop zone policy (`SORTABLE` by default, `NESTED` for folders/trees).
    pub zone: DropZoneConfig,
    /// Group bitmask matched against target container `accept_groups` (default `1`).
    pub group: u64,
    /// Whether hovering this item triggers hover-hold auto-expand (e.g. collapsed folder row).
    pub collapsible: bool,
}

impl ItemDescriptor {
    /// Creates an enabled sortable item belonging to `container` at `index`.
    pub fn new(
        id: DndItemId,
        container: DndContainerId,
        index: usize,
        label: impl Into<String>,
    ) -> Self {
        Self {
            id,
            node_id: NodeId::NULL,
            container,
            index,
            label: label.into(),
            rect: DndRect::ZERO,
            disabled: false,
            zone: DropZoneConfig::SORTABLE,
            group: 1,
            collapsible: false,
        }
    }
}

/// Computes the exact insertion index in a destination list for a drop at `(target_index,
/// position)`, avoiding the classic off-by-one shift when moving downward within the same list.
#[inline]
pub fn resolve_insertion_index(
    same_container: bool,
    from_index: usize,
    target_index: usize,
    position: DropPosition,
    target_len: usize,
) -> usize {
    let raw = match position {
        DropPosition::Before => target_index,
        DropPosition::On => target_index.min(target_len),
        DropPosition::After => target_index.saturating_add(1),
    };
    if same_container {
        let adjusted = if from_index < raw {
            raw.saturating_sub(1)
        } else {
            raw
        };
        adjusted.min(target_len.saturating_sub(1))
    } else {
        raw.min(target_len)
    }
}

/// Reorders `items` in place by moving the element at `from` to `to`. Returns `true` if mutated.
pub fn reorder_vec<T>(items: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= items.len() || items.is_empty() {
        return false;
    }
    let dst = to.min(items.len() - 1);
    if from == dst {
        return false;
    }
    let item = items.remove(from);
    items.insert(dst, item);
    true
}

/// Transfers the item at `from_index` from `from` into `to` at `to_index` (clamped to `to.len()`),
/// returning the final inserted index or `None` if `from_index` was out of bounds.
pub fn transfer_item<T>(
    from: &mut Vec<T>,
    from_index: usize,
    to: &mut Vec<T>,
    to_index: usize,
) -> Option<usize> {
    if from_index >= from.len() {
        return None;
    }
    let item = from.remove(from_index);
    let dst = to_index.min(to.len());
    to.insert(dst, item);
    Some(dst)
}
