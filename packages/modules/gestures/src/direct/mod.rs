//! Stateful Direct-FFI implementation of [`crate::spec::GesturesHybrid`] exposing a headless
//! pointer arbiter arena backed directly by [`crate::GestureEngineState`] and [`NodeStore`].

mod convert;

use std::collections::HashMap;

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{DurationMs, EventBatchBuf, EventFlags, NodeId, NvModStatus, SurfaceId, TimestampUs};
use nativeview_engine::ext::gesture::{GestureState, PointerSample, TrackpadSample};
use nativeview_engine::tracker::PointerKey;
use nativeview_store::{ChangeSet, NodeStore};

use crate::spec::{
    FrameDemand, GestureArenaHandle, GestureCommandAction, GestureRecognizerState, GestureSettings,
    GestureSpecNode, GestureStepResult, GesturesHybrid, PointerInput, PointerKind, TrackpadInput,
    TreePriority as SpecTreePriority,
};
use crate::{GestureCommand, GestureEngineState, GestureEvent, GestureHost};

use convert::{
    compile_node_gestures, from_gesture_event, from_gesture_state, from_tick_demand,
    to_command_action, to_pointer_phase, to_pointer_type, to_trackpad_kind, to_trackpad_phase,
};

const HEADLESS_SURFACE: SurfaceId = SurfaceId::new(1, 0);

struct StepRequests {
    cancelled_scroll: bool,
    cancelled_context_menu: bool,
    taken_over_pointers: Vec<u32>,
}

struct HeadlessArenaHost<'a> {
    store: &'a NodeStore,
    hit: Option<NodeId>,
    scroll_pending: bool,
    viewport: [f32; 2],
    requests: &'a mut StepRequests,
}

impl GestureHost for HeadlessArenaHost<'_> {
    fn store(&self) -> &NodeStore { self.store }
    fn surface(&self) -> SurfaceId { HEADLESS_SURFACE }
    fn hit(&self) -> Option<NodeId> { self.hit }
    fn viewport(&self) -> [f32; 2] { self.viewport }
    fn scroll_pending(&self, _key: PointerKey) -> bool { self.scroll_pending }
    fn cancel_scroll(&mut self) { self.requests.cancelled_scroll = true; }
    fn cancel_context_menu(&mut self, _key: PointerKey) { self.requests.cancelled_context_menu = true; }
    fn take_over(&mut self, key: PointerKey, _timestamp: TimestampUs) {
        self.requests.taken_over_pointers.push(key.id);
    }
}

struct ArenaInstance {
    engine: GestureEngineState,
    store: NodeStore,
    viewport: [f32; 2],
    out: EventBatchBuf,
    next_target_id: u32,
    target_to_node: HashMap<u32, NodeId>,
    node_to_target: HashMap<NodeId, u32>,
    children_by_parent: HashMap<NodeId, Vec<NodeId>>,
    parent_by_node: HashMap<NodeId, NodeId>,
    last_now_ms: u64,
}

impl ArenaInstance {
    fn new(viewport_w: f32, viewport_h: f32) -> Self {
        Self {
            engine: GestureEngineState::new(),
            store: NodeStore::new(),
            viewport: [
                if viewport_w.is_finite() && viewport_w > 0.0 { viewport_w } else { 800.0 },
                if viewport_h.is_finite() && viewport_h > 0.0 { viewport_h } else { 600.0 },
            ],
            out: EventBatchBuf::with_capacity(64, 1024),
            next_target_id: 1,
            target_to_node: HashMap::new(),
            node_to_target: HashMap::new(),
            children_by_parent: HashMap::new(),
            parent_by_node: HashMap::new(),
            last_now_ms: 0,
        }
    }

    fn drain_outcomes(&self, reqs: StepRequests, now_ms: u64) -> GestureStepResult {
        let mut outcomes = Vec::new();
        for ev in self.out.as_validated().iter() {
            let Some(decoded) = GestureEvent::decode(&ev) else { continue };
            let target = self.node_to_target.get(&ev.node()).copied().unwrap_or(0);
            let slot = u32::from(ev.gesture_slot().unwrap_or(0));
            if let Some(outcome) = from_gesture_event(target, slot, decoded) {
                outcomes.push(outcome);
            }
        }
        GestureStepResult {
            outcomes,
            next_demand: from_tick_demand(self.engine.demand(now_ms)),
            cancelled_scroll: reqs.cancelled_scroll,
            cancelled_context_menu: reqs.cancelled_context_menu,
            taken_over_pointers: reqs.taken_over_pointers,
        }
    }
}

