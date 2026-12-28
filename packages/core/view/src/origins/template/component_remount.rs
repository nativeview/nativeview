//! Per-component literal prop remounting (`#[component_with_origins]` — Opus F11).
//!
//! Preserves `Prop::Static` fast-path parity with release builds (literal props are NEVER wrapped
//! in reactive signals): when `VALUE_EDITS` or `STYLE_EDITS` changes a literal input recorded in
//! `ComponentOrigin::inputs[i]`, only that single component instance remounts inside its own
//! `Region::Switch` via `dump_scope_subtree` + live `AnyView` slot rescue/parking +
//! `dispose_scope` + `with_scope_snapshot` + `ComponentTrace::reparent_children`.

use core::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering;

use nativeview_reactive::{
    ChildPlace, ScopeId, current_scope_id, dump_scope_subtree, in_scope, is_scope_alive,
    on_cleanup_in_scope, on_node_cleanup_in_scope, with_component_mount, with_scope_snapshot,
};
use nativeview_store::{NodeId, TokenPaletteId};
use nativeview_style_live::Code;
use rustc_hash::FxHashMap;

pub(crate) use super::live_slot::validate_component_input_edit;
pub use super::live_slot::{ComponentPropCheckFn, register_non_repeatable_inputs};
use super::live_slot::{
    LiveViewSlot, NEXT_COMP_ID, disable_global_inputs_remount, duplicate_place_mask,
    register_global_inputs, unregister_global_inputs_once,
};
use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::devtools::ComponentId;
use crate::origins::capture::CapturedComponentUse;
use crate::origins::edits::{current_style_value_places, style_expr_at, value_code_at};
use crate::origins::{ComponentOrigin, ComponentPlaces, Place, Writer, enter};
use crate::region::RegionId;
use crate::view::{AnyView, View};

/// Renders a repeatable component instance given per-prop literal [`Code`] overrides (`None` keeps
/// the originally captured value).
pub type ComponentRemountFn = Rc<dyn Fn(&[Option<Code>]) -> Result<AnyView, String>>;

/// Everything `#[component_with_origins]` passes to [`mount_remountable_component`].
#[doc(hidden)]
pub struct RemountableMountSpec<const N: usize> {
    pub name: &'static str,
    pub defined: Place,
    pub call_place: Place,
    pub origin: ComponentOrigin<N>,
    pub prop_names: [&'static str; N],
    pub captured: Option<CapturedComponentUse>,
    pub remount: Option<ComponentRemountFn>,
    pub check_prop: Option<ComponentPropCheckFn>,
    pub live_view_slots: Vec<LiveViewSlot>,
    pub missing_inputs: Vec<&'static str>,
}

struct LiveComponentInstance {
    id: u64,
    name: &'static str,
    defined: Place,
    places: ComponentPlaces,
    captured: Option<CapturedComponentUse>,
    parent_scope: ScopeId,
    comp_place: ChildPlace,
    comp_region: RegionId,
    parking_region: RegionId,
    palette: Option<TokenPaletteId>,
    current_scope: ScopeId,
    frame_id: Option<ComponentId>,
    inputs: Vec<Option<Place>>,
    applied_overrides: Vec<Option<Code>>,
    remount: ComponentRemountFn,
    check_prop: Option<ComponentPropCheckFn>,
    live_view_slots: Vec<LiveViewSlot>,
    global_registered: Rc<Cell<bool>>,
}

/// Per-surface O(affected instances) registry of mounted repeatable components supporting Layer-B
/// literal prop remounts.
#[derive(Default)]
pub(crate) struct SurfaceRemountableComponents {
    instances: FxHashMap<u64, Rc<RefCell<LiveComponentInstance>>>,
    /// Secondary index by input `(line, col)` so unrelated style/value edits never scan all
    /// mounted components on a large surface.
    by_line_col: FxHashMap<(u32, u32), Vec<u64>>,
    /// Component IDs currently displaying at least one active override (for O(edited) reverts).
    edited_ids: Vec<u64>,
}

impl core::fmt::Debug for SurfaceRemountableComponents {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SurfaceRemountableComponents")
            .field("count", &self.instances.len())
            .finish()
    }
}

impl SurfaceRemountableComponents {
    pub(crate) fn clear(&mut self) {
        for (_, inst) in self.instances.drain() {
            let b = inst.borrow();
            unregister_global_inputs_once(&b.global_registered, b.id);
        }
        self.by_line_col.clear();
        self.edited_ids.clear();
    }

