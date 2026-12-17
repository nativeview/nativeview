//! [`RetainedOutlet`]: unified 3-state route outlet supporting `Unmount`, `KeepStack`, `KeepTabs`,
//! `KeepAlive(KeepAlivePolicy)`, `ScopeActivity` suspension, `Display::None` default hiding,
//! `Routable::keep_alive()`, OS `on_memory_pressure` eviction, and interactive edge-swipe underlays.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, MemoryPressureLevel};
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, dump_scope_subtree,
    in_scope, set_scope_activity, untrack, with_scope_snapshot, LocalSignal, ScopeActivity,
    ScopeId, Trigger,
};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Visibility};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    on_memory_pressure_in_scope, with_mount_cx, AnyView, AriaProps, ChildTarget, MountCx, Node,
    RegionChild, RegionId, View,
};

use crate::route::{Routable, RouteKeepAlive};
use crate::stack::RouteEntry;

use super::{
    KeepAlivePolicy, MemoryPressurePolicy, RetentionPolicy, SnapshotLru, SuspendedHideMode,
    DEFAULT_SNAPSHOT_LRU_CAPACITY,
};
use crate::view_ui::back::BackGestureState;
use crate::view_ui::{Navigator, RouteRenderer};

/// Live presentation state of a mounted route slot inside [`RetainedOutlet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotDisplayMode {
    /// Active foreground route: visible, interactive, normal flow.
    Active,
    /// Keep-alive background route: mounted, suspended scope, hidden (`display: none` by default
    /// or `visibility: hidden` per [`SuspendedHideMode`]), `pointer-events: none`, `aria-hidden`.
    Suspended,
    /// Previous stack route revealed underneath during an interactive edge-swipe-back gesture.
    SwipeUnderlay,
}

struct MountedSlot<R: Routable> {
    entry_id: u64,
    route: R,
    wrapper_scope: ScopeId,
    route_scope: ScopeId,
    region: RegionId,
    mode: LocalSignal<SlotDisplayMode>,
    last_used_tick: u64,
    ephemeral_underlay: bool,
    keep_hint: RouteKeepAlive,
}

/// Unified 3-state outlet view supporting `Unmount`, `KeepStack`, `KeepTabs`, `KeepAlive`, and
/// optional interactive edge-swipe-back underlay presentation without double-mounting screens.
pub(crate) struct RetainedOutlet<R: Routable> {
    pub(crate) nav: Navigator<R>,
    pub(crate) renderer: RouteRenderer<R>,
    pub(crate) policy: RetentionPolicy,
    pub(crate) edge_swipe_enabled: bool,
    pub(crate) gesture: BackGestureState,
    pub(crate) wrap_devtools: fn(&R, AnyView) -> AnyView,
}

impl<R: Routable> View for RetainedOutlet<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        if self.policy == RetentionPolicy::Unmount && !self.edge_swipe_enabled {
            self.mount_unmount_only(cx, target);
        } else {
            self.mount_retained_stack(cx, target);
        }
    }
}

impl<R: Routable> RetainedOutlet<R> {
    fn mount_unmount_only(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let group = target.push_group(cx);
        let parent_scope = current_scope_id();
        let nav = self.nav;
        let renderer = self.renderer;
        let wrap_devtools = self.wrap_devtools;

        let mut active_mounted: Option<(u64, R, ScopeId)> = None;
        let mut snapshots = SnapshotLru::new(DEFAULT_SNAPSHOT_LRU_CAPACITY);

        create_effect_with_payload_in_scope(parent_scope, move |payload| {
            let _ = nav.rev.get();
            let next = nav.current_entry();
            if active_mounted
                .as_ref()
                .is_some_and(|(id, r, _)| *id == next.entry_id && r == &next.route)
            {
                return;
            }
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    if let Some((old_id, _, old_scope)) = active_mounted.take() {
                        let bytes = dump_scope_subtree(old_scope);
                        snapshots.insert(old_id, bytes);
                        cx.dispose_scope(old_scope);
                    }
                    cx.regions_mut().clear_region(group);
                    let Some(child_scope) = create_child_scope(parent_scope) else {
                        return;
                    };
                    let mut sub = ChildTarget::region(parent, group);
                    if let Some(bytes) = snapshots.take(&next.entry_id) {
                        let _ = with_scope_snapshot(child_scope, &bytes, || {
                            let view = wrap_devtools(&next.route, renderer.render(&next.route));
                            view.mount(cx, &mut sub);
                        });
                    } else {
                        in_scope(child_scope, || {
                            let view = wrap_devtools(&next.route, renderer.render(&next.route));
                            view.mount(cx, &mut sub);
                        });
                    }
                    active_mounted = Some((next.entry_id, next.route, child_scope));
                });
            });
        });
    }

    fn mount_retained_stack(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let outlet_scope = current_scope_id();
        let nav = self.nav;
        let renderer = self.renderer;
        let policy = self.policy;
        let edge_swipe_enabled = self.edge_swipe_enabled;
        let gesture = self.gesture;
        let wrap_devtools = self.wrap_devtools;

        let slots_view = RetainedStackSlots {
            outlet_scope,
            nav,
            renderer,
            policy,
            edge_swipe_enabled,
            gesture,
            wrap_devtools,
        };

        if edge_swipe_enabled {
            crate::view_ui::back::wrap_edge_swipe_container(nav, gesture, AnyView::new(slots_view))
                .mount(cx, target);
        } else {
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_relative()
                        .width_pct(100.0)
                        .height_pct(100.0),
                )
                .child(slots_view)
                .mount(cx, target);
        }
    }
}

