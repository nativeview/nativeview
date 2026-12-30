//! State initialization, reactive bounds synchronization, and live `FocusTrap` coordination for
//! [`crate::Sheet`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use crate::theme::SpringSpec;
use nativeview_interop::traits::{HostToolkit, ReducedMotion, use_trait};
use nativeview_primitives::focus::notify_focus_scope_restored;
use nativeview_primitives::sheet::{SheetDetent, SheetEdge, SheetSnapOutcome, SheetState};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, StoredValue, create_effect, untrack};
use nativeview_tables::LayoutDirection;
use nativeview_view::use_browser_viewport_alignment;

use super::floating::{
    resolve_floating_geometry, resolve_sheet_state_bounds, sheet_safe_area_insets,
};
use crate::components::layout::keyboard::avoiding::use_keyboard_insets;
use crate::components::layout::safe_area::SafeAreaEdges;
use crate::components::overlays::sheet::dock::SheetDockHandle;
use crate::components::overlays::sheet::parts::{
    live_viewport_extent, resolve_detents, resolve_layout_dir,
};
use crate::components::overlays::{TrapCleanupState, register_trap_cleanup};
use crate::focus::{
    FocusTrap, FocusTrapAction, current_focused_id, notify_focus_scope, use_focus_scope,
};
use crate::parts::ModalCloseLatch;

/// Initializes the reactive [`SheetState`] signal from sheet configuration props.
#[allow(clippy::too_many_arguments)]
pub fn init_sheet_state(
    open_copy: CopyProp<bool>,
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    detents_copy: CopyProp<Vec<SheetDetent>>,
    initial_detent_copy: CopyProp<usize>,
    width_copy: CopyProp<f32>,
    vp_override_copy: CopyProp<Option<f32>>,
    floating_copy: CopyProp<bool>,
    inset_copy: CopyProp<Option<f32>>,
    under_toolbar_copy: CopyProp<bool>,
    safe_area_copy: CopyProp<SafeAreaEdges>,
    dismissible_copy: CopyProp<bool>,
    spring_copy: CopyProp<Option<SpringSpec>>,
    dock: Option<SheetDockHandle>,
) -> LocalSignal<SheetState> {
    LocalSignal::new(untrack(|| {
        let e = edge_copy.get();
        let side = e.resolve(resolve_layout_dir(dir_copy.get()));
        let d = resolve_detents(e, &detents_copy.get(), width_copy.get());
        let vp = live_viewport_extent(e, vp_override_copy.get());
        let geom = resolve_floating_geometry(floating_copy.get(), inset_copy.get());
        let safe = sheet_safe_area_insets(safe_area_copy.get(), side);
        let fit_only = !d.is_empty() && d.iter().all(|det| det.is_fit_content());
        let (extra_ext, max_cap) = resolve_sheet_state_bounds(
            side,
            geom,
            safe,
            use_keyboard_insets(),
            use_browser_viewport_alignment(),
            under_toolbar_copy.get(),
            fit_only,
        );
        let mut st = SheetState::new(e, &d, initial_detent_copy.get(), vp)
            .with_dismissible(dismissible_copy.get())
            .with_dockable(dock.is_some_and(|dk| dk.is_mounted()))
            .with_edge_inset_px(geom.edge_inset_px())
            .with_extra_extent_px(extra_ext)
            .with_max_extent_cap_px(max_cap)
            .with_reduced_motion(use_trait::<ReducedMotion>())
            .with_open_immediate(open_copy.get());
        if let Some(sp) = spring_copy.get() {
            st = st.with_spring(sp);
        }
        st
    }))
}

/// Watches safe-area, keyboard, floating-inset, and detent props to keep sheet bounds synced.
#[allow(clippy::too_many_arguments)]
pub fn watch_sheet_bounds_sync(
    edge_copy: CopyProp<SheetEdge>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    width_copy: CopyProp<f32>,
    detents_copy: CopyProp<Vec<SheetDetent>>,
    floating_copy: CopyProp<bool>,
    inset_copy: CopyProp<Option<f32>>,
    under_toolbar_copy: CopyProp<bool>,
    safe_area_copy: CopyProp<SafeAreaEdges>,
    state: LocalSignal<SheetState>,
) {
    create_effect(move || {
        let e = edge_copy.get();
        let w = width_copy.get();
        let fit_only = detents_copy.with(|raw| {
            let d = resolve_detents(e, raw, w);
            !d.is_empty() && d.iter().all(|det| det.is_fit_content())
        });
        let side = e.resolve(resolve_layout_dir(dir_copy.get()));
        let geom = resolve_floating_geometry(floating_copy.get(), inset_copy.get());
        let safe = sheet_safe_area_insets(safe_area_copy.get(), side);
        let (extra, max_cap) = resolve_sheet_state_bounds(
            side,
            geom,
            safe,
            use_keyboard_insets(),
            use_browser_viewport_alignment(),
            under_toolbar_copy.get(),
            fit_only,
        );
        let (extra_diff, cap_diff) = state.with_untracked(|s| {
            let ed = (s.extra_extent_px() - extra).abs() > 1e-4;
            let cd = match (s.max_extent_cap_px(), max_cap) {
                (None, None) => false,
                (Some(a), Some(b)) => (a - b).abs() > 1e-4,
                _ => true,
            };
            (ed, cd)
        });
        if extra_diff || cap_diff {
            state.with_mut(|s| {
                if extra_diff {
                    s.set_extra_extent_px(extra);
                }
                if cap_diff {
                    s.set_max_extent_cap_px(max_cap);
                }
            });
        }
    });
}

