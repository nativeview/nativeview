//! Built-in zero-allocation default [`GestureEngine`] (`DefaultGestureEngine`) and pluggable
//! process-wide default factory for [`crate::RuntimeBuilder`].
//!
//! Installing a default gesture engine on every non-headless [`crate::SurfaceRuntime`] ensures
//! Stage 2 pointer and trackpad samples arbitrate with core host scrolling out of the box (e.g.
//! multi-touch pinch/rotate and `nv.gesture`-bearing controls on AppKit, UIKit, Android, and
//! Flutter) without coupling `nativeview-runtime` to `nativeview-gestures`.
//!
//! Apps or hosts that load `nativeview-gestures` can register `RuntimeGestureEngine::new` via
//! [`register_default_gesture_engine`] so every newly built runtime (including C-ABI `rt_create`)
//! receives the full recognizer suite automatically.

use std::sync::RwLock;

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, NodeId, NvTrackpadPhase, NV_POINTER_ID_ALL, NV_TABLE_GESTURE};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{
    CoreRecognizer, PointerPhase, PointerSample, TrackpadSample,
};
use nativeview_engine::tracker::{PointerKey, PointerType, MAX_ACTIVE_POINTERS};
use nativeview_layout::{GestureEngine, GestureEngineCx};
use nativeview_store::{NodeStore, TableSlot};
use nativeview_tables::tables::Scroll;

/// Factory function constructing the default [`GestureEngine`] for new non-headless runtimes.
pub type DefaultGestureEngineFactory = fn() -> Box<dyn GestureEngine>;

static DEFAULT_FACTORY: RwLock<Option<DefaultGestureEngineFactory>> = RwLock::new(None);

/// Registers a process-wide factory used by [`crate::RuntimeBuilder`] when neither
/// [`crate::RuntimeBuilder::gesture_engine`] nor [`crate::RuntimeBuilder::without_gesture_engine`]
/// is called.
pub fn register_default_gesture_engine(factory: DefaultGestureEngineFactory) {
    let mut guard = DEFAULT_FACTORY.write().unwrap_or_else(|e| e.into_inner());
    *guard = Some(factory);
}