/// Stateful Direct-FFI implementation of [`GesturesHybrid`] managing headless gesture arenas.
pub struct DirectGesturesEngine {
    next_handle: u64,
    arenas: HashMap<u64, ArenaInstance>,
}

impl Default for DirectGesturesEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectGesturesEngine {
    /// Creates an empty headless gestures service with no open arenas.
    #[must_use]
    pub fn new() -> Self {
        Self { next_handle: 1, arenas: HashMap::new() }
    }

    #[inline]
    fn arena_mut(&mut self, handle: GestureArenaHandle) -> Result<&mut ArenaInstance, NvModStatus> {
        self.arenas.get_mut(&handle.0).ok_or(NvModStatus::NullHandle)
    }

    #[inline]
    fn arena(&self, handle: GestureArenaHandle) -> Result<&ArenaInstance, NvModStatus> {
        self.arenas.get(&handle.0).ok_or(NvModStatus::NullHandle)
    }
}

impl GesturesHybrid for DirectGesturesEngine {
    fn create_arena(
        &mut self,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Result<GestureArenaHandle, NvModStatus> {
        if !viewport_w.is_finite() || !viewport_h.is_finite() || viewport_w <= 0.0 || viewport_h <= 0.0 {
            return Err(NvModStatus::InvalidArg);
        }
        let id = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        self.arenas.insert(id, ArenaInstance::new(viewport_w, viewport_h));
        Ok(GestureArenaHandle(id))
    }

    fn destroy_arena(&mut self, arena: GestureArenaHandle) -> Result<(), NvModStatus> {
        self.arenas.remove(&arena.0).map(|_| ()).ok_or(NvModStatus::NullHandle)
    }

    fn live_arena_count(&mut self) -> u32 {
        self.arenas.len() as u32
    }

    fn set_viewport(
        &mut self,
        arena: GestureArenaHandle,
        width: f32,
        height: f32,
    ) -> Result<(), NvModStatus> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err(NvModStatus::InvalidArg);
        }
        self.arena_mut(arena)?.viewport = [width, height];
        Ok(())
    }

    fn set_settings(
        &mut self,
        arena: GestureArenaHandle,
        settings: GestureSettings,
    ) -> Result<(), NvModStatus> {
        if !settings.touch_slop_dp.is_finite()
            || !settings.mouse_drag_slop_px.is_finite()
            || !settings.min_fling_dp_s.is_finite()
            || settings.touch_slop_dp < 0.0
            || settings.mouse_drag_slop_px < 0.0
            || settings.min_fling_dp_s < 0.0
        {
            return Err(NvModStatus::InvalidArg);
        }
        self.arena_mut(arena)?.engine.set_settings(NvGestureSettings {
            touch_slop_dp: settings.touch_slop_dp,
            mouse_drag_slop_px: settings.mouse_drag_slop_px,
            long_press_ms: DurationMs(settings.long_press_ms),
            double_tap_ms: DurationMs(settings.double_tap_ms),
            min_fling_dp_s: settings.min_fling_dp_s,
            max_pointers: settings.max_pointers,
        });
        Ok(())
    }

    fn reset_arena(&mut self, arena: GestureArenaHandle) -> Result<(), NvModStatus> {
        self.arena_mut(arena)?.engine.reset();
        Ok(())
    }

    fn add_target(
        &mut self,
        arena: GestureArenaHandle,
        parent_target: Option<u32>,
        priority: SpecTreePriority,
        spec: GestureSpecNode,
    ) -> Result<u32, NvModStatus> {
        let compiled = compile_node_gestures(priority, spec)?;
        let a = self.arena_mut(arena)?;
        let parent_node = match parent_target {
            None => NodeId::ROOT,
            Some(pid) => *a.target_to_node.get(&pid).ok_or(NvModStatus::InvalidArg)?,
        };
        let mut tx = a.store.tx();
        let node = tx.create();
        compiled.write(&mut tx, node);
        let children = a.children_by_parent.entry(parent_node).or_default();
        children.push(node);
        tx.set_children(parent_node, children);
        tx.commit_into(&mut ChangeSet::default());

        let tid = a.next_target_id;
        a.next_target_id = a.next_target_id.wrapping_add(1).max(1);
        a.target_to_node.insert(tid, node);
        a.node_to_target.insert(node, tid);
        a.parent_by_node.insert(node, parent_node);
        Ok(tid)
    }

    fn set_target_gestures(
        &mut self,
        arena: GestureArenaHandle,
        target: u32,
        priority: SpecTreePriority,
        spec: GestureSpecNode,
    ) -> Result<(), NvModStatus> {
        let compiled = compile_node_gestures(priority, spec)?;
        let a = self.arena_mut(arena)?;
        let node = *a.target_to_node.get(&target).ok_or(NvModStatus::InvalidArg)?;
        let mut tx = a.store.tx();
        compiled.write(&mut tx, node);
        tx.commit_into(&mut ChangeSet::default());
        Ok(())
    }

    fn remove_target(&mut self, arena: GestureArenaHandle, target: u32) -> Result<(), NvModStatus> {
        let a = self.arena_mut(arena)?;
        let node = a.target_to_node.remove(&target).ok_or(NvModStatus::InvalidArg)?;
        a.node_to_target.remove(&node);
        if let Some(parent) = a.parent_by_node.remove(&node) {
            if let Some(siblings) = a.children_by_parent.get_mut(&parent) {
                siblings.retain(|&n| n != node);
                let mut tx = a.store.tx();
                tx.set_children(parent, siblings);
                tx.remove(node);
                tx.commit_into(&mut ChangeSet::default());
                return Ok(());
            }
        }
        let mut tx = a.store.tx();
        tx.remove(node);
        tx.commit_into(&mut ChangeSet::default());
        Ok(())
    }

    fn on_pointer(
        &mut self,
        arena: GestureArenaHandle,
        sample: PointerInput,
    ) -> Result<GestureStepResult, NvModStatus> {
        let a = self.arena_mut(arena)?;
        let hit = match sample.hit_target {
            Some(tid) => Some(*a.target_to_node.get(&tid).ok_or(NvModStatus::InvalidArg)?),
            None => None,
        };
        let core_sample = PointerSample {
            key: PointerKey::new(to_pointer_type(sample.pointer_kind), sample.pointer_id),
            phase: to_pointer_phase(sample.phase),
            button: sample.button as u8,
            buttons: sample.buttons as u16,
            x: sample.x,
            y: sample.y,
            primary: sample.primary,
            modifiers: EventFlags(sample.modifiers_mask & EventFlags::MOD_MASK.0),
            timestamp: TimestampUs(sample.timestamp_us),
            ext: None,
        };
        let now_ms = sample.timestamp_us / 1_000;
        a.last_now_ms = now_ms;
        a.out.clear();
        let mut reqs = StepRequests {
            cancelled_scroll: false,
            cancelled_context_menu: false,
            taken_over_pointers: Vec::new(),
        };
        {
            let mut host = HeadlessArenaHost {
                store: &a.store,
                hit,
                scroll_pending: sample.scroll_pending,
                viewport: a.viewport,
                requests: &mut reqs,
            };
            a.engine.on_pointer(&mut host, &core_sample, &mut a.out);
        }
        Ok(a.drain_outcomes(reqs, now_ms))
    }

    fn on_trackpad(
        &mut self,
        arena: GestureArenaHandle,
        sample: TrackpadInput,
    ) -> Result<GestureStepResult, NvModStatus> {
        let a = self.arena_mut(arena)?;
        let hit = match sample.hit_target {
            Some(tid) => Some(*a.target_to_node.get(&tid).ok_or(NvModStatus::InvalidArg)?),
            None => None,
        };
        let core_sample = TrackpadSample {
            kind: to_trackpad_kind(sample.kind),
            phase: to_trackpad_phase(sample.phase),
            x: sample.x,
            y: sample.y,
            delta: sample.delta,
            modifiers: EventFlags(sample.modifiers_mask & EventFlags::MOD_MASK.0),
            timestamp: TimestampUs(sample.timestamp_us),
        };
        let now_ms = sample.timestamp_us / 1_000;
        a.last_now_ms = now_ms;
        a.out.clear();
        let mut reqs = StepRequests {
            cancelled_scroll: false,
            cancelled_context_menu: false,
            taken_over_pointers: Vec::new(),
        };
        {
            let mut host = HeadlessArenaHost {
                store: &a.store,
                hit,
                scroll_pending: false,
                viewport: a.viewport,
                requests: &mut reqs,
            };
            a.engine.on_trackpad(&mut host, &core_sample, &mut a.out);
        }
        Ok(a.drain_outcomes(reqs, now_ms))
    }

    fn tick(
        &mut self,
        arena: GestureArenaHandle,
        now_ms: u64,
    ) -> Result<GestureStepResult, NvModStatus> {
        let a = self.arena_mut(arena)?;
        a.last_now_ms = now_ms;
        a.out.clear();
        let mut reqs = StepRequests {
            cancelled_scroll: false,
            cancelled_context_menu: false,
            taken_over_pointers: Vec::new(),
        };
        {
            let mut host = HeadlessArenaHost {
                store: &a.store,
                hit: None,
                scroll_pending: false,
                viewport: a.viewport,
                requests: &mut reqs,
            };
            a.engine.tick(&mut host, now_ms, &mut a.out);
        }
        Ok(a.drain_outcomes(reqs, now_ms))
    }

    fn send_command(
        &mut self,
        arena: GestureArenaHandle,
        target: u32,
        slot: u32,
        action: GestureCommandAction,
    ) -> Result<GestureStepResult, NvModStatus> {
        let a = self.arena_mut(arena)?;
        let node = *a.target_to_node.get(&target).ok_or(NvModStatus::InvalidArg)?;
        let slot_u16 = u16::try_from(slot).map_err(|_| NvModStatus::InvalidArg)?;
        a.engine.commands().push(GestureCommand {
            node,
            slot: slot_u16,
            action: to_command_action(action),
        });
        a.out.clear();
        let mut reqs = StepRequests {
            cancelled_scroll: false,
            cancelled_context_menu: false,
            taken_over_pointers: Vec::new(),
        };
        let now_ms = a.last_now_ms;
        {
            let mut host = HeadlessArenaHost {
                store: &a.store,
                hit: None,
                scroll_pending: false,
                viewport: a.viewport,
                requests: &mut reqs,
            };
            a.engine.apply_commands(&mut host, &mut a.out);
        }
        Ok(a.drain_outcomes(reqs, now_ms))
    }

    fn on_host_takeover(
        &mut self,
        arena: GestureArenaHandle,
        pointer_kind: PointerKind,
        pointer_id: u32,
    ) -> Result<(), NvModStatus> {
        self.arena_mut(arena)?
            .engine
            .on_host_takeover(PointerKey::new(to_pointer_type(pointer_kind), pointer_id));
        Ok(())
    }

    fn state_of(
        &mut self,
        arena: GestureArenaHandle,
        target: u32,
        slot: u32,
    ) -> Result<GestureRecognizerState, NvModStatus> {
        let a = self.arena(arena)?;
        let node = *a.target_to_node.get(&target).ok_or(NvModStatus::InvalidArg)?;
        let slot_u16 = u16::try_from(slot).map_err(|_| NvModStatus::InvalidArg)?;
        let st = a.engine.state_of(node, slot_u16).unwrap_or(GestureState::Undetermined);
        Ok(from_gesture_state(st))
    }

    fn demand(
        &mut self,
        arena: GestureArenaHandle,
        now_ms: u64,
    ) -> Result<FrameDemand, NvModStatus> {
        Ok(from_tick_demand(self.arena(arena)?.engine.demand(now_ms)))
    }

    fn is_idle(&mut self, arena: GestureArenaHandle) -> Result<bool, NvModStatus> {
        Ok(self.arena(arena)?.engine.is_idle())
    }
}
