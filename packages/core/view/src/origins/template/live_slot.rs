//! Live reparentable `AnyView` / `Option<AnyView>` prop preservation across parent component
//! literal-prop remounts (`origins` feature).

use core::cell::{Cell, RefCell};
use core::panic::Location;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock};

use nativeview_abi::hot_patch::is_same_file;
use nativeview_reactive::{
    ChildPlace, ScopeActivity, ScopeId, current_scope_id, in_scope, on_cleanup_in_scope,
    parent_scope_of, set_scope_activity, try_use_context,
};
use nativeview_style_live::Code;

use crate::control::mounted::MountedView;
use crate::context::{ChildTarget, MountCx};
use crate::origins::{ComponentOrigin, Place};
use crate::region::RegionId;
use crate::theme::ThemeScope;
use crate::view::{AnyView, View, ViewFn};

/// Validates a live [`Code`] override for prop `prop_idx` of a mounted component.
pub type ComponentPropCheckFn = fn(prop_idx: usize, code: &Code) -> Result<(), String>;

/// Process-wide live input validator table so `receive_edits` validates Layer-B component literal
/// prop edits synchronously BEFORE committing `VALUE_EDITS` / `STYLE_EDITS`.
struct GlobalCompInputEntry {
    id: u64,
    name: &'static str,
    place: Place,
    prop_idx: usize,
    check_prop: Option<ComponentPropCheckFn>,
}

pub(super) static NEXT_COMP_ID: AtomicU64 = AtomicU64::new(1);
static GLOBAL_COMP_INPUTS: LazyLock<RwLock<Vec<GlobalCompInputEntry>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

/// Marks any input slot whose `Place` appears more than once in `inputs` (e.g. multi-argument
/// positional calls via `ComponentOrigin::here(&[0, 1])`) so one edit is never applied to two props.
pub(super) fn duplicate_place_mask(inputs: &[Option<Place>]) -> Vec<bool> {
    let mut dup = vec![false; inputs.len()];
    for i in 0..inputs.len() {
        let Some(p_i) = inputs[i] else {
            continue;
        };
        for j in (i + 1)..inputs.len() {
            if let Some(p_j) = inputs[j]
                && p_i.line() == p_j.line()
                && p_i.column() == p_j.column()
                && is_same_file(p_i.file(), p_j.file())
            {
                dup[i] = true;
                dup[j] = true;
            }
        }
    }
    dup
}

pub(super) fn register_global_inputs(
    id: u64,
    name: &'static str,
    inputs: &[Option<Place>],
    check_prop: Option<ComponentPropCheckFn>,
) {
    let dup = duplicate_place_mask(inputs);
    let mut table = GLOBAL_COMP_INPUTS
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    for (prop_idx, opt_place) in inputs.iter().enumerate() {
        if let Some(place) = *opt_place {
            let effective_check = if dup[prop_idx] { None } else { check_prop };
            table.push(GlobalCompInputEntry {
                id,
                name,
                place,
                prop_idx,
                check_prop: effective_check,
            });
        }
    }
}

pub(super) fn unregister_global_inputs_once(flag: &Cell<bool>, id: u64) {
    if flag.replace(false) {
        let mut table = GLOBAL_COMP_INPUTS
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        table.retain(|e| e.id != id);
    }
}

pub(super) fn disable_global_inputs_remount(id: u64) {
    let mut table = GLOBAL_COMP_INPUTS
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    for entry in table.iter_mut() {
        if entry.id == id {
            entry.check_prop = None;
        }
    }
}

/// Checks whether `(file, line, col)` matches any currently mounted component input and validates
/// `code` against that component's prop type.
pub(crate) fn validate_component_input_edit(
    file: &str,
    line: u32,
    col: u32,
    code: &Code,
) -> Result<bool, String> {
    let table = GLOBAL_COMP_INPUTS
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    let mut matched = false;
    for entry in table.iter() {
        if entry.place.line() == line
            && entry.place.column() == col
            && is_same_file(file, entry.place.file())
        {
            matched = true;
            let Some(check) = entry.check_prop else {
                return Err(format!(
                    "component `{}` has non-repeatable or shared-place inputs and cannot remount live; needs a build",
                    entry.name
                ));
            };
            check(entry.prop_idx, code).map_err(|why| {
                format!(
                    "component `{}` prop #{} rejected live edit: {why}",
                    entry.name, entry.prop_idx
                )
            })?;
        }
    }
    Ok(matched)
}

