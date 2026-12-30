//! Pure, deterministic, zero-steady-state-allocation [`DragDropEngine`] core lifecycle:
//! multi-pointer safe tracking, pluggable collision queries, hover-expand dwell, and
//! velocity-preserving drop settlement.

mod pointer;

pub(super) use pointer::same_target;

use nativeview_engine::tracker::PointerKey;
use nativeview_physics::VelocityTracker;
use nativeview_store::{NodeId, NodeStore};

use super::activation::PointerActivator;
use super::auto_scroll::{AutoScrollRemainder, ScrollContainerState};
use super::collision::{CollisionAlgorithm, CollisionDetector, CollisionHit, CollisionTarget};
use super::geometry::{DndContainerId, DndItemId, DndPoint, DndRect};
use super::hover_expand::HoverExpandState;
use super::keyboard::DndAnnouncements;
use super::projection_bridge::SettlementDriver;
use super::types::{
    ContainerDescriptor, DragDropConfig, DragInputMode, DropAnimationKind, ItemDescriptor,
};

/// Incrementally cached container padding/gap metrics updated directly from slot 0 / slot 1 /
/// next-row rects (zero full-registry neighbor scans during relayout).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ContainerLayoutMetrics {
    pub slot0_rect: Option<DndRect>,
    pub slot1_rect: Option<DndRect>,
    pub pad_start: Option<f32>,
    pub pad_top: Option<f32>,
    pub main_gap: Option<f32>,
    pub row_gap: Option<f32>,
}

#[derive(Debug, Clone)]
pub(super) struct ContainerEntry {
    /// Its rectangles are where people see it.
    pub desc: ContainerDescriptor,
    /// Where the layout put it.
    pub laid_out: DndRect,
    /// Where the layout put its viewport, if that is not all of it.
    pub viewport: DndRect,
    pub order: u32,
    pub metrics: ContainerLayoutMetrics,
    /// Per-container `f64` fractional auto-scroll remainder preserved across item-only cache
    /// rebuilds and reset when the container disappears or its scroll position is externally set.
    pub scroll_rem: AutoScrollRemainder,
}