struct RetainedStackSlots<R: Routable> {
    outlet_scope: ScopeId,
    nav: Navigator<R>,
    renderer: RouteRenderer<R>,
    policy: RetentionPolicy,
    edge_swipe_enabled: bool,
    gesture: BackGestureState,
    wrap_devtools: fn(&R, AnyView) -> AnyView,
}

impl<R: Routable> View for RetainedStackSlots<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let container_group = target.push_group(cx);
        let outlet_scope = self.outlet_scope;
        let nav = self.nav;
        let renderer = self.renderer;
        let policy = self.policy;
        let keep_policy = policy.effective_keep_alive();
        let edge_swipe_enabled = self.edge_swipe_enabled;
        let gesture = self.gesture;
        let wrap_devtools = self.wrap_devtools;

        let state = Rc::new(RefCell::new(StackSlotsState::<R> {
            mounted: Vec::new(),
            snapshots: SnapshotLru::new(keep_policy.max_snapshots),
            tick: 0,
        }));

        let pending_pressure = Rc::new(Cell::new(None::<MemoryPressureLevel>));
        let pressure_trigger = Trigger::new_in_scope(outlet_scope);
        if keep_policy.memory_pressure != MemoryPressurePolicy::Ignore {
            let pending_cb = Rc::clone(&pending_pressure);
            on_memory_pressure_in_scope(outlet_scope, move |level| {
                let next = match pending_cb.get() {
                    Some(prev) if (prev as u8) >= (level as u8) => prev,
                    _ => level,
                };
                pending_cb.set(Some(next));
                pressure_trigger.notify();
            });
        }

        create_effect_with_payload_in_scope(outlet_scope, move |payload| {
            let _ = nav.rev.get();
            pressure_trigger.track();
            let swipe_active = edge_swipe_enabled && gesture.active_signal().get();
            let active = nav.current_entry();
            let swipe_prev = if swipe_active {
                nav.previous_entry()
            } else {
                None
            };
            let pressure_level = pending_pressure.take();

            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    let (to_suspend, to_activate) = {
                        let mut st = state.borrow_mut();
                        st.reconcile(
                            cx,
                            parent,
                            container_group,
                            outlet_scope,
                            &nav,
                            &renderer,
                            policy,
                            keep_policy,
                            edge_swipe_enabled,
                            gesture,
                            wrap_devtools,
                            active,
                            swipe_prev,
                            pressure_level,
                        )
                    };
                    for sid in to_suspend {
                        set_scope_activity(sid, ScopeActivity::Suspended);
                    }
                    for sid in to_activate {
                        set_scope_activity(sid, ScopeActivity::Active);
                    }
                });
            });
        });
    }
}

struct StackSlotsState<R: Routable> {
    mounted: Vec<MountedSlot<R>>,
    snapshots: SnapshotLru<u64>,
    tick: u64,
}

