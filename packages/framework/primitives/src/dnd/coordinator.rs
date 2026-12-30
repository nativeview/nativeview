//! Reactive [`DragDropCoordinator`] handle and zero-allocation steady-state signal
//! synchronization (including in-place announcement buffer reuse).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_engine::ext::frame::TickDemand;
use nativeview_reactive::{
    Callback, LocalSignal, StoredValue, Trigger, provide_context, try_use_context,
};
use nativeview_store::{NodeId, NodeStore, Transaction};
use nativeview_tables::tables::Scroll;

use super::auto_scroll::ScrollStep;
use super::collision::{CollisionAlgorithm, CollisionDetector, CollisionHit};
use super::engine::DragDropEngine;
use super::geometry::{DndContainerId, DndItemId, DndPoint, DndRect, DropPosition};
use super::keyboard::DndAnnouncements;
use super::surface_hub::CoordinatorDriverModifier;
use super::types::{
    ContainerDescriptor, DndEvent, DragDropConfig, DragOverlayPose, ItemDescriptor,
};

const MAX_SCROLL_STEPS_PER_FRAME: usize = 8;

#[derive(Default)]
struct PendingScrollQueue {
    steps: [Option<ScrollStep>; MAX_SCROLL_STEPS_PER_FRAME],
    len: usize,
}

impl PendingScrollQueue {
    fn push(&mut self, step: ScrollStep) {
        // A newer step says more than one of the same container that nobody took.
        let known = self.steps[..self.len].iter().position(|known| known.is_some_and(|known| known.container_id == step.container_id));
        let at = known.unwrap_or(self.len);
        if let Some(slot) = self.steps.get_mut(at) {
            *slot = Some(step);
            self.len = self.len.max(at + 1);
        }
    }

    fn drain_into(&mut self, tx: &mut Transaction<'_>) {
        for slot in self.steps[..self.len].iter_mut() {
            if let Some(step) = slot.take()
                && !step.node_id.is_null()
                && tx.store().is_live(step.node_id)
            {
                let seq = tx
                    .store()
                    .try_row::<Scroll>(step.node_id)
                    .map_or(1, |sc| sc.requested_scroll_seq().wrapping_add(1).max(1));
                tx.edit::<Scroll>(step.node_id)
                    .requested_scroll_x(Some(step.next_scroll_x))
                    .requested_scroll_y(Some(step.next_scroll_y))
                    .requested_scroll_seq(seq);
            }
        }
        self.len = 0;
    }
}

/// Scrolls a container to a place.
pub(super) type Scroller = Rc<dyn Fn(f32, f32)>;

struct CoordinatorInner {
    engine: RefCell<DragDropEngine>,
    scroll_queue: RefCell<PendingScrollQueue>,
    /// Those of the containers that nobody else may scroll.
    scrollers: RefCell<Vec<(DndContainerId, Scroller)>>,
    on_event: RefCell<Option<Callback<DndEvent>>>,
    provider_on_event: RefCell<Option<Callback<DndEvent>>>,
    last_ann_seq: Cell<u64>,
    explicit_reduced_motion: Cell<bool>,
    os_reduced_motion: Cell<bool>,
}

/// Reactive `Copy` handle coordinating cross-container drag-and-drop and sorting across all
/// descendant containers and items inside a `dnd::Root`.
#[derive(Clone, Copy)]
pub struct DragDropCoordinator {
    inner: StoredValue<Rc<CoordinatorInner>>,
    active_item: LocalSignal<Option<DndItemId>>,
    active_target: LocalSignal<Option<CollisionHit>>,
    overlay_pose: LocalSignal<DragOverlayPose>,
    announcement: LocalSignal<String>,
    scroll_trigger: Trigger,
    held: LocalSignal<bool>,
}