#[derive(Debug, Clone)]
pub(super) struct ItemEntry {
    /// Its rectangle is where people see it.
    pub desc: ItemDescriptor,
    /// Where the layout put it.
    pub laid_out: DndRect,
    pub order: u32,
    pub reg_token: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ActiveDrag {
    pub item: DndItemId,
    pub drag_node: NodeId,
    pub origin_container: DndContainerId,
    pub origin_index: usize,
    /// True original resting rectangle of the item (preserved across mid-flight re-grabs so
    /// cancelling always returns to the true origin slot).
    pub origin_rect: DndRect,
    /// Where the layout put that.
    pub origin_laid_out: DndRect,
    /// Live size of the lifted item preview.
    pub live_size: (f32, f32),
    pub group: u64,
    pub mode: DragInputMode,
    pub pointer: DndPoint,
    pub grab_offset: DndPoint,
    pub vx: VelocityTracker,
    pub vy: VelocityTracker,
    pub last_vel_x: f32,
    pub last_vel_y: f32,
    pub tilt_deg: f32,
    pub target: Option<CollisionHit>,
    pub kbd_container: DndContainerId,
    pub kbd_slot: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct DropSettlement {
    pub item: DndItemId,
    pub kind: DropAnimationKind,
    pub origin_container: DndContainerId,
    pub origin_index: usize,
    pub dest_container: DndContainerId,
    pub dest_index: usize,
    /// Where it flies to, as people see it.
    pub to_rect: DndRect,
    /// Where the layout has that.
    pub to_laid_out: DndRect,
    /// It goes into the name of something, where people see nothing of it any more.
    pub is_into_label: bool,
    /// Where people held it.
    pub grab_offset: DndPoint,
    /// Release-origin visual rect retained for post-drop measured-rect handoff.
    pub from_rect: DndRect,
    /// Release velocity `(vx, vy)` handed to `ProjectionEngine` on drop / delayed handoff.
    pub release_vel: (f32, f32),
    pub apply_release_vel: bool,
    /// `true` after a non-cancelled drop until a genuine destination measurement arrives or the
    /// bounded post-drop layout wait window expires.
    pub awaiting_measured_rect: bool,
    pub awaiting_frames: u8,
    /// Release timestamp in milliseconds anchoring the delayed-layout wait clock.
    pub release_ms: u64,
    /// Last rendered pose rectangle (updated each tick so mid-flight reduced-motion toggles fade
    /// smoothly from the live pose instead of jumping back to the release origin).
    pub last_pose_rect: DndRect,
    pub start_scale: f32,
    pub start_tilt_deg: f32,
    pub elapsed_ms: f32,
    pub fade_duration_ms: f32,
    pub cancelled: bool,
}

/// Headless, deterministic cross-container drag-and-drop and sortable coordinator engine.
pub struct DragDropEngine {
    pub(super) config: DragDropConfig,
    pub(super) custom_detector: Option<Box<dyn CollisionAlgorithm>>,
    pub(super) custom_announcements: Option<Box<dyn DndAnnouncements>>,
    pub(super) containers: Vec<ContainerEntry>,
    pub(super) items: Vec<ItemEntry>,
    /// How far everything around the root is scrolled, if somebody said so.
    pub(super) outer: Option<DndPoint>,
    /// Something was laid out or scrolled while nobody held anything, and nobody has looked where things are since.
    pub(super) is_behind: bool,
    /// The pointer whose drag was cancelled while people still hold it down, and what they dragged.
    pub(super) cancelled: Option<(PointerKey, NodeId)>,
    pub(super) collision_cache: Vec<CollisionTarget>,
    pub(super) scroll_cache: Vec<ScrollContainerState>,
    pub(super) scroll_remainders: Vec<AutoScrollRemainder>,
    pub(super) scroll_container_indices: Vec<usize>,
    pub(super) pending_item: Option<DndItemId>,
    pub(super) activator: PointerActivator,
    pub(super) hover_expand: HoverExpandState,
    pub(super) active: Option<ActiveDrag>,
    pub(super) settlement: Option<DropSettlement>,
    pub(super) settlement_driver: SettlementDriver,
    pub(super) last_tick_ms: Option<u64>,
    pub(super) last_event_ms: u64,
    pub(super) next_order: u32,
    pub(super) next_reg_token: u64,
    pub(super) announcement: String,
    pub(super) announcement_seq: u64,
}

impl Default for DragDropEngine {
    fn default() -> Self {
        Self::new(DragDropConfig::default())
    }
}

impl DragDropEngine {
    /// Creates a new engine with sanitized config and pre-warmed scratch buffers for zero-alloc
    /// drag tracking.
    pub fn new(config: DragDropConfig) -> Self {
        let config = config.sanitized();
        Self {
            activator: PointerActivator::new(config.activation),
            hover_expand: HoverExpandState::new(config.hover_expand_delay_ms),
            config,
            custom_detector: None,
            custom_announcements: None,
            containers: Vec::with_capacity(16),
            items: Vec::with_capacity(64),
            outer: None,
            is_behind: false,
            cancelled: None,
            collision_cache: Vec::with_capacity(80),
            scroll_cache: Vec::with_capacity(16),
            scroll_remainders: Vec::with_capacity(16),
            scroll_container_indices: Vec::with_capacity(16),
            pending_item: None,
            active: None,
            settlement: None,
            settlement_driver: SettlementDriver::new(),
            last_tick_ms: None,
            last_event_ms: 0,
            next_order: 1,
            next_reg_token: 1,
            announcement: String::with_capacity(256),
            announcement_seq: 0,
        }
    }

    /// Returns the active configuration.
    #[inline]
    pub const fn config(&self) -> DragDropConfig {
        self.config
    }

    /// Replaces the active configuration (sanitizing all float parameters) and syncs sub-machines.
    pub fn set_config(&mut self, config: DragDropConfig) {
        let config = config.sanitized();
        self.config = config;
        self.activator.set_config(config.activation);
        self.hover_expand.set_delay_ms(config.hover_expand_delay_ms);
    }

    /// Updates the built-in collision detector (clears any custom detector override).
    #[inline]
    pub fn set_detector(&mut self, detector: CollisionDetector) {
        self.config.detector = detector;
        self.custom_detector = None;
    }

    /// Installs or clears a custom pluggable [`CollisionAlgorithm`].
    pub fn set_custom_detector(&mut self, detector: Option<Box<dyn CollisionAlgorithm>>) {
        self.custom_detector = detector;
    }

    /// Installs or clears a custom localized [`DndAnnouncements`] formatter.
    pub fn set_announcements(&mut self, announcements: Option<Box<dyn DndAnnouncements>>) {
        self.custom_announcements = announcements;
    }

    /// Updates the OS `prefers-reduced-motion` flag.
    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.config.reduced_motion = reduced;
        self.settlement_driver.set_reduced_motion(reduced);
    }

    /// Returns `true` when an item is actively being dragged.
    #[inline]
    pub const fn is_dragging(&self) -> bool {
        self.active.is_some()
    }

    /// Whether people press an item, drag it, or have just let go of it.
    #[inline]
    pub fn is_held(&self) -> bool {
        self.active.is_some() || self.settlement.is_some() || self.activator.pointer_id().is_some()
    }

    /// Device and id of the contact pending activation or actively dragging.
    #[inline]
    pub fn pointer_key(&self) -> Option<PointerKey> {
        self.activator.pointer_key()
    }

    /// Returns the actively dragged item identifier, if any.
    #[inline]
    pub fn active_item(&self) -> Option<DndItemId> {
        self.active.map(|a| a.item)
    }

    /// Returns the active drop collision hit, if any.
    #[inline]
    pub fn active_target(&self) -> Option<CollisionHit> {
        self.active.and_then(|a| a.target)
    }

    /// Returns the active drag input modality, if dragging.
    #[inline]
    pub fn active_mode(&self) -> Option<DragInputMode> {
        self.active.map(|a| a.mode)
    }

    /// Returns the most recent ARIA live-region announcement text.
    #[inline]
    pub fn announcement(&self) -> &str {
        &self.announcement
    }

    /// Monotonic counter incremented on every new ARIA announcement.
    #[inline]
    pub const fn announcement_seq(&self) -> u64 {
        self.announcement_seq
    }

    /// Current byte capacity of the pre-sized announcement buffer.
    #[inline]
    pub fn announcement_capacity(&self) -> usize {
        self.announcement.capacity()
    }

    /// Ensures the announcement buffer can hold any combination of registered item/container
    /// labels without heap reallocation during active drag.
    pub(super) fn reserve_announcement_capacity(&mut self) {
        let max_item = self
            .items
            .iter()
            .map(|it| it.desc.label.len())
            .max()
            .unwrap_or(0);
        let max_container = self
            .containers
            .iter()
            .map(|c| c.desc.label.len())
            .max()
            .unwrap_or(0);
        let needed = (max_item
            .saturating_mul(2)
            .saturating_add(max_container)
            .saturating_add(128))
        .max(256);
        if self.announcement.capacity() < needed {
            let extra = needed.saturating_sub(self.announcement.len());
            self.announcement.reserve(extra);
        }
    }

    /// Returns `true` when a trailing click immediately after a pointer drag is armed.
    #[inline]
    pub const fn should_suppress_click(&self, now_ms: u64) -> bool {
        self.activator.should_suppress_click(now_ms)
    }

    /// Consumes armed single-use trailing-click suppression if `press_node` belongs to the
    /// dragged item's subtree.
    #[inline]
    pub fn consume_suppressed_click(
        &mut self,
        store: &NodeStore,
        press_node: NodeId,
        now_ms: u64,
    ) -> bool {
        self.activator
            .consume_suppressed_click(store, press_node, now_ms)
    }

    /// Whether a container is only the name of something, see [`ContainerDescriptor::is_label`].
    pub(super) fn is_label(&self, id: DndContainerId) -> bool {
        self.containers.iter().any(|it| it.desc.id == id && it.desc.is_label)
    }

    pub(super) fn clear_pending_pointer(&mut self) {
        self.pending_item = None;
        self.activator.reset();
    }
}