    fn insert(&mut self, inst: Rc<RefCell<LiveComponentInstance>>) {
        let (id, has_override, coords) = {
            let b = inst.borrow();
            let has_ov = b.applied_overrides.iter().any(Option::is_some);
            let coords: Vec<(u32, u32)> = b
                .inputs
                .iter()
                .flatten()
                .map(|p| (p.line(), p.column()))
                .collect();
            (b.id, has_ov, coords)
        };
        for lc in coords {
            let bucket = self.by_line_col.entry(lc).or_default();
            if !bucket.contains(&id) {
                bucket.push(id);
            }
        }
        if has_override && !self.edited_ids.contains(&id) {
            self.edited_ids.push(id);
        }
        self.instances.insert(id, inst);
    }

    fn remove(&mut self, id: u64) {
        if let Some(inst) = self.instances.remove(&id) {
            let coords: Vec<(u32, u32)> = inst
                .borrow()
                .inputs
                .iter()
                .flatten()
                .map(|p| (p.line(), p.column()))
                .collect();
            for lc in coords {
                if let Some(bucket) = self.by_line_col.get_mut(&lc) {
                    bucket.retain(|&entry| entry != id);
                    if bucket.is_empty() {
                        self.by_line_col.remove(&lc);
                    }
                }
            }
        }
        self.edited_ids.retain(|&entry| entry != id);
    }

    fn set_edited(&mut self, id: u64, edited: bool) {
        if edited {
            if !self.edited_ids.contains(&id) {
                self.edited_ids.push(id);
            }
        } else {
            self.edited_ids.retain(|&entry| entry != id);
        }
    }
}

fn current_input_overrides(inputs: &[Option<Place>]) -> Vec<Option<Code>> {
    let dup = duplicate_place_mask(inputs);
    inputs
        .iter()
        .enumerate()
        .map(|(idx, opt_place)| {
            if dup[idx] {
                return None;
            }
            let place = (*opt_place)?;
            if let Some(code) = value_code_at(place) {
                return Some(code);
            }
            style_expr_at(place).map(Code::Style)
        })
        .collect()
}

fn mount_plain_component(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    parent_scope: ScopeId,
    call_place: Place,
    name: &'static str,
    defined: Place,
    places: ComponentPlaces,
    captured: Option<CapturedComponentUse>,
    initial_render: impl FnOnce() -> AnyView,
) {
    let comp_place = ChildPlace::reserve_at(parent_scope, call_place);
    let Some(scope) = comp_place.create_scope() else {
        return;
    };
    let parent_node = target.parent(cx);
    let frame_id = cx
        .component_trace
        .as_deref_mut()
        .map(|trace| trace.push_frame(name, scope, parent_scope, parent_node));
    if let Some(id) = frame_id {
        if let Some(trace) = cx.component_trace.as_deref_mut() {
            trace.note_places(places);
            if let Some(cap) = captured {
                trace.note_capture(cap);
            }
        }
        on_node_cleanup_in_scope(scope, scope, move |payload, _| {
            let _ = with_mount_cx(payload, |cx| {
                if let Some(trace) = cx.component_trace.as_deref_mut() {
                    trace.dispose_frame(id);
                }
            });
        });
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        in_scope(scope, || {
            with_component_mount(|| {
                let _writer = enter(Writer::Component(defined));
                initial_render().mount(cx, target);
            });
        });
    }));
    if let Some(id) = frame_id
        && let Some(trace) = cx.component_trace.as_deref_mut()
    {
        trace.pop_frame(id);
    }
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
}

fn mount_component_into_scope(
    cx: &mut MountCx<'_>,
    scope: ScopeId,
    parent_scope: ScopeId,
    comp_region: RegionId,
    palette: Option<TokenPaletteId>,
    name: &'static str,
    defined: Place,
    places: ComponentPlaces,
    captured: Option<CapturedComponentUse>,
    snapshot: Option<&[u8]>,
    render_view: impl FnOnce() -> AnyView,
) -> Option<ComponentId> {
    let parent_node = cx.regions.root_parent(comp_region).unwrap_or(NodeId::NULL);
    let frame_id = cx
        .component_trace
        .as_deref_mut()
        .map(|trace| trace.push_frame(name, scope, parent_scope, parent_node));
    if let Some(id) = frame_id {
        if let Some(trace) = cx.component_trace.as_deref_mut() {
            trace.note_places(places);
            if let Some(cap) = captured {
                trace.note_capture(cap);
            }
        }
        on_node_cleanup_in_scope(scope, scope, move |payload, _| {
            let _ = with_mount_cx(payload, |cx| {
                if let Some(trace) = cx.component_trace.as_deref_mut() {
                    trace.dispose_frame(id);
                }
            });
        });
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let do_mount = || {
            with_component_mount(|| {
                let _writer = enter(Writer::Component(defined));
                let view = render_view();
                let mut sub = ChildTarget::region(comp_region, palette);
                view.mount(cx, &mut sub);
            });
        };
        match snapshot {
            Some(bytes) => {
                let _ = with_scope_snapshot(scope, bytes, do_mount);
            }
            None => in_scope(scope, do_mount),
        }
    }));
    if let Some(id) = frame_id
        && let Some(trace) = cx.component_trace.as_deref_mut()
    {
        trace.pop_frame(id);
    }
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
    frame_id
}