/// Creates the sheet's focus trap signal, cleanup state, and ambient focus scope handle.
pub fn use_sheet_focus_trap(
    on_focus_change: Option<Callback<Option<String>>>,
) -> (
    LocalSignal<FocusTrap>,
    Rc<RefCell<TrapCleanupState>>,
    Option<LocalSignal<crate::focus::FocusScope>>,
) {
    let focus_scope = use_focus_scope();
    let cleanup = Rc::new(RefCell::new(TrapCleanupState {
        on_focus_change,
        ..TrapCleanupState::default()
    }));
    (LocalSignal::new(FocusTrap::default()), cleanup, focus_scope)
}

/// Registers scope-disposal cleanup so an unmounted sheet always restores trapped focus.
pub fn register_sheet_panel_cleanup(
    trap: LocalSignal<FocusTrap>,
    cleanup: Rc<RefCell<TrapCleanupState>>,
    focus_scope: Option<LocalSignal<crate::focus::FocusScope>>,
) {
    register_trap_cleanup(trap, cleanup, focus_scope);
}

/// Activates the sheet's focus trap when the sheet opens inside `store`.
pub fn sync_focus_on_open_in_store(
    store: &nativeview_store::NodeStore,
    root: nativeview_store::NodeId,
    trap: LocalSignal<FocusTrap>,
    cleanup: &Rc<RefCell<TrapCleanupState>>,
    prev_focus_copy: CopyProp<Option<Cow<'static, str>>>,
    on_focus_change: Option<Callback<Option<String>>>,
) {
    if trap.with_untracked(|t| t.is_open()) {
        return;
    }
    let prev = untrack(|| prev_focus_copy.get())
        .filter(|pf| !pf.is_empty())
        .map(Cow::into_owned)
        .or_else(current_focused_id);
    let initial_focus = trap.with_mut(|t| t.activate_in_store(store, root, prev.clone()));
    let prev_node = trap.with_untracked(|t| t.previous_focus_node());
    {
        let mut c = cleanup.borrow_mut();
        c.active = true;
        c.trap_root = Some(root);
        c.previous_focus = prev;
        c.previous_focus_node = prev_node;
        c.active_focus = initial_focus.clone();
    }
    if let Some(ref fid) = initial_focus {
        notify_focus_scope(fid);
    }
    if let Some(handler) = on_focus_change {
        let _ = handler.try_call(initial_focus);
    }
}

/// Updates the focus-restore target while the sheet's focus trap is open.
pub fn sync_previous_focus_target(
    trap: LocalSignal<FocusTrap>,
    cleanup: &Rc<RefCell<TrapCleanupState>>,
    prev_focus_copy: CopyProp<Option<Cow<'static, str>>>,
) {
    if !trap.with_untracked(|t| t.is_open()) {
        return;
    }
    let Some(next) = untrack(|| prev_focus_copy.get())
        .filter(|pf| !pf.is_empty())
        .map(Cow::into_owned)
    else {
        return;
    };
    trap.with_mut(|t| t.set_previous_focus(Some(next.clone())));
    let mut c = cleanup.borrow_mut();
    if c.previous_focus.as_deref() != Some(next.as_str()) {
        c.previous_focus = Some(next);
        c.previous_focus_node = None;
    }
}

/// Deactivates the sheet's focus trap on close and restores previous focus.
pub fn sync_focus_on_close_in_store(
    store: &nativeview_store::NodeStore,
    trap: LocalSignal<FocusTrap>,
    cleanup: &Rc<RefCell<TrapCleanupState>>,
    prev_focus_copy: CopyProp<Option<Cow<'static, str>>>,
    on_focus_change: Option<Callback<Option<String>>>,
) {
    if !trap.with_untracked(|t| t.is_open()) {
        return;
    }
    sync_previous_focus_target(trap, cleanup, prev_focus_copy);
    let restored = trap.with_mut(|t| t.deactivate_in_store(store));
    {
        let mut c = cleanup.borrow_mut();
        c.active = false;
        c.trap_root = None;
        c.previous_focus = None;
        c.previous_focus_node = None;
        c.active_focus = None;
    }
    if let Some(ref fid) = restored {
        notify_focus_scope_restored(fid);
    }
    if let Some(handler) = on_focus_change {
        let _ = handler.try_call(restored);
    }
}