impl DragDropCoordinator {
    /// Creates a new scope-bound coordinator initialized with `config`.
    pub fn new(config: DragDropConfig, on_event: Option<Callback<DndEvent>>) -> Self {
        let explicit_rm = config.reduced_motion;
        let inner = Rc::new(CoordinatorInner {
            engine: RefCell::new(DragDropEngine::new(config)),
            scroll_queue: RefCell::new(PendingScrollQueue::default()),
            scrollers: RefCell::new(Vec::new()),
            on_event: RefCell::new(on_event),
            provider_on_event: RefCell::new(None),
            last_ann_seq: Cell::new(0),
            explicit_reduced_motion: Cell::new(explicit_rm),
            os_reduced_motion: Cell::new(false),
        });
        Self {
            inner: StoredValue::new(inner),
            active_item: LocalSignal::new(None),
            active_target: LocalSignal::new(None),
            overlay_pose: LocalSignal::new(DragOverlayPose::default()),
            announcement: LocalSignal::new(String::with_capacity(256)),
            scroll_trigger: Trigger::new(),
            held: LocalSignal::new(false),
        }
    }

    /// Returns the active [`DragDropConfig`].
    pub fn config(&self) -> DragDropConfig {
        self.with_engine(DragDropEngine::config)
    }

    /// Updates the coordinator's [`DragDropConfig`], preserving live OS `ReducedMotion`.
    pub fn set_config(&self, mut config: DragDropConfig) {
        let _ = self.inner.try_with(|rc| {
            rc.explicit_reduced_motion.set(config.reduced_motion);
            config.reduced_motion = config.reduced_motion || rc.os_reduced_motion.get();
            rc.engine.borrow_mut().set_config(config);
        });
        self.sync_pose_only();
    }

    /// Updates the built-in collision detector.
    pub fn set_detector(&self, detector: CollisionDetector) {
        self.with_engine_mut(|e| e.set_detector(detector));
    }

    /// Installs or clears a custom pluggable [`CollisionAlgorithm`].
    pub fn set_custom_detector(&self, detector: Option<Box<dyn CollisionAlgorithm>>) {
        self.with_engine_mut(|e| e.set_custom_detector(detector));
    }

    /// Installs or clears a custom localized [`DndAnnouncements`] formatter.
    pub fn set_announcements(&self, announcements: Option<Box<dyn DndAnnouncements>>) {
        self.with_engine_mut(|e| e.set_announcements(announcements));
    }

    /// Updates the ambient OS reduced-motion preference and republishes the active overlay pose.
    pub fn set_reduced_motion(&self, os_reduced: bool) {
        let _ = self.inner.try_with(|rc| {
            rc.os_reduced_motion.set(os_reduced);
            let effective = os_reduced || rc.explicit_reduced_motion.get();
            rc.engine.borrow_mut().set_reduced_motion(effective);
        });
        self.sync_pose_only();
    }

    /// Binds an additional provider-level `on_event` callback (cleared on provider unmount).
    pub(crate) fn set_provider_on_event(&self, cb: Option<Callback<DndEvent>>) {
        let _ = self.inner.try_with(|rc| {
            *rc.provider_on_event.borrow_mut() = cb;
        });
    }

