//! Reusable router-agnostic [`KeepAliveSwitch`] primitive caching up to `max_entries` keyed
//! view subtrees in an LRU with `ScopeActivity` suspension, `Display::None` (or `VisibilityHidden`)
//! toggling, `StateSlab` dehydration on eviction, and OS `on_memory_pressure` trimming.

use std::cell::{Cell, RefCell};
use std::hash::Hash;
use std::marker::PhantomData;
use std::rc::Rc;

use nativeview_abi::MemoryPressureLevel;
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, dump_scope_subtree,
    in_scope, set_scope_activity, untrack, with_scope_snapshot, LocalSignal, ScopeActivity,
    ScopeId, Trigger,
};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, Visibility};
use nativeview_view::{
    on_memory_pressure_in_scope, with_mount_cx, AriaProps, ChildTarget, IntoProp, MountCx, Node,
    Prop, RegionChild, RegionId, View,
};

use super::{
    KeepAlivePolicy, MemoryPressurePolicy, RouteKeepAlive, SnapshotLru, SuspendedHideMode,
};

type KeyPolicyFn<K> = Rc<dyn Fn(&K) -> RouteKeepAlive>;

/// Router-agnostic keep-alive view switcher keyed by `K`.
///
/// Switching `active_key` suspends the outgoing slot's reactive scope (`ScopeActivity::Suspended`,
/// 0 CPU while hidden) and hides its wrapper node (`Display::None` by default), while reactivating
/// a cached slot toggles it back to active in `< 2 ms` without remounting. Evicted slots dehydrate
/// their `StateSlab` subtree into a bounded LRU and rehydrate seamlessly on revisit.
pub struct KeepAliveSwitch<K: 'static, V, F> {
    active_key: Prop<K>,
    render: F,
    policy: KeepAlivePolicy,
    keep_alive_for: Option<KeyPolicyFn<K>>,
    _marker: PhantomData<fn() -> V>,
}

impl<K, V, F> KeepAliveSwitch<K, V, F>
where
    K: Clone + PartialEq + Eq + Hash + 'static,
    V: View + 'static,
    F: Fn(&K) -> V + 'static,
{
    /// Creates a [`KeepAliveSwitch`] driven by reactive `active_key` and `render(&key)`.
    #[inline]
    pub fn new<M>(active_key: impl IntoProp<K, M>, render: F) -> Self {
        Self {
            active_key: active_key.into_prop(),
            render,
            policy: KeepAlivePolicy::default(),
            keep_alive_for: None,
            _marker: PhantomData,
        }
    }

    /// Replaces the [`KeepAlivePolicy`].
    #[inline]
    pub fn policy(mut self, policy: KeepAlivePolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Sets the maximum number of simultaneously mounted LRU entries.
    #[inline]
    pub fn max_entries(mut self, max_entries: usize) -> Self {
        self.policy.max_entries = max_entries;
        self
    }

    /// Sets how suspended slots are hidden (`DisplayNone` or `VisibilityHidden`).
    #[inline]
    pub fn hide_mode(mut self, hide_mode: SuspendedHideMode) -> Self {
        self.policy.hide_mode = hide_mode;
        self
    }

    /// Sets the OS memory-pressure eviction policy.
    #[inline]
    pub fn memory_pressure(mut self, memory_pressure: MemoryPressurePolicy) -> Self {
        self.policy.memory_pressure = memory_pressure;
        self
    }

    /// Sets a per-key [`RouteKeepAlive`] classifier (e.g. pinning or unmounting specific keys).
    #[inline]
    pub fn keep_alive_for(mut self, f: impl Fn(&K) -> RouteKeepAlive + 'static) -> Self {
        self.keep_alive_for = Some(Rc::new(f));
        self
    }
}

struct SwitchSlot<K> {
    key: K,
    wrapper_scope: ScopeId,
    content_scope: ScopeId,
    region: RegionId,
    is_active: LocalSignal<bool>,
    last_used_tick: u64,
    keep_hint: RouteKeepAlive,
}

struct SwitchState<K> {
    mounted: Vec<SwitchSlot<K>>,
    snapshots: SnapshotLru<K>,
    tick: u64,
}

impl<K: Clone + PartialEq + Eq + Hash + 'static> SwitchState<K> {
    fn dehydrate_and_dispose(&mut self, cx: &mut MountCx<'_>, slot: SwitchSlot<K>, save: bool) {
        if save {
            let bytes = dump_scope_subtree(slot.content_scope);
            self.snapshots.insert(slot.key, bytes);
        }
        cx.dispose_scope(slot.wrapper_scope);
        cx.regions_mut().free_region_subtree(slot.region);
    }

    fn evict_for_memory_pressure(
        &mut self,
        cx: &mut MountCx<'_>,
        active_key: &K,
        level: MemoryPressureLevel,
        policy: KeepAlivePolicy,
    ) {
        let evictable = self
            .mounted
            .iter()
            .filter(|s| &s.key != active_key && s.keep_hint != RouteKeepAlive::Pin)
            .count();
        let to_evict = policy.memory_pressure.evict_count(level, evictable);
        for _ in 0..to_evict {
            let victim = self
                .mounted
                .iter()
                .enumerate()
                .filter(|(_, s)| &s.key != active_key && s.keep_hint != RouteKeepAlive::Pin)
                .min_by_key(|(_, s)| s.last_used_tick)
                .map(|(idx, _)| idx);
            let Some(idx) = victim else { break };
            let old = self.mounted.remove(idx);
            self.dehydrate_and_dispose(cx, old, policy.max_snapshots > 0);
        }
    }
}