impl<R: Routable> StackSlotsState<R> {
    #[allow(clippy::too_many_arguments)]
    fn reconcile(
        &mut self,
        cx: &mut MountCx<'_>,
        parent: NodeId,
        container_group: RegionId,
        outlet_scope: ScopeId,
        nav: &Navigator<R>,
        renderer: &RouteRenderer<R>,
        policy: RetentionPolicy,
        keep_policy: KeepAlivePolicy,
        edge_swipe_enabled: bool,
        gesture: BackGestureState,
        wrap_devtools: fn(&R, AnyView) -> AnyView,
        active: RouteEntry<R>,
        swipe_prev: Option<RouteEntry<R>>,
        pressure_level: Option<MemoryPressureLevel>,
    ) -> (Vec<ScopeId>, Vec<ScopeId>) {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let mut to_activate = Vec::new();
        let mut to_suspend = Vec::new();

        // 1. Activate or mount the active entry.
        if let Some(pos) = self
            .mounted
            .iter()
            .position(|s| s.entry_id == active.entry_id && s.route == active.route)
        {
            let slot = &mut self.mounted[pos];
            slot.mode.set(SlotDisplayMode::Active);
            slot.last_used_tick = tick;
            slot.ephemeral_underlay = false;
            to_activate.push(slot.route_scope);
        } else {
            if let Some(pos) = self.mounted.iter().position(|s| s.entry_id == active.entry_id) {
                let old = self.mounted.remove(pos);
                self.dehydrate_and_dispose(cx, old, false);
            }
            let restored = self.snapshots.take(&active.entry_id);
            if let Some(slot) = mount_slot(
                cx,
                parent,
                container_group,
                outlet_scope,
                active.entry_id,
                active.route,
                SlotDisplayMode::Active,
                tick,
                false,
                restored.as_deref(),
                renderer,
                keep_policy.hide_mode,
                edge_swipe_enabled,
                gesture,
                wrap_devtools,
            ) {
                self.mounted.push(slot);
            }
        }

        // 2. Ensure swipe underlay entry is visible if an edge-swipe back gesture is dragging.
        let swipe_prev_id = swipe_prev.as_ref().map(|e| e.entry_id);
        if let Some(prev) = swipe_prev {
            if let Some(pos) = self
                .mounted
                .iter()
                .position(|s| s.entry_id == prev.entry_id && s.route == prev.route)
            {
                let slot = &mut self.mounted[pos];
                slot.mode.set(SlotDisplayMode::SwipeUnderlay);
            } else {
                let snap_bytes = self.snapshots.peek(&prev.entry_id).map(|b| b.to_vec());
                if let Some(slot) = mount_slot(
                    cx,
                    parent,
                    container_group,
                    outlet_scope,
                    prev.entry_id,
                    prev.route,
                    SlotDisplayMode::SwipeUnderlay,
                    tick,
                    true,
                    snap_bytes.as_deref(),
                    renderer,
                    keep_policy.hide_mode,
                    edge_swipe_enabled,
                    gesture,
                    wrap_devtools,
                ) {
                    self.mounted.push(slot);
                }
            }
        }

        // 3. Suspend every other mounted slot.
        for slot in &mut self.mounted {
            if slot.entry_id != active.entry_id && Some(slot.entry_id) != swipe_prev_id {
                slot.mode.set(SlotDisplayMode::Suspended);
                to_suspend.push(slot.route_scope);
            }
        }

        // 4. Evict / dehydrate according to `RetentionPolicy` + `Routable::keep_alive()`.
        let save_snaps = keep_policy.max_snapshots > 0;
        match policy {
            RetentionPolicy::Unmount => {
                let mut i = 0;
                while i < self.mounted.len() {
                    let id = self.mounted[i].entry_id;
                    if id != active.entry_id && Some(id) != swipe_prev_id {
                        let old = self.mounted.remove(i);
                        let save = save_snaps && !old.ephemeral_underlay;
                        self.dehydrate_and_dispose(cx, old, save);
                    } else {
                        i += 1;
                    }
                }
            }
            RetentionPolicy::KeepStack { .. } | RetentionPolicy::KeepAlive(_) => {
                let limit = keep_policy.max_entries.max(1);
                // First drop ephemeral underlays and routes with `RouteKeepAlive::Unmount`
                // (or `Inherit` when `default_keep == false`).
                let mut i = 0;
                while i < self.mounted.len() {
                    let id = self.mounted[i].entry_id;
                    if id != active.entry_id && Some(id) != swipe_prev_id {
                        let ephemeral = self.mounted[i].ephemeral_underlay;
                        let should_keep = match self.mounted[i].keep_hint {
                            RouteKeepAlive::Keep | RouteKeepAlive::Pin => true,
                            RouteKeepAlive::Unmount => false,
                            RouteKeepAlive::Inherit => keep_policy.default_keep,
                        };
                        if ephemeral || !should_keep {
                            let old = self.mounted.remove(i);
                            self.dehydrate_and_dispose(cx, old, save_snaps && !ephemeral);
                            continue;
                        }
                    }
                    i += 1;
                }
                while self.mounted.len() > limit {
                    let victim = self
                        .mounted
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            s.entry_id != active.entry_id
                                && Some(s.entry_id) != swipe_prev_id
                                && s.keep_hint != RouteKeepAlive::Pin
                        })
                        .min_by_key(|(_, s)| s.last_used_tick)
                        .map(|(idx, _)| idx);
                    let Some(idx) = victim else { break };
                    let old = self.mounted.remove(idx);
                    self.dehydrate_and_dispose(cx, old, save_snaps);
                }
            }
            RetentionPolicy::KeepTabs => {
                let tab_tops = nav.retained_tab_entry_ids();
                let mut i = 0;
                while i < self.mounted.len() {
                    let id = self.mounted[i].entry_id;
                    let keep = id == active.entry_id
                        || Some(id) == swipe_prev_id
                        || self.mounted[i].keep_hint == RouteKeepAlive::Pin
                        || (tab_tops.contains(&id)
                            && self.mounted[i].keep_hint != RouteKeepAlive::Unmount);
                    if !keep {
                        let old = self.mounted.remove(i);
                        let save = save_snaps && !old.ephemeral_underlay;
                        self.dehydrate_and_dispose(cx, old, save);
                    } else {
                        i += 1;
                    }
                }
            }
        }

        // 5. Apply OS memory-pressure eviction to suspended non-pinned slots.
        if let Some(level) = pressure_level {
            let evictable = self
                .mounted
                .iter()
                .filter(|s| {
                    s.entry_id != active.entry_id
                        && Some(s.entry_id) != swipe_prev_id
                        && s.keep_hint != RouteKeepAlive::Pin
                })
                .count();
            let to_evict = keep_policy.memory_pressure.evict_count(level, evictable);
            for _ in 0..to_evict {
                let victim = self
                    .mounted
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| {
                        s.entry_id != active.entry_id
                            && Some(s.entry_id) != swipe_prev_id
                            && s.keep_hint != RouteKeepAlive::Pin
                    })
                    .min_by_key(|(_, s)| s.last_used_tick)
                    .map(|(idx, _)| idx);
                let Some(idx) = victim else { break };
                let old = self.mounted.remove(idx);
                self.dehydrate_and_dispose(cx, old, save_snaps);
            }
        }

        // 6. Order child regions: suspended first, swipe underlay second, active on top.
        let mut ordered: Vec<RegionChild> = Vec::with_capacity(self.mounted.len());
        let mut underlay_child = None;
        let mut active_child = None;
        for slot in &self.mounted {
            if slot.entry_id == active.entry_id {
                active_child = Some(RegionChild::Group(slot.region));
            } else if Some(slot.entry_id) == swipe_prev_id {
                underlay_child = Some(RegionChild::Group(slot.region));
            } else {
                ordered.push(RegionChild::Group(slot.region));
            }
        }
        if let Some(u) = underlay_child {
            ordered.push(u);
        }
        if let Some(a) = active_child {
            ordered.push(a);
        }
        cx.regions_mut()
            .replace_group_children(container_group, &ordered);

        (to_suspend, to_activate)
    }

    fn dehydrate_and_dispose(&mut self, cx: &mut MountCx<'_>, slot: MountedSlot<R>, save: bool) {
        if save {
            let bytes = dump_scope_subtree(slot.route_scope);
            self.snapshots.insert(slot.entry_id, bytes);
        }
        cx.dispose_scope(slot.wrapper_scope);
        cx.regions_mut().free_region_subtree(slot.region);
    }
}