/// Handles `Tab` / `Shift+Tab` cycling inside an open sheet's focus trap.
pub fn handle_sheet_tab_key(
    store: &nativeview_store::NodeStore,
    root: nativeview_store::NodeId,
    current_focused: Option<nativeview_store::NodeId>,
    shift: bool,
    trap: LocalSignal<FocusTrap>,
    cleanup: &Rc<RefCell<TrapCleanupState>>,
    on_focus_change: Option<Callback<Option<String>>>,
) -> bool {
    if let FocusTrapAction::FocusChanged(next_id) =
        trap.with_mut(|t| t.handle_key_in_store(store, root, current_focused, "Tab", shift))
    {
        cleanup.borrow_mut().active_focus = Some(next_id.clone());
        notify_focus_scope(&next_id);
        if let Some(handler) = on_focus_change {
            let _ = handler.try_call(Some(next_id));
        }
        return true;
    }
    false
}

/// Builds `(dismiss, dock, apply_outcome)` callbacks coordinating sheet close/dock transitions.
#[allow(clippy::too_many_arguments)]
pub fn build_sheet_outcome_handlers(
    open_copy: CopyProp<bool>,
    prev_focus_copy: CopyProp<Option<Cow<'static, str>>>,
    dock: Option<SheetDockHandle>,
    state: LocalSignal<SheetState>,
    closed_by_native: StoredValue<bool>,
    dialog_resync_nonce: LocalSignal<u32>,
    trap: LocalSignal<FocusTrap>,
    cleanup: &Rc<RefCell<TrapCleanupState>>,
    latch: ModalCloseLatch,
    on_open_change: Option<Callback<bool>>,
    on_close: Option<Callback<()>>,
    on_dock: Option<Callback<()>>,
    on_detent_change: Option<Callback<SheetDetent>>,
    use_native_docked: impl Fn() -> bool + Copy + 'static,
    sync_presenter: impl Fn() + Copy + 'static,
    ensure_anim_loop: impl Fn() + Copy + 'static,
) -> (Callback<()>, Callback<()>, Callback<SheetSnapOutcome>) {
    let restore_if_still_open = move || {
        if !untrack(|| open_copy.get()) {
            return;
        }
        closed_by_native.set(false);
        if let Some(dk) = dock {
            dk.set_docked(false);
        }
        let is_live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        let animate = is_live && !untrack(use_native_docked);
        state.with_mut(|s| {
            let idx = s.active_index();
            s.open_at(idx, animate);
        });
        dialog_resync_nonce.with_mut(|n| *n = n.wrapping_add(1));
        sync_presenter();
        if animate {
            ensure_anim_loop();
        }
    };

    let cleanup_dismiss = Rc::clone(cleanup);
    let dismiss = Callback::new(move |()| {
        if !latch.is_open() {
            restore_if_still_open();
            return;
        }
        if let Some(dk) = dock {
            dk.set_docked(false);
        }
        sync_previous_focus_target(trap, &cleanup_dismiss, prev_focus_copy);
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_close {
            let _ = handler.try_call(());
        }
        restore_if_still_open();
    });

    let cleanup_dock = Rc::clone(cleanup);
    let trigger_dock = Callback::new(move |()| {
        if !latch.is_open() {
            restore_if_still_open();
            return;
        }
        if let Some(dk) = dock {
            dk.set_docked(true);
        }
        sync_previous_focus_target(trap, &cleanup_dock, prev_focus_copy);
        let _ = latch.close(on_open_change);
        if let Some(handler) = on_dock.or(on_close) {
            let _ = handler.try_call(());
        }
        restore_if_still_open();
    });

    let apply_outcome = Callback::new(move |outcome: SheetSnapOutcome| match outcome {
        SheetSnapOutcome::Snapped { detent, .. } => {
            if let Some(dk) = dock {
                dk.set_docked(false);
            }
            sync_presenter();
            ensure_anim_loop();
            if !untrack(|| open_copy.get())
                && let Some(handler) = on_open_change
            {
                let _ = handler.try_call(true);
            }
            if let Some(handler) = on_detent_change {
                let _ = handler.try_call(detent);
            }
        }
        SheetSnapOutcome::Dismissed => {
            sync_presenter();
            ensure_anim_loop();
            let _ = dismiss.try_call(());
        }
        SheetSnapOutcome::Docked => {
            if let Some(dk) = dock {
                dk.set_docked(true);
            }
            sync_presenter();
            ensure_anim_loop();
            let _ = trigger_dock.try_call(());
        }
    });

    (dismiss, trigger_dock, apply_outcome)
}