impl<K, V, F> View for KeepAliveSwitch<K, V, F>
where
    K: Clone + PartialEq + Eq + Hash + 'static,
    V: View + 'static,
    F: Fn(&K) -> V + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let container_group = target.push_group(cx);
        let owner_scope = current_scope_id();
        let active_key_prop = self.active_key;
        let render = Rc::new(self.render);
        let policy = self.policy;
        let keep_alive_for = self.keep_alive_for;

        let state = Rc::new(RefCell::new(SwitchState::<K> {
            mounted: Vec::new(),
            snapshots: SnapshotLru::new(policy.max_snapshots),
            tick: 0,
        }));

        let pending_pressure = Rc::new(Cell::new(None::<MemoryPressureLevel>));
        let pressure_trigger = Trigger::new_in_scope(owner_scope);
        if policy.memory_pressure != MemoryPressurePolicy::Ignore {
            let pending_cb = Rc::clone(&pending_pressure);
            on_memory_pressure_in_scope(owner_scope, move |level| {
                let next = match pending_cb.get() {
                    Some(prev) if (prev as u8) >= (level as u8) => prev,
                    _ => level,
                };
                pending_cb.set(Some(next));
                pressure_trigger.notify();
            });
        }

        create_effect_with_payload_in_scope(owner_scope, move |payload| {
            pressure_trigger.track();
            let next_key = active_key_prop.with(Clone::clone);
            let pressure_level = pending_pressure.take();

            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    let mut st = state.borrow_mut();
                    st.tick = st.tick.wrapping_add(1);
                    let tick = st.tick;

                    // 1. Activate existing slot or mount a new one (rehydrating snapshot if present).
                    let active_scope_to_activate = if let Some(pos) =
                        st.mounted.iter().position(|s| s.key == next_key)
                    {
                        let slot = &mut st.mounted[pos];
                        slot.is_active.set(true);
                        slot.last_used_tick = tick;
                        Some(slot.content_scope)
                    } else {
                        let restored = st.snapshots.take(&next_key);
                        let keep_hint = keep_alive_for
                            .as_ref()
                            .map_or(RouteKeepAlive::Inherit, |f| f(&next_key));
                        if let Some(slot) = mount_switch_slot(
                            cx,
                            parent,
                            container_group,
                            owner_scope,
                            next_key.clone(),
                            keep_hint,
                            tick,
                            policy.hide_mode,
                            restored.as_deref(),
                            &render,
                        ) {
                            st.mounted.push(slot);
                        }
                        None
                    };

                    // 2. Suspend all inactive slots and collect scopes to suspend.
                    let mut scopes_to_suspend = Vec::new();
                    for slot in &mut st.mounted {
                        if slot.key != next_key {
                            slot.is_active.set(false);
                            scopes_to_suspend.push(slot.content_scope);
                        }
                    }

                    // 3. Evict slots that should unmount immediately.
                    let mut i = 0;
                    while i < st.mounted.len() {
                        if st.mounted[i].key != next_key {
                            let should_keep = match st.mounted[i].keep_hint {
                                RouteKeepAlive::Keep | RouteKeepAlive::Pin => true,
                                RouteKeepAlive::Unmount => false,
                                RouteKeepAlive::Inherit => policy.default_keep,
                            };
                            if !should_keep {
                                let old = st.mounted.remove(i);
                                st.dehydrate_and_dispose(cx, old, policy.max_snapshots > 0);
                                continue;
                            }
                        }
                        i += 1;
                    }

                    // 4. Enforce LRU capacity over non-pinned suspended slots.
                    let limit = policy.max_entries.max(1);
                    while st.mounted.len() > limit {
                        let victim = st
                            .mounted
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| {
                                s.key != next_key && s.keep_hint != RouteKeepAlive::Pin
                            })
                            .min_by_key(|(_, s)| s.last_used_tick)
                            .map(|(idx, _)| idx);
                        let Some(idx) = victim else { break };
                        let old = st.mounted.remove(idx);
                        st.dehydrate_and_dispose(cx, old, policy.max_snapshots > 0);
                    }

                    // 5. Handle any pending OS memory-pressure eviction.
                    if let Some(level) = pressure_level {
                        st.evict_for_memory_pressure(cx, &next_key, level, policy);
                    }

                    // 6. Order child regions: suspended first, active last.
                    let mut ordered: Vec<RegionChild> = Vec::with_capacity(st.mounted.len());
                    let mut active_child = None;
                    for slot in &st.mounted {
                        if slot.key == next_key {
                            active_child = Some(RegionChild::Group(slot.region));
                        } else {
                            ordered.push(RegionChild::Group(slot.region));
                        }
                    }
                    if let Some(a) = active_child {
                        ordered.push(a);
                    }
                    cx.regions_mut()
                        .replace_group_children(container_group, &ordered);

                    // Release `st` borrow before running `on_deactivate` / `on_activate` callbacks!
                    drop(st);
                    for sid in scopes_to_suspend {
                        set_scope_activity(sid, ScopeActivity::Suspended);
                    }
                    if let Some(sid) = active_scope_to_activate {
                        set_scope_activity(sid, ScopeActivity::Active);
                    }
                });
            });
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn mount_switch_slot<K, V, F>(
    cx: &mut MountCx<'_>,
    parent: NodeId,
    container_group: RegionId,
    owner_scope: ScopeId,
    key: K,
    keep_hint: RouteKeepAlive,
    last_used_tick: u64,
    hide_mode: SuspendedHideMode,
    snapshot_bytes: Option<&[u8]>,
    render: &Rc<F>,
) -> Option<SwitchSlot<K>>
where
    K: Clone + PartialEq + Eq + Hash + 'static,
    V: View + 'static,
    F: Fn(&K) -> V + 'static,
{
    let wrapper_scope = create_child_scope(owner_scope)?;
    let content_scope = create_child_scope(wrapper_scope)?;
    let region = cx
        .regions_mut()
        .create_detached_group(parent, container_group);

    let is_active = LocalSignal::new_in_scope(wrapper_scope, true);
    let key_for_mount = key.clone();
    let render_for_mount = Rc::clone(render);
    let snap_owned = snapshot_bytes.map(|b| b.to_vec());

    in_scope(wrapper_scope, || {
        let wrapper = Node::new()
            .style(move || {
                if is_active.get() {
                    TypedStyle::new()
                        .display(Display::Flex)
                        .flex_col()
                        .width_pct(100.0)
                        .flex_grow(1.0)
                        .min_height_px(0.0)
                        .visibility(Visibility::Visible)
                } else {
                    match hide_mode {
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
                    }
                }
            })
            .aria(AriaProps::new().hidden(move || !is_active.get()))
            .child(ScopedSwitchMount {
                content_scope,
                key: key_for_mount,
                snapshot: snap_owned,
                render: render_for_mount,
                _marker: PhantomData,
            });

        let mut sub = ChildTarget::region(parent, region);
        wrapper.mount(cx, &mut sub);
    });

    Some(SwitchSlot {
        key,
        wrapper_scope,
        content_scope,
        region,
        is_active,
        last_used_tick,
        keep_hint,
    })
}

struct ScopedSwitchMount<K, V, F> {
    content_scope: ScopeId,
    key: K,
    snapshot: Option<Vec<u8>>,
    render: Rc<F>,
    _marker: PhantomData<fn() -> V>,
}

impl<K, V, F> View for ScopedSwitchMount<K, V, F>
where
    K: 'static,
    V: View + 'static,
    F: Fn(&K) -> V + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let content_scope = self.content_scope;
        let key = self.key;
        let render = self.render;
        if let Some(bytes) = self.snapshot {
            let _ = with_scope_snapshot(content_scope, &bytes, || {
                (render)(&key).mount(cx, target);
            });
        } else {
            in_scope(content_scope, || {
                (render)(&key).mount(cx, target);
            });
        }
    }
}