/// Registers a generic or lifetime-parameterized component's input places as non-repeatable so
/// Layer-B literal prop edits return `NeedsBuild` synchronously while imposing zero `'static`
/// bounds on the component's view type.
#[doc(hidden)]
pub fn register_non_repeatable_inputs<const N: usize>(
    name: &'static str,
    origin: ComponentOrigin<N>,
) {
    let inputs = origin.inputs();
    if !inputs.iter().any(Option::is_some) {
        return;
    }
    let id = NEXT_COMP_ID.fetch_add(1, Ordering::Relaxed);
    let reg = Rc::new(Cell::new(true));
    register_global_inputs(id, name, &inputs, None);
    let parent_scope = current_scope_id();
    on_cleanup_in_scope(parent_scope, move || {
        unregister_global_inputs_once(&reg, id);
    });
}

thread_local! {
    static LIVE_TEMPLATE_SLOT_OWNER: Cell<Option<ScopeId>> = const { Cell::new(None) };
}

/// RAII guard recording the `owner_scope` of the currently executing live-template slot closure
/// so [`LiveViewSlot`] distinguishes a component's direct `view!` slot from a nested provider.
pub(super) struct LiveTemplateSlotGuard(Option<ScopeId>);

impl LiveTemplateSlotGuard {
    #[inline]
    pub(super) fn enter(owner_scope: ScopeId) -> Self {
        let prev = LIVE_TEMPLATE_SLOT_OWNER.with(|slot| slot.replace(Some(owner_scope)));
        Self(prev)
    }
}

impl Drop for LiveTemplateSlotGuard {
    #[inline]
    fn drop(&mut self) {
        LIVE_TEMPLATE_SLOT_OWNER.with(|slot| slot.set(self.0));
    }
}

#[inline]
fn live_template_slot_owner() -> Option<ScopeId> {
    LIVE_TEMPLATE_SLOT_OWNER.with(Cell::get)
}

/// Live reparentable carrier for an `AnyView` or `Option<AnyView>` prop passed into a repeatable
/// `#[component_with_origins]`, keeping real live children (and their `Signal`s / `LocalSignal`s)
/// alive across parent literal-prop remounts via O(1) `ChildGroupTree` reparenting.
///
/// Automatically falls back to mounting directly in `current_scope_id()` (marking `non_hoisted`)
/// whenever the component wraps `children` inside a nested scope (such as `ScopedTheme`,
/// `UiProvider`, `ThemeProvider`, `Show`, or `For`) so context inheritance is never broken.
#[doc(hidden)]
#[derive(Clone)]
pub struct LiveViewSlot {
    inner: Rc<RefCell<LiveViewSlotInner>>,
}

#[inline]
fn theme_scope_changed(parent_scope: ScopeId, mount_scope: ScopeId) -> bool {
    let parent_theme = in_scope(parent_scope, try_use_context::<ThemeScope>);
    let mount_theme = in_scope(mount_scope, try_use_context::<ThemeScope>);
    match (parent_theme, mount_theme) {
        (None, None) => false,
        (Some(a), Some(b)) => a.theme_signal() != b.theme_signal(),
        _ => true,
    }
}

struct LiveViewSlotInner {
    parent_scope: ScopeId,
    comp_scope: Option<ScopeId>,
    slot_place: Place,
    initial: Option<AnyView>,
    mounted: Option<(ScopeId, MountedView)>,
    reattached: bool,
    suspended: bool,
    non_hoisted: bool,
}