/// Mounts a `#[component_with_origins]` instance inside its own `Region::Switch` + `ChildPlace` so
/// Layer-B literal prop edits remount only this component while preserving internal `Signal` state,
/// `ComponentTrace` parent stacks, and live `AnyView` children.
#[doc(hidden)]
pub fn mount_remountable_component<const N: usize>(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    spec: RemountableMountSpec<N>,
    initial_render: impl FnOnce() -> AnyView,
) {
    let RemountableMountSpec {
        name,
        defined,
        call_place,
        origin,
        prop_names,
        captured,
        remount,
        check_prop,
        live_view_slots,
        missing_inputs: _,
    } = spec;

    let parent_scope = current_scope_id();
    let inputs = origin.inputs();
    let has_inputs = inputs.iter().any(Option::is_some);
    let places = ComponentPlaces::new(defined, origin, prop_names);

    if !has_inputs {
        mount_plain_component(
            cx,
            target,
            parent_scope,
            call_place,
            name,
            defined,
            places,
            captured,
            initial_render,
        );
        return;
    }

    let id = NEXT_COMP_ID.fetch_add(1, Ordering::Relaxed);
    let global_registered = Rc::new(Cell::new(true));
    register_global_inputs(id, name, &inputs, check_prop);

    let Some(remount_fn) = remount else {
        // Non-repeatable component: register cleanup BEFORE mounting so mount panics never leak.
        let reg_cleanup = Rc::clone(&global_registered);
        on_cleanup_in_scope(parent_scope, move || {
            unregister_global_inputs_once(&reg_cleanup, id);
        });
        mount_plain_component(
            cx,
            target,
            parent_scope,
            call_place,
            name,
            defined,
            places,
            captured,
            initial_render,
        );
        return;
    };

    let palette = target.token_palette();
    let (_, [comp_region, parking_region]) = target.push_switch(cx, 0);

    // Register global input & surface cleanup BEFORE mounting so mount panics never leak entries.
    let reg_cleanup = Rc::clone(&global_registered);
    on_node_cleanup_in_scope(parent_scope, parent_scope, move |payload, _| {
        unregister_global_inputs_once(&reg_cleanup, id);
        let _ = with_mount_cx(payload, |cx| {
            cx.regions.clear_region(parking_region);
            if let Some(trace) = cx.component_trace.as_deref_mut() {
                trace.live_components.remove(id);
            }
        });
    });

    let comp_place = ChildPlace::reserve_at(parent_scope, call_place);
    let Some(scope) = comp_place.create_scope() else {
        unregister_global_inputs_once(&global_registered, id);
        return;
    };

    for slot in &live_view_slots {
        slot.set_comp_scope(scope);
    }

    let overrides = current_input_overrides(&inputs);
    let has_active_override = overrides.iter().any(Option::is_some);
    let used_override = Rc::new(Cell::new(false));
    let used_override_init = Rc::clone(&used_override);
    let remount_for_init = Rc::clone(&remount_fn);
    let overrides_for_init = overrides.clone();
    let frame_id = mount_component_into_scope(
        cx,
        scope,
        parent_scope,
        comp_region,
        palette,
        name,
        defined,
        places.clone(),
        captured.clone(),
        None,
        move || {
            if has_active_override && let Ok(view) = (remount_for_init)(&overrides_for_init) {
                used_override_init.set(true);
                return view;
            }
            initial_render()
        },
    );

    if live_view_slots.iter().any(LiveViewSlot::is_non_hoisted) {
        disable_global_inputs_remount(id);
        return;
    }

    let applied = if used_override.get() {
        overrides
    } else {
        vec![None; N]
    };
    let inst = Rc::new(RefCell::new(LiveComponentInstance {
        id,
        name,
        defined,
        places,
        captured,
        parent_scope,
        comp_place,
        comp_region,
        parking_region,
        palette,
        current_scope: scope,
        frame_id,
        inputs: inputs.to_vec(),
        applied_overrides: applied,
        remount: remount_fn,
        check_prop,
        live_view_slots,
        global_registered,
    }));

    if let Some(trace) = cx.component_trace.as_deref_mut() {
        trace.live_components.insert(inst);
    }
}