/// Clears any factory registered via [`register_default_gesture_engine`], restoring the built-in
/// [`DefaultGestureEngine`].
pub fn clear_default_gesture_engine() {
    let mut guard = DEFAULT_FACTORY.write().unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

/// Creates the default [`GestureEngine`] for a new non-headless runtime.
pub(crate) fn create_default_gesture_engine() -> Box<dyn GestureEngine> {
    let factory = {
        let guard = DEFAULT_FACTORY.read().unwrap_or_else(|e| e.into_inner());
        *guard
    };
    match factory {
        Some(make) => make(),
        None => Box::new(DefaultGestureEngine::new()),
    }
}

#[derive(Debug, Clone, Copy)]
struct ActiveContact {
    key: PointerKey,
    start_x: f32,
    start_y: f32,
    down_target: NodeId,
    gesture_node: NodeId,
    arbitrated: bool,
}

/// Built-in zero-allocation Stage 2 [`GestureEngine`] installed by default in `libnv_runtime`.
///
/// - When a store has no `nv.gesture` table (or a sample hits no gesture-bearing ancestor), every
///   callback exits in O(1) with zero heap allocations and zero arbitration requests.
/// - When contacts land on a node (or ancestor) carrying an `nv.gesture` table row, Stage 2
///   arbitrates cleanly against pending host scrolling:
///   - Multi-touch (2+ active contacts targeting a gesture node) cancels core scroll drag so
///     pinch/rotate/two-finger gestures are never stolen by scroll containers.
///   - Single-contact movement past `settings.slop_dp` while scroll is pending cancels the scroll
///     drag when the gesture target sits at or inside the nearest scroll container.
///   - Trackpad `Magnify` / `Rotate` over a gesture target cancels pending scroll drag.
#[derive(Debug, Clone)]
pub struct DefaultGestureEngine {
    settings: NvGestureSettings,
    contacts: [Option<ActiveContact>; MAX_ACTIVE_POINTERS],
    cached_store_id: u64,
    cached_gesture_slot: Option<TableSlot>,
}

impl Default for DefaultGestureEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DefaultGestureEngine {
    /// Creates a new idle [`DefaultGestureEngine`].
    pub const fn new() -> Self {
        Self {
            settings: NvGestureSettings::DEFAULT,
            contacts: [None; MAX_ACTIVE_POINTERS],
            cached_store_id: 0,
            cached_gesture_slot: None,
        }
    }

    #[inline]
    fn gesture_slot(&mut self, store: &NodeStore) -> Option<TableSlot> {
        let sid = store.instance_id();
        if self.cached_store_id == sid
            && let Some(slot) = self.cached_gesture_slot
            && store.table_storage(slot).is_some()
        {
            return Some(slot);
        }
        let slot = nativeview_store::slot_of(NV_TABLE_GESTURE)
            .filter(|&s| store.table_storage(s).is_some())
            .or_else(|| {
                store
                    .table_slots()
                    .find(|&s| store.table_key(s) == Some(NV_TABLE_GESTURE))
            });
        self.cached_store_id = sid;
        self.cached_gesture_slot = slot;
        slot
    }

    /// Prunes contacts whose `gesture_node` was removed or lost its `nv.gesture` table row
    /// before `active_count()` or arbitration consults them.
    #[inline]
    fn prune_stale_contacts(&mut self, store: &NodeStore, slot: Option<TableSlot>) {
        for entry in &mut self.contacts {
            if let Some(c) = *entry
                && (!store.is_live(c.gesture_node)
                    || slot.is_none_or(|s| !store.has_slot(c.gesture_node, s)))
            {
                *entry = None;
            }
        }
    }

    #[inline]
    fn nearest_gesture_node(store: &NodeStore, slot: TableSlot, start: NodeId) -> Option<NodeId> {
        let mut cur = Some(start);
        let mut depth = 0usize;
        while let Some(id) = cur {
            if depth >= 256 || !store.is_live(id) {
                break;
            }
            if store.has_slot(id, slot) {
                return Some(id);
            }
            cur = store.parent(id).filter(|&p| p != id);
            depth += 1;
        }
        None
    }

    /// Returns `true` when `gesture_node` is at or inside the nearest scroll container on the
    /// ancestor chain from `start` (so the gesture node has priority over outer scrolling).
    #[inline]
    fn gesture_precedes_scroll(store: &NodeStore, start: NodeId, gesture_node: NodeId) -> bool {
        let mut cur = Some(start);
        let mut depth = 0usize;
        while let Some(id) = cur {
            if depth >= 256 || !store.is_live(id) {
                break;
            }
            if id == gesture_node {
                return true;
            }
            if store.has::<Scroll>(id) {
                return false;
            }
            cur = store.parent(id).filter(|&p| p != id);
            depth += 1;
        }
        false
    }

    #[inline]
    fn active_count(&self) -> usize {
        self.contacts.iter().filter(|c| c.is_some()).count()
    }

    #[inline]
    fn find_contact_mut(&mut self, key: PointerKey) -> Option<&mut ActiveContact> {
        self.contacts
            .iter_mut()
            .flatten()
            .find(|c| c.key == key)
    }

    #[inline]
    fn remove_contact(&mut self, key: PointerKey) {
        for slot in &mut self.contacts {
            if slot.is_some_and(|c| c.key == key) {
                *slot = None;
            }
        }
    }

    #[inline]
    fn insert_contact(&mut self, contact: ActiveContact) {
        self.remove_contact(contact.key);
        if let Some(slot) = self.contacts.iter_mut().find(|s| s.is_none()) {
            *slot = Some(contact);
        }
    }
}

impl GestureEngine for DefaultGestureEngine {
    fn set_settings(&mut self, settings: NvGestureSettings) {
        self.settings = settings;
    }

    fn on_pointer(
        &mut self,
        cx: &mut GestureEngineCx<'_>,
        sample: &PointerSample,
        _out: &mut EventBatchBuf,
    ) {
        if sample.phase == PointerPhase::Cancel && sample.key.id == NV_POINTER_ID_ALL {
            self.contacts = [None; MAX_ACTIVE_POINTERS];
            return;
        }
        match sample.phase {
            PointerPhase::Down => {
                let slot = self.gesture_slot(cx.store);
                self.prune_stale_contacts(cx.store, slot);
                // Mouse chorded buttons: secondary press while primary is already active must
                // not clobber the active drag origin or target.
                if sample.key == PointerKey::MOUSE && self.find_contact_mut(sample.key).is_some() {
                    return;
                }
                if !sample.x.is_finite() || !sample.y.is_finite() {
                    return;
                }
                let Some(slot) = slot else {
                    return;
                };
                let Some(target) = cx.painted.or(cx.hit) else {
                    return;
                };
                let Some(gesture_node) = Self::nearest_gesture_node(cx.store, slot, target) else {
                    return;
                };
                self.insert_contact(ActiveContact {
                    key: sample.key,
                    start_x: sample.x,
                    start_y: sample.y,
                    down_target: target,
                    gesture_node,
                    arbitrated: false,
                });
                // Multi-touch on a gesture node immediately yields core scroll drag.
                if self.active_count() >= 2 {
                    cx.request_cancel_scroll();
                }
            }
            PointerPhase::Move => {
                let slot = self.gesture_slot(cx.store);
                self.prune_stale_contacts(cx.store, slot);
                let raw_slop = match sample.key.kind {
                    PointerType::Mouse => self.settings.mouse_drag_slop_px,
                    _ => self.settings.touch_slop_dp,
                };
                let slop = if raw_slop.is_finite() && raw_slop > 0.0 {
                    raw_slop
                } else {
                    match sample.key.kind {
                        PointerType::Mouse => NvGestureSettings::DEFAULT.mouse_drag_slop_px,
                        _ => NvGestureSettings::DEFAULT.touch_slop_dp,
                    }
                };
                let active_multi = self.active_count() >= 2;
                let Some(contact) = self.find_contact_mut(sample.key) else {
                    return;
                };
                if active_multi {
                    contact.arbitrated = true;
                    cx.request_cancel_scroll();
                    return;
                }
                if contact.arbitrated {
                    return;
                }
                let dx = sample.x - contact.start_x;
                let dy = sample.y - contact.start_y;
                if !dx.is_finite() || !dy.is_finite() || dx * dx + dy * dy <= slop * slop {
                    return;
                }
                let gesture_node = contact.gesture_node;
                let start = contact.down_target;
                if cx
                    .core_arena(sample.key)
                    .is_some_and(|a| a.scroll_pending)
                    && Self::gesture_precedes_scroll(cx.store, start, gesture_node)
                {
                    contact.arbitrated = true;
                    cx.request_cancel_scroll();
                }
            }
            PointerPhase::Up => {
                // Mouse chorded release: keep contact alive while another button remains pressed.
                if sample.key == PointerKey::MOUSE && sample.buttons != 0 {
                    return;
                }
                self.remove_contact(sample.key);
            }
            PointerPhase::Cancel => {
                self.remove_contact(sample.key);
            }
            PointerPhase::Leave => {}
        }
    }

    fn on_trackpad(
        &mut self,
        cx: &mut GestureEngineCx<'_>,
        sample: &TrackpadSample,
        _out: &mut EventBatchBuf,
    ) {
        if !matches!(sample.phase, NvTrackpadPhase::Began | NvTrackpadPhase::Changed) {
            return;
        }
        let Some(slot) = self.gesture_slot(cx.store) else {
            return;
        };
        let Some(target) = cx.painted.or(cx.hit) else {
            return;
        };
        if Self::nearest_gesture_node(cx.store, slot, target).is_some() {
            cx.request_cancel_scroll();
        }
    }

    fn tick(&mut self, _cx: &mut GestureEngineCx<'_>, _now_ms: u64, _out: &mut EventBatchBuf) {}

    #[inline]
    fn demand(&self, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }

    fn on_core_takeover(&mut self, key: PointerKey, _by: Option<CoreRecognizer>) {
        self.remove_contact(key);
    }

    fn reset(&mut self) {
        self.contacts = [None; MAX_ACTIVE_POINTERS];
        self.cached_store_id = 0;
        self.cached_gesture_slot = None;
    }
}

impl crate::surface::SurfaceRuntime {
    /// Removes any installed [`GestureEngine`] from this surface's scene, returning `true` when
    /// one was present.
    pub fn clear_gesture_engine(&mut self) -> Result<bool, crate::builder::RuntimeError> {
        self.with_write(|inner| {
            Ok(inner
                .state
                .scene
                .as_mut()
                .and_then(|scene| scene.clear_gesture_engine())
                .is_some())
        })
    }

    /// Returns `true` when this surface's scene currently has a [`GestureEngine`] installed.
    pub fn has_gesture_engine(&self) -> Result<bool, crate::builder::RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let _guard = self
            .core
            .lock
            .hit_read_guard()
            .ok_or(crate::builder::RuntimeError::SceneBusy)?;
        // SAFETY: Owner-thread affinity and `_guard` serialize reads against mutations.
        let inner = unsafe { &*self.core.inner.get() };
        Ok(inner
            .state
            .scene
            .as_ref()
            .is_some_and(|scene| scene.gesture_engine().is_some()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, RawPointerInput, SurfaceId,
        TimestampUs, ValidatedEvents, NV_POINTER_TYPE_MOUSE,
    };
    use nativeview_engine::{AppFrame, RuntimeApp, Viewport};
    use nativeview_layout::GestureEngine;
    use nativeview_store::wire::WireEncoder;
    use nativeview_store::{ChangeSet, Length, NodeStore};
    use nativeview_tables::tables::{register_core_tables, Layout};
    use nativeview_test_support::count_allocs;

    use super::*;
    use crate::builder::RuntimeBuilder;

    struct StaticBoxApp {
        wire: Vec<u8>,
        emitted: bool,
    }

    impl StaticBoxApp {
        fn new() -> Self {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            {
                let mut tx = store.tx();
                let box_node = tx.create();
                tx.set_children(NodeId::ROOT, &[box_node]);
                tx.edit::<Layout>(box_node)
                    .width(Length::points(120.0))
                    .height(Length::points(120.0));
                tx.commit_into(&mut changes);
            }
            let mut wire = Vec::new();
            WireEncoder::default().encode(&store, &changes, &mut wire);
            Self { wire, emitted: false }
        }
    }

    impl RuntimeApp for StaticBoxApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if self.emitted {
                AppFrame::Clean
            } else {
                self.emitted = true;
                AppFrame::Wire(&self.wire)
            }
        }
        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }
    }

    struct CountingEngine(Arc<AtomicUsize>);

    impl GestureEngine for CountingEngine {
        fn set_settings(&mut self, _: NvGestureSettings) {}
        fn on_pointer(
            &mut self,
            _: &mut GestureEngineCx<'_>,
            _: &PointerSample,
            _: &mut EventBatchBuf,
        ) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn on_trackpad(
            &mut self,
            _: &mut GestureEngineCx<'_>,
            _: &TrackpadSample,
            _: &mut EventBatchBuf,
        ) {
        }
        fn tick(&mut self, _: &mut GestureEngineCx<'_>, _: u64, _: &mut EventBatchBuf) {}
        fn demand(&self, _: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn on_core_takeover(&mut self, _: PointerKey, _: Option<CoreRecognizer>) {}
        fn reset(&mut self) {}
    }

    #[test]
    fn runtime_builder_installs_default_gesture_engine_and_supports_opt_out() {
        register_core_tables();
        let rt_default = RuntimeBuilder::new()
            .viewport(Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 })
            .build();
        assert!(
            rt_default.has_gesture_engine().expect("has_gesture_engine"),
            "RuntimeBuilder must install a GestureEngine by default"
        );

        let rt_opt_out = RuntimeBuilder::new()
            .without_gesture_engine()
            .viewport(Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 })
            .build();
        assert!(
            !rt_opt_out.has_gesture_engine().expect("has_gesture_engine"),
            "without_gesture_engine() must leave scene without a gesture engine"
        );

        let hits = Arc::new(AtomicUsize::new(0));
        let mut rt_custom = RuntimeBuilder::new()
            .gesture_engine(Box::new(CountingEngine(Arc::clone(&hits))))
            .viewport(Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 })
            .app(Box::new(StaticBoxApp::new()))
            .build();
        assert!(rt_custom.has_gesture_engine().expect("has_gesture_engine"));
        let _ = rt_custom.tick_ex(0.0, 0).expect("layout tick");
        let mut batch = EventBatchBuf::new();
        batch.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(1_000),
            event: InteractionEvent::PointerDown,
            x: 10.0,
            y: 10.0,
            pointer_id: 1,
            buttons: 1,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::default(),
        });
        let _ = rt_custom.dispatch_events(batch.as_validated());
        assert_eq!(hits.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn default_gesture_engine_idle_ticks_and_pointer_dispatch_allocate_zero() {
        register_core_tables();
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 })
            .app(Box::new(StaticBoxApp::new()))
            .build();
        let _ = rt.tick_ex(0.016, 16).expect("warm tick");

        let mut down = EventBatchBuf::new();
        down.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(32_000),
            event: InteractionEvent::PointerDown,
            x: 20.0,
            y: 20.0,
            pointer_id: 1,
            buttons: 1,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::default(),
        });
        let mut up = EventBatchBuf::new();
        up.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(48_000),
            event: InteractionEvent::PointerUp,
            x: 20.0,
            y: 20.0,
            pointer_id: 1,
            buttons: 0,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::default(),
        });
        // Warm pointer buffers once.
        let _ = rt.dispatch_events(down.as_validated());
        let _ = rt.dispatch_events(up.as_validated());
        let _ = rt.tick_ex(0.016, 64).expect("warm tick 2");

        // Positive control probe: prove CountingAlloc is active on this thread.
        let (_, probe) = count_allocs(|| {
            let b = Box::new(42u64);
            std::hint::black_box(&*b);
        });
        assert!(probe >= 1, "CountingAlloc positive probe must observe >= 1 allocation");

        let (_, idle_allocs) = count_allocs(|| {
            for i in 0..8u64 {
                let _ = rt.tick_ex(0.016, 100 + i * 16).expect("idle tick");
            }
        });
        assert_eq!(idle_allocs, 0, "idle ticks with DefaultGestureEngine must allocate 0 bytes");

        let (_, pointer_allocs) = count_allocs(|| {
            let _ = rt.dispatch_events(down.as_validated());
            let _ = rt.dispatch_events(up.as_validated());
        });
        assert_eq!(
            pointer_allocs, 0,
            "pointer dispatch with DefaultGestureEngine on non-gesture scene must allocate 0 bytes"
        );
    }
}