#[allow(clippy::too_many_arguments)]
fn mount_slot<R: Routable>(
    cx: &mut MountCx<'_>,
    parent: NodeId,
    container_group: RegionId,
    outlet_scope: ScopeId,
    entry_id: u64,
    route: R,
    initial_mode: SlotDisplayMode,
    last_used_tick: u64,
    ephemeral_underlay: bool,
    snapshot_bytes: Option<&[u8]>,
    renderer: &RouteRenderer<R>,
    hide_mode: SuspendedHideMode,
    edge_swipe_enabled: bool,
    gesture: BackGestureState,
    wrap_devtools: fn(&R, AnyView) -> AnyView,
) -> Option<MountedSlot<R>> {
    let wrapper_scope = create_child_scope(outlet_scope)?;
    let route_scope = create_child_scope(wrapper_scope)?;
    let region = cx
        .regions_mut()
        .create_detached_group(parent, container_group);

    let mode = LocalSignal::new_in_scope(wrapper_scope, initial_mode);
    let keep_hint = route.keep_alive();
    let route_for_mount = route.clone();

    in_scope(wrapper_scope, || {
        let mut wrapper = Node::new()
            .style(move || match mode.get() {
                SlotDisplayMode::Active => {
                    let mut s = TypedStyle::new()
                        .display(Display::Flex)
                        .position_relative()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .visibility(Visibility::Visible);
                    if edge_swipe_enabled {
                        let tx = gesture.visual().active_translate_x;
                        if tx != 0.0 {
                            s = s.transform(Transform2D::translate(tx, 0.0));
                        }
                    }
                    s
                }
                SlotDisplayMode::Suspended => match hide_mode {
                    SuspendedHideMode::DisplayNone => TypedStyle::new()
                        .display(Display::None)
                        .pointer_events_none(),
                    SuspendedHideMode::VisibilityHidden => TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .inset_left_px(0.0)
                        .visibility(Visibility::Hidden)
                        .pointer_events_none(),
                },
                SlotDisplayMode::SwipeUnderlay => {
                    let mut s = TypedStyle::new()
                        .display(Display::Flex)
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_right_px(0.0)
                        .inset_bottom_px(0.0)
                        .inset_left_px(0.0)
                        .visibility(Visibility::Visible)
                        .pointer_events_none();
                    if edge_swipe_enabled {
                        let tx = gesture.visual().underlay_translate_x;
                        s = s.transform(Transform2D::translate(tx, 0.0));
                    }
                    s
                }
            })
            .aria(AriaProps::new().hidden(move || mode.get() != SlotDisplayMode::Active))
            .child(ScopedRouteMount {
                route_scope,
                route: route_for_mount,
                snapshot: snapshot_bytes.map(|b| b.to_vec()),
                renderer: renderer.clone(),
                wrap_devtools,
            });

        if edge_swipe_enabled {
            wrapper = wrapper.child(Node::new().style(move || {
                if mode.get() != SlotDisplayMode::SwipeUnderlay {
                    return TypedStyle::new()
                        .display(Display::None)
                        .pointer_events_none();
                }
                let alpha = (gesture.visual().scrim_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                TypedStyle::new()
                    .display(Display::Flex)
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_right_px(0.0)
                    .inset_bottom_px(0.0)
                    .inset_left_px(0.0)
                    .visibility(Visibility::Visible)
                    .pointer_events_none()
                    .background(ColorRgba::rgba(0, 0, 0, alpha))
            }));
        }

        let mut sub = ChildTarget::region(parent, region);
        wrapper.mount(cx, &mut sub);
    });

    Some(MountedSlot {
        entry_id,
        route,
        wrapper_scope,
        route_scope,
        region,
        mode,
        last_used_tick,
        ephemeral_underlay,
        keep_hint,
    })
}

struct ScopedRouteMount<R: Routable> {
    route_scope: ScopeId,
    route: R,
    snapshot: Option<Vec<u8>>,
    renderer: RouteRenderer<R>,
    wrap_devtools: fn(&R, AnyView) -> AnyView,
}

impl<R: Routable> View for ScopedRouteMount<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let route_scope = self.route_scope;
        let route = self.route;
        let renderer = self.renderer;
        let wrap_devtools = self.wrap_devtools;
        if let Some(bytes) = self.snapshot {
            let _ = with_scope_snapshot(route_scope, &bytes, || {
                let view = wrap_devtools(&route, renderer.render(&route));
                view.mount(cx, target);
            });
        } else {
            in_scope(route_scope, || {
                let view = wrap_devtools(&route, renderer.render(&route));
                view.mount(cx, target);
            });
        }
    }
}