/// Remounts ONLY component instances whose literal prop overrides changed since their last render
/// (O(affected instances)), preserving internal `StateSlab` `Signal`s, `ComponentTrace` parent
/// stacks, and live `AnyView` children (parking & suspending conditionally omitted children).
pub(crate) fn follow_component_prop_edits(cx: &mut MountCx<'_>) {
    let active_places = current_style_value_places();
    let candidates: Vec<Rc<RefCell<LiveComponentInstance>>> = {
        let Some(trace) = cx.component_trace.as_deref() else {
            return;
        };
        if trace.live_components.instances.is_empty() {
            return;
        }
        let mut ids: Vec<u64> = Vec::new();
        for &id in &trace.live_components.edited_ids {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        for (_, line, col) in &active_places {
            if let Some(bucket) = trace.live_components.by_line_col.get(&(*line, *col)) {
                for &id in bucket {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
        }
        ids.into_iter()
            .filter_map(|id| trace.live_components.instances.get(&id).cloned())
            .collect()
    };

    for inst_rc in candidates {
        let (
            id,
            next_overrides,
            old_scope,
            old_frame_id,
            parent_scope,
            comp_place,
            comp_region,
            parking_region,
            palette,
            name,
            defined,
            places,
            captured,
            remount,
            check_prop,
            slots,
        ) = {
            let inst = inst_rc.borrow();
            if !is_scope_alive(inst.parent_scope) || !is_scope_alive(inst.current_scope) {
                continue;
            }
            let next = current_input_overrides(&inst.inputs);
            if next == inst.applied_overrides {
                continue;
            }
            (
                inst.id,
                next,
                inst.current_scope,
                inst.frame_id,
                inst.parent_scope,
                inst.comp_place,
                inst.comp_region,
                inst.parking_region,
                inst.palette,
                inst.name,
                inst.defined,
                inst.places.clone(),
                inst.captured.clone(),
                Rc::clone(&inst.remount),
                inst.check_prop,
                inst.live_view_slots.clone(),
            )
        };

        if let Some(check) = check_prop {
            let valid = next_overrides
                .iter()
                .enumerate()
                .all(|(idx, ov)| ov.as_ref().is_none_or(|code| check(idx, code).is_ok()));
            if !valid {
                continue;
            }
        }

        // 1. Capture internal Signal state before disposing old scope.
        let snapshot = dump_scope_subtree(old_scope);

        // 2. Detach live AnyView slot regions and flush dirty parents in NodeStore BEFORE
        //    `dispose_scope(old_scope)` so `tx.remove` never destroys live child subtrees!
        if !slots.is_empty() {
            for slot in &slots {
                slot.detach(cx);
            }
            cx.regions.commit_dirty_parents(&mut cx.tx);
        }

        // 3. Dispose old component scope and clear its active region.
        cx.dispose_scope(old_scope);
        cx.regions.clear_region(comp_region);

        // 4. Create replacement scope at the exact same `ChildPlace`, bind `new_scope` onto all
        //    live slots BEFORE remounting, and execute `remount` INSIDE `with_scope_snapshot`.
        let Some(new_scope) = comp_place.create_scope() else {
            continue;
        };
        for slot in &slots {
            slot.set_comp_scope(new_scope);
        }
        let overrides_for_render = next_overrides.clone();
        let new_frame_id = mount_component_into_scope(
            cx,
            new_scope,
            parent_scope,
            comp_region,
            palette,
            name,
            defined,
            places,
            captured,
            Some(&snapshot),
            move || (remount)(&overrides_for_render).unwrap_or_else(|_| AnyView::empty()),
        );

        // 5. Reconnect `ComponentTrace` parent stack for hoisted live children.
        if let (Some(old_id), Some(new_id)) = (old_frame_id, new_frame_id)
            && let Some(trace) = cx.component_trace.as_deref_mut()
        {
            trace.reparent_children(old_id, new_id);
        }

        // 6. Park & suspend any previously hoisted slot omitted by this remount, and disable
        //    future remounts if any lazily-mounted slot became `non_hoisted`.
        let mut became_non_hoisted = false;
        for slot in &slots {
            if slot.is_non_hoisted() {
                became_non_hoisted = true;
            } else {
                slot.park_if_unattached(cx, parking_region);
            }
        }
        if !slots.is_empty() {
            let _ = cx.regions.try_commit_dirty_parents(&mut cx.tx);
        }

        let has_override = next_overrides.iter().any(Option::is_some);
        {
            let mut inst = inst_rc.borrow_mut();
            inst.current_scope = new_scope;
            inst.frame_id = new_frame_id;
            inst.applied_overrides = next_overrides;
        }
        if became_non_hoisted {
            disable_global_inputs_remount(id);
            if let Some(trace) = cx.component_trace.as_deref_mut() {
                trace.live_components.remove(id);
            }
        } else if let Some(trace) = cx.component_trace.as_deref_mut() {
            trace.live_components.set_edited(id, has_override);
        }
    }
}