    /// Returns `true` when an item is actively being dragged (reactive read).
    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.active_item.get().is_some()
    }

    /// Whether people press an item, drag it, or have just let go of it (reactive read).
    pub(super) fn is_held(&self) -> bool {
        self.held.get()
    }

    /// How far everything around the root is scrolled, as [`DragDropEngine::set_outer_scroll`] wants to know it.
    pub(super) fn set_outer_scroll(&self, outer: Option<(f32, f32)>) {
        let ev = self.with_engine_mut(|e| e.set_outer_scroll(outer.map(|(x, y)| DndPoint::new(x, y)), 0));
        self.sync_after_mutation(ev);
    }

    /// Returns the currently dragged item identifier (reactive read).
    #[inline]
    pub fn active_item(&self) -> Option<DndItemId> {
        self.active_item.get()
    }

    /// Returns `true` when `item` is the item currently being dragged (reactive read).
    #[inline]
    pub fn is_item_dragging(&self, item: DndItemId) -> bool {
        self.active_item.get() == Some(item)
    }

    /// Returns the active drop collision hit (reactive read).
    #[inline]
    pub fn active_target(&self) -> Option<CollisionHit> {
        self.active_target.get()
    }

    /// Returns `true` when `container` is currently the active drop target (reactive read).
    #[inline]
    pub fn is_container_over(&self, container: DndContainerId) -> bool {
        self.active_target
            .get()
            .is_some_and(|hit| hit.container == container)
    }

    /// Returns the active [`DropPosition`] when `item` inside `container` is currently targeted.
    #[inline]
    pub fn drop_position_for(
        &self,
        container: DndContainerId,
        item: Option<DndItemId>,
    ) -> Option<DropPosition> {
        let hit = self.active_target.get()?;
        (hit.container == container && hit.item == item).then_some(hit.position)
    }

    /// Returns the live floating [`DragOverlayPose`] (reactive read).
    #[inline]
    pub fn overlay_pose(&self) -> DragOverlayPose {
        self.overlay_pose.get()
    }

    /// Returns the latest ARIA live-region announcement text (reactive read).
    #[inline]
    pub fn live_announcement(&self) -> String {
        self.announcement.get()
    }

    /// Returns `true` if a trailing click after a completed drag is currently armed.
    pub fn should_suppress_click(&self, now_ms: u64) -> bool {
        self.with_engine(|e| e.should_suppress_click(now_ms))
    }

    /// Consumes single-use trailing-click suppression if `press_node` belongs to the dragged
    /// item's subtree.
    pub fn consume_suppressed_click(
        &self,
        store: &NodeStore,
        press_node: NodeId,
        now_ms: u64,
    ) -> bool {
        self.with_engine_mut(|e| e.consume_suppressed_click(store, press_node, now_ms))
    }

    /// Registers or updates a droppable container.
    pub fn register_container(&self, desc: ContainerDescriptor) {
        let cap = self.with_engine_mut(|e| {
            e.register_container(desc);
            e.announcement_capacity()
        });
        self.reserve_live_announcement(cap);
        self.sync_after_mutation(None);
    }

    /// Unregisters a container (safe mid-drag).
    pub fn unregister_container(&self, id: DndContainerId, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.unregister_container(id, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Updates a container's measured layout rectangle.
    pub fn update_container_rect(&self, id: DndContainerId, rect: DndRect) {
        self.update_container_rect_at(id, rect, 0);
    }

    /// Updates a container's measured layout rectangle at timestamp `now_ms`.
    pub fn update_container_rect_at(&self, id: DndContainerId, rect: DndRect, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.update_container_rect_at(id, rect, now_ms));
        if ev.is_some() || self.is_dragging_untracked() {
            self.sync_after_mutation(ev);
        }
    }

    /// Updates a container's scroll offsets and content dimensions.
    pub fn update_container_scroll(
        &self,
        id: DndContainerId,
        scroll_x: f32,
        scroll_y: f32,
        content_width: f32,
        content_height: f32,
    ) {
        self.update_container_scroll_at(id, scroll_x, scroll_y, content_width, content_height, 0);
    }

    /// Updates a container's scroll offsets and content dimensions at timestamp `now_ms`.
    pub fn update_container_scroll_at(
        &self,
        id: DndContainerId,
        scroll_x: f32,
        scroll_y: f32,
        content_width: f32,
        content_height: f32,
        now_ms: u64,
    ) {
        let ev = self.with_engine_mut(|e| {
            e.update_container_scroll_at(
                id,
                scroll_x,
                scroll_y,
                content_width,
                content_height,
                now_ms,
            )
        });
        if ev.is_some() || self.is_dragging_untracked() {
            self.sync_after_mutation(ev);
        }
    }

    /// What scrolls a container, or `None` if its node is asked to.
    pub(super) fn set_scroller(&self, id: DndContainerId, scroller: Option<Scroller>) {
        let _is_there = self.inner.try_with(|rc| {
            let mut scrollers = rc.scrollers.borrow_mut();
            scrollers.retain(|(known, _)| *known != id);
            scrollers.extend(scroller.map(|scroller| (id, scroller)));
        });
    }

    /// Whether people can pick an item up.
    pub(super) fn can_drag(&self, id: DndItemId) -> bool {
        self.with_engine(|e| e.items.iter().any(|item| item.desc.id == id && !item.desc.disabled))
    }

    /// Allocates a unique registration token for one mounted `Sortable` instance.
    pub fn alloc_item_registration_token(&self) -> u64 {
        self.with_engine_mut(DragDropEngine::alloc_registration_token)
    }

    /// Registers or updates a draggable/sortable item.
    pub fn register_item(&self, desc: ItemDescriptor) {
        let cap = self.with_engine_mut(|e| {
            e.register_item(desc);
            e.announcement_capacity()
        });
        self.reserve_live_announcement(cap);
        self.sync_after_mutation(None);
    }

    /// Registers or updates an item owned by `reg_token`.
    pub fn register_item_owned(&self, desc: ItemDescriptor, reg_token: u64) {
        let cap = self.with_engine_mut(|e| {
            e.register_item_owned(desc, reg_token);
            e.announcement_capacity()
        });
        self.reserve_live_announcement(cap);
        self.sync_after_mutation(None);
    }

    /// Unregisters an item (safe mid-drag).
    pub fn unregister_item(&self, id: DndItemId, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.unregister_item(id, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Unregisters `id` only if `reg_token` still matches the active registration, syncing
    /// reactive state whenever an entry is removed (including cleared hovered targets).
    pub fn unregister_item_if(&self, id: DndItemId, reg_token: u64, now_ms: u64) {
        let (removed, ev) = self.with_engine_mut(|e| e.unregister_item_if(id, reg_token, now_ms));
        if removed {
            self.sync_after_mutation(ev);
        }
    }

    /// Updates an item's measured layout rectangle.
    pub fn update_item_rect(&self, id: DndItemId, rect: DndRect) {
        self.update_item_rect_at(id, rect, 0);
    }

    /// Updates an item's measured layout rectangle at timestamp `now_ms`.
    pub fn update_item_rect_at(&self, id: DndItemId, rect: DndRect, now_ms: u64) {
        self.update_item_rect_from(id, None, NodeId::NULL, rect, now_ms);
    }

    /// Updates an item's measured layout rectangle carrying container & scene node identity.
    pub fn update_item_rect_from(
        &self,
        id: DndItemId,
        container: Option<DndContainerId>,
        node_id: NodeId,
        rect: DndRect,
        now_ms: u64,
    ) {
        let ev =
            self.with_engine_mut(|e| e.update_item_rect_from(id, container, node_id, rect, now_ms));
        if ev.is_some() || self.is_dragging_untracked() {
            self.sync_after_mutation(ev);
        }
    }

    /// Feeds primary pointer down on `item`.
    pub fn pointer_down(
        &self,
        item: DndItemId,
        pointer_id: u32,
        pointer_type: u8,
        point: DndPoint,
        now_ms: u64,
    ) {
        let ev =
            self.with_engine_mut(|e| e.pointer_down(item, pointer_id, pointer_type, point, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Activates a pending touch drag from the host gesture arena's `LongPress` recognizer.
    pub fn force_activate_touch_gesture(&self, item: DndItemId, point: DndPoint, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.force_activate_touch_gesture(item, point, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Cancels a pending (unactivated) touch drag when the host scroll arena takes over.
    pub fn cancel_pending_touch_gesture(&self, item: DndItemId) {
        self.with_engine_mut(|e| e.cancel_pending_touch_gesture(item));
        self.sync_held();
    }

    /// Feeds pointer movement (strictly zero-allocation in steady state, including across
    /// target-transition announcements).
    pub fn pointer_move(&self, pointer_id: u32, point: DndPoint, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.pointer_move(pointer_id, point, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Feeds primary pointer release.
    pub fn pointer_up(&self, pointer_id: u32, point: DndPoint, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.pointer_up(pointer_id, point, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Feeds pointer cancellation or capture loss.
    pub fn pointer_cancel(&self, pointer_id: u32, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.pointer_cancel(pointer_id, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Feeds a keyboard DnD command on `item`, returning `true` when the key was handled.
    pub fn handle_key(&self, item: DndItemId, key: &str, now_ms: u64) -> bool {
        let ev = self.with_engine_mut(|e| e.handle_key(item, key, now_ms));
        let handled = ev.is_some();
        self.sync_after_mutation(ev);
        handled
    }

    /// Cancels any active drag and restores original position.
    pub fn cancel(&self, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.cancel(now_ms));
        self.sync_after_mutation(ev);
    }

    /// Advances frame timers (touch long-press, hover-expand, auto-scroll, drop settlement).
    pub fn tick(&self, now_ms: u64) -> bool {
        let mut steps = [ScrollStep {
            container_id: DndContainerId::NULL,
            node_id: NodeId::NULL,
            next_scroll_x: 0.0,
            next_scroll_y: 0.0,
            dx: 0.0,
            dy: 0.0,
        }; MAX_SCROLL_STEPS_PER_FRAME];

        let outcome = self.with_engine_mut(|e| e.tick(now_ms, &mut steps));
        if outcome.scroll_count > 0 {
            self.scroll(&steps[..outcome.scroll_count]);
        }
        if let Some(start_ev) = outcome.drag_start {
            self.sync_after_mutation(Some(start_ev));
        } else if let Some(over_ev) = outcome.drag_over {
            self.sync_after_mutation(Some(over_ev));
        } else if outcome.overlay_changed {
            self.sync_pose_only();
        }
        self.sync_held();
        if let Some(target) = outcome.hover_expand {
            self.emit_event(DndEvent::HoverExpand { target });
        }
        outcome.activated
            || outcome.hover_expand.is_some()
            || outcome.drag_over.is_some()
            || outcome.scroll_count > 0
            || outcome.overlay_changed
    }

    fn scroll(&self, steps: &[ScrollStep]) {
        let scroller = |id: DndContainerId| {
            let found = self.inner.try_with(|rc| {
                rc.scrollers.borrow().iter().find(|(known, _)| *known == id).map(|(_, scroller)| Rc::clone(scroller))
            });
            found.ok().flatten()
        };
        let mut has_asked = false;
        for step in steps {
            // Not while something is borrowed: it can scroll what this is in.
            if let Some(scroll_to) = scroller(step.container_id) {
                scroll_to(step.next_scroll_x, step.next_scroll_y);
            } else {
                has_asked |= self.inner.try_with(|rc| rc.scroll_queue.borrow_mut().push(*step)).is_ok();
            }
        }
        if has_asked {
            self.scroll_trigger.notify();
        }
    }

    pub(crate) fn mount_driver_modifier(self) -> CoordinatorDriverModifier {
        CoordinatorDriverModifier { coordinator: self }
    }

    pub(super) fn pointer_key(&self) -> Option<nativeview_engine::tracker::PointerKey> {
        self.with_engine(DragDropEngine::pointer_key)
    }

    pub(crate) fn is_dragging_untracked(&self) -> bool {
        self.with_engine(DragDropEngine::is_dragging)
    }

    pub(crate) fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.inner
            .try_with(|rc| rc.engine.borrow().next_tick_demand(now_ms))
            .unwrap_or(TickDemand::Idle)
    }

    pub(crate) fn track_scroll_flush(&self) {
        self.scroll_trigger.track();
    }

    pub(crate) fn drain_scroll_requests(&self, tx: &mut Transaction<'_>) {
        let _ = self.inner.try_with(|rc| {
            rc.scroll_queue.borrow_mut().drain_into(tx);
        });
    }

    fn reserve_live_announcement(&self, cap: usize) {
        let needs_grow = self
            .announcement
            .try_with_untracked(|s| s.capacity() < cap)
            .unwrap_or(false);
        if needs_grow {
            let _ = self.announcement.try_write(|dst| {
                let extra = cap.saturating_sub(dst.len());
                dst.reserve(extra);
            });
        }
    }

    fn sync_pose_only(&self) {
        let pose = self.with_engine(DragDropEngine::overlay_pose);
        let prev = self.overlay_pose.try_with_untracked(|p| *p).ok();
        if prev != Some(pose) {
            let _ = self.overlay_pose.try_set(pose);
        }
    }

    fn sync_held(&self) {
        self.held.set_if_changed(self.with_engine(DragDropEngine::is_held));
    }

    fn sync_after_mutation(&self, event: Option<DndEvent>) {
        self.sync_held();
        let (item, target, pose, ann_seq) = self.with_engine(|e| {
            (
                e.active_item(),
                e.active_target(),
                e.overlay_pose(),
                e.announcement_seq(),
            )
        });
        if self.active_item.try_with_untracked(|v| *v).ok() != Some(item) {
            let _ = self.active_item.try_set(item);
        }
        if self.active_target.try_with_untracked(|v| *v).ok() != Some(target) {
            let _ = self.active_target.try_set(target);
        }
        if self.overlay_pose.try_with_untracked(|v| *v).ok() != Some(pose) {
            let _ = self.overlay_pose.try_set(pose);
        }
        // Copy announcement into the pre-allocated LocalSignal<String> buffer in place (0-alloc).
        let _ = self.inner.try_with(|rc| {
            if rc.last_ann_seq.get() != ann_seq {
                rc.last_ann_seq.set(ann_seq);
                let eng = rc.engine.borrow();
                let src = eng.announcement();
                let _ = self.announcement.try_write(|dst| {
                    dst.clear();
                    dst.push_str(src);
                });
            }
        });
        if let Some(ev) = event {
            self.emit_event(ev);
        }
    }

    fn emit_event(&self, event: DndEvent) {
        let (cb1, cb2) = self
            .inner
            .try_with(|rc| (*rc.on_event.borrow(), *rc.provider_on_event.borrow()))
            .unwrap_or((None, None));
        if let Some(handler) = cb1 {
            let _ = handler.try_call(event);
        }
        if let Some(handler) = cb2 {
            let _ = handler.try_call(event);
        }
    }

    fn with_engine<R: Default>(&self, f: impl FnOnce(&DragDropEngine) -> R) -> R {
        self.inner
            .try_with(|rc| f(&rc.engine.borrow()))
            .unwrap_or_default()
    }

    fn with_engine_mut<R: Default>(&self, f: impl FnOnce(&mut DragDropEngine) -> R) -> R {
        self.inner
            .try_with(|rc| f(&mut rc.engine.borrow_mut()))
            .unwrap_or_default()
    }
}

/// Provides `coordinator` in the current reactive scope.
#[inline]
pub fn provide_dnd_coordinator(coordinator: DragDropCoordinator) {
    provide_context(coordinator);
}

/// Reads the enclosing [`DragDropCoordinator`], if mounted.
#[inline]
pub fn try_use_dnd_coordinator() -> Option<DragDropCoordinator> {
    try_use_context::<DragDropCoordinator>()
}

/// Reads the enclosing [`DragDropCoordinator`] or creates a standalone fallback coordinator.
#[inline]
pub fn use_dnd_coordinator() -> DragDropCoordinator {
    try_use_dnd_coordinator()
        .unwrap_or_else(|| DragDropCoordinator::new(DragDropConfig::default(), None))
}