impl LiveViewSlot {
    /// Wraps a non-empty [`AnyView`] prop for live preservation across component remounts.
    #[doc(hidden)]
    pub fn new(parent_scope: ScopeId, slot_place: Place, view: AnyView) -> Self {
        Self {
            inner: Rc::new(RefCell::new(LiveViewSlotInner {
                parent_scope,
                comp_scope: None,
                slot_place,
                initial: Some(view),
                mounted: None,
                reattached: false,
                suspended: false,
                non_hoisted: false,
            })),
        }
    }

    /// Binds the component's own `ScopeId` right before initial render or remount so
    /// [`Self::as_view`] can verify that `children` mounts directly in `comp_scope`.
    pub(crate) fn set_comp_scope(&self, scope: ScopeId) {
        self.inner.borrow_mut().comp_scope = Some(scope);
    }

    /// Returns `true` if `children` mounted inside a nested child scope or context provider and
    /// could not be hoisted.
    pub(crate) fn is_non_hoisted(&self) -> bool {
        self.inner.borrow().non_hoisted
    }

    /// Produces an [`AnyView`] that mounts the original view ONCE on first mount into a dedicated
    /// `RegionId` + `ChildPlace` under `parent_scope` when `current_scope_id() == comp_scope` and
    /// no ambient theme context changed, or directly inside `current_scope_id()` otherwise.
    #[doc(hidden)]
    pub fn as_view(&self) -> AnyView {
        let inner = Rc::clone(&self.inner);
        AnyView::passed_on(ViewFn::new(
            move |cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>| {
                let target_region = target.ensure_region(cx);
                let palette = target.token_palette();
                let existing = {
                    let guard = inner.borrow();
                    guard.mounted.map(|(s, view)| (s, view, guard.suspended))
                };
                if let Some((slot_scope, view, was_suspended)) = existing {
                    if was_suspended {
                        set_scope_activity(slot_scope, ScopeActivity::Active);
                    }
                    view.show_in(cx, target_region, None);
                    let mut guard = inner.borrow_mut();
                    guard.suspended = false;
                    guard.reattached = true;
                    return;
                }
                let (parent_scope, comp_scope, slot_place, initial) = {
                    let mut guard = inner.borrow_mut();
                    (
                        guard.parent_scope,
                        guard.comp_scope,
                        guard.slot_place,
                        guard.initial.take(),
                    )
                };
                let Some(view) = initial else {
                    return;
                };
                let mount_scope = current_scope_id();
                let is_direct = comp_scope == Some(mount_scope)
                    || (comp_scope.is_some()
                        && live_template_slot_owner() == comp_scope
                        && parent_scope_of(mount_scope) == comp_scope);
                if !is_direct || theme_scope_changed(parent_scope, mount_scope) {
                    inner.borrow_mut().non_hoisted = true;
                    view.mount(cx, target);
                    return;
                }
                let slot_scope = ChildPlace::reserve_at(parent_scope, slot_place)
                    .create_scope()
                    .unwrap_or(parent_scope);
                let view = MountedView::new(cx, slot_scope, target_region, palette, view);
                let mut guard = inner.borrow_mut();
                guard.mounted = Some((slot_scope, view));
                guard.reattached = true;
                guard.suspended = false;
            },
        ))
    }

    /// Detaches this live slot's `RegionId` from the parent component's old tree BEFORE the parent
    /// component's scope is disposed so `tx.remove` never destroys live children.
    pub(crate) fn detach(&self, cx: &mut MountCx<'_>) {
        let mut guard = self.inner.borrow_mut();
        guard.reattached = false;
        if let Some((_, view)) = guard.mounted {
            view.take_out(cx);
        }
    }

    /// Parks a previously hoisted slot that was NOT re-attached by a conditional remount into the
    /// component's inactive `Switch` branch and suspends its reactive scope so zero effects keep
    /// firing and zero `RegionSlot`s leak.
    pub(crate) fn park_if_unattached(&self, cx: &mut MountCx<'_>, parking_region: RegionId) {
        let mut guard = self.inner.borrow_mut();
        if let Some((slot_scope, view)) = guard.mounted
            && !guard.reattached
        {
            view.show_in(cx, parking_region, None);
            if !guard.suspended {
                set_scope_activity(slot_scope, ScopeActivity::Suspended);
                guard.suspended = true;
            }
        }
    }
}

/// Captures a component callsite location helper for `#[component_with_origins]`.
#[doc(hidden)]
#[track_caller]
#[inline]
pub fn slot_call_place() -> Place {
    Location::caller()
}

/// 2-level autoref specialization wrapper intercepting `AnyView` and `Option<AnyView>` props so
/// live children survive parent component literal-prop remounts via O(1) `ChildGroupTree`
/// reparenting (without replacing live children with Component Page placeholders).
#[doc(hidden)]
pub struct LiveSlotWrap<T>(Cell<Option<T>>);

impl<T> LiveSlotWrap<T> {
    /// Wraps `value` for one-shot extraction.
    #[inline]
    pub fn new(value: T) -> Self {
        Self(Cell::new(Some(value)))
    }

    #[inline]
    fn take(&self) -> T {
        self.0
            .take()
            .unwrap_or_else(|| unreachable!("LiveSlotWrap extracted once"))
    }
}

/// The value of a prop for the first render, and how to make it again for a later one. `None` when
/// the prop cannot be made again.
pub type LiveSlotProp<T> = (T, Option<Rc<dyn Fn() -> T>>);

/// High-priority autoref level for `AnyView` and `Option<AnyView>` props.
#[doc(hidden)]
pub trait LiveSlotL2View {
    type Inner;
    fn nv_live_slot(
        &self,
        parent_scope: ScopeId,
        slot_place: Place,
        slots: &mut Vec<LiveViewSlot>,
    ) -> LiveSlotProp<Self::Inner>;
}

impl LiveSlotL2View for &LiveSlotWrap<AnyView> {
    type Inner = AnyView;

    fn nv_live_slot(
        &self,
        parent_scope: ScopeId,
        slot_place: Place,
        slots: &mut Vec<LiveViewSlot>,
    ) -> LiveSlotProp<AnyView> {
        let orig = self.take();
        if orig.is_empty() {
            return (orig, Some(Rc::new(AnyView::empty)));
        }
        let slot = LiveViewSlot::new(parent_scope, slot_place, orig);
        let first = slot.as_view();
        slots.push(slot.clone());
        let make: Rc<dyn Fn() -> AnyView> = Rc::new(move || slot.as_view());
        (first, Some(make))
    }
}

impl LiveSlotL2View for &LiveSlotWrap<Option<AnyView>> {
    type Inner = Option<AnyView>;

    fn nv_live_slot(
        &self,
        parent_scope: ScopeId,
        slot_place: Place,
        slots: &mut Vec<LiveViewSlot>,
    ) -> LiveSlotProp<Option<AnyView>> {
        let orig = self.take();
        match orig {
            None => (None, Some(Rc::new(|| None))),
            Some(v) if v.is_empty() => (Some(v), Some(Rc::new(|| Some(AnyView::empty())))),
            Some(v) => {
                let slot = LiveViewSlot::new(parent_scope, slot_place, v);
                let first = Some(slot.as_view());
                slots.push(slot.clone());
                let make: Rc<dyn Fn() -> Option<AnyView>> = Rc::new(move || Some(slot.as_view()));
                (first, Some(make))
            }
        }
    }
}

/// Blanket fallback for all non-`AnyView` props (zero bounds on `T`).
#[doc(hidden)]
pub trait LiveSlotL1Fallback {
    type Inner;
    fn nv_live_slot(
        &self,
        parent_scope: ScopeId,
        slot_place: Place,
        slots: &mut Vec<LiveViewSlot>,
    ) -> LiveSlotProp<Self::Inner>;
}

impl<T> LiveSlotL1Fallback for LiveSlotWrap<T> {
    type Inner = T;

    fn nv_live_slot(
        &self,
        _parent_scope: ScopeId,
        _slot_place: Place,
        _slots: &mut Vec<LiveViewSlot>,
    ) -> LiveSlotProp<T> {
        (self.take(), None)
    }
}
