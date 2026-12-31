//! Effect-body and terminal-event dispatch helpers for
//! [`crate::components::inputs::mask::InputMask`] with unified fault-epoch guarding.

use nativeview_primitives::input_mask::MaskPattern;
use nativeview_reactive::{Callback, CopyProp, StoredValue, untrack};

use crate::components::inputs::mask::binding::BindingKind;
use crate::components::inputs::mask::guard::{
    abort_batch, enter_mask_operation, mask_fault_epoch, mask_faulted_since, probe_causal,
};
use crate::components::inputs::mask::lifecycle::{
    consume_pre_blur_pattern, is_unchanged_reconciled_parent, pending_pattern_dirty_count,
    pending_reconcile_dirty_count, reconcile_dirty_count, should_defer_terminal,
    skip_already_reconciled,
};
use crate::components::inputs::mask::pump::{defer_after_deliver, schedule_deliver};
use crate::components::inputs::mask::validation::{ParentValue, Validation};

/// Executes `reconcile_effect`'s body with fault-epoch guarding around derived prop reads and
/// `apply_parent`, scheduling delivery only if no fault occurred.
pub fn run_reconcile_effect(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    read_parent: impl Fn(bool, bool) -> Option<(Option<ParentValue>, BindingKind)>,
    apply_parent: impl Fn(&Option<ParentValue>, u64, BindingKind) -> bool,
    deliver: impl Fn() + Copy + 'static,
) {
    let Some(start_epoch) = enter_mask_operation(validation) else {
        return;
    };
    let Some((parent, active_kind)) = read_parent(false, false) else {
        return;
    };
    if mask_faulted_since(validation, start_epoch) {
        abort_batch(validation);
        return;
    }
    if pending.try_with(|p| *p) != Ok(true)
        && skip_already_reconciled(validation, &parent, active_kind)
    {
        return;
    }
    let dc = reconcile_dirty_count(validation);
    if apply_parent(&parent, dc, active_kind) && !mask_faulted_since(validation, start_epoch) {
        schedule_deliver(validation, start_epoch, deliver);
    }
}

/// Executes `pattern_effect`'s body with fault-epoch guarding around derived `pattern_copy.get()`
/// and `sync_pattern_now`, scheduling delivery only if no fault occurred.
pub fn run_pattern_effect(
    validation: StoredValue<Validation>,
    pattern_copy: CopyProp<MaskPattern>,
    sync_pattern_now: impl Fn(MaskPattern) -> bool,
    deliver: impl Fn() + Copy + 'static,
) {
    let Some(start_epoch) = enter_mask_operation(validation) else {
        return;
    };
    let next_pat = pattern_copy.get();
    if mask_faulted_since(validation, start_epoch) {
        abort_batch(validation);
        return;
    }
    if consume_pre_blur_pattern(validation) {
        return;
    }
    if sync_pattern_now(next_pat) && !mask_faulted_since(validation, start_epoch) {
        schedule_deliver(validation, start_epoch, deliver);
    }
}

/// Handles `InputMask`'s `on_blur` event with fault-epoch guarding across composition finish and
/// causal deferral probes.
pub fn dispatch_mask_blur(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    finish: impl FnOnce(),
    deliver: impl Fn() + Copy + 'static,
    run_blur: impl Fn(u64) + Copy + 'static,
) {
    let Some(start_epoch) = enter_mask_operation(validation) else {
        return;
    };
    finish();
    if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
        return;
    }
    let blur_epoch = validation.try_with(|v| v.edit_epoch).unwrap_or(0);
    let Some(defer) = probe_causal(validation, start_epoch, || {
        should_defer_terminal(validation, pending)
    }) else {
        abort_batch(validation);
        return;
    };
    if defer {
        let _ = validation.try_write(|v| v.blur_pending = true);
    }
    defer_after_deliver(validation, pending, start_epoch, deliver, move || {
        run_blur(blur_epoch)
    });
}

/// Callback reading the active controlled parent value and binding kind.
pub type ParentReader<'a> = &'a dyn Fn(bool, bool) -> Option<(Option<ParentValue>, BindingKind)>;

/// Eagerly settles pending `reconcile_effect` / `pattern_effect` work before a same-batch input,
/// aborting immediately without mutating or recording `pre_blur_*settled` if any derived prop
/// read or causal probe faults.
#[allow(clippy::too_many_arguments)]
pub fn settle_mask_effects(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    pattern_copy: CopyProp<MaskPattern>,
    read_parent: Option<ParentReader<'_>>,
    apply_parent: impl Fn(&Option<ParentValue>, u64, BindingKind) -> bool,
    sync_pattern_now: impl Fn(MaskPattern) -> bool,
) -> bool {
    let start_epoch = mask_fault_epoch(validation);
    let mut did_work = false;
    if let Some(read_parent) = read_parent {
        let dc = pending_reconcile_dirty_count(validation);
        if mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return false;
        }
        if let Some(dc) = dc {
            let read = untrack(|| read_parent(false, false));
            if mask_faulted_since(validation, start_epoch) {
                abort_batch(validation);
                return false;
            }
            if let Some((parent, active_kind)) = read {
                did_work = true;
                if pending.try_with(|p| *p) == Ok(true)
                    || !is_unchanged_reconciled_parent(validation, &parent, active_kind)
                {
                    let _ = apply_parent(&parent, dc, active_kind);
                }
                if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
                    abort_batch(validation);
                    return false;
                }
                let _ = validation.try_write(|v| {
                    v.pre_blur_settled = Some((dc, active_kind, parent.clone()));
                });
            }
        }
    }
    let pat_dc = pending_pattern_dirty_count(validation);
    if mask_faulted_since(validation, start_epoch) {
        abort_batch(validation);
        return false;
    }
    if let Some(dc) = pat_dc {
        let next_pat = untrack(|| pattern_copy.get());
        if mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return false;
        }
        did_work = true;
        let _ = sync_pattern_now(next_pat);
        if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return false;
        }
        let _ = validation.try_write(|v| v.pre_blur_pattern_settled = Some(dc));
    }
    did_work
}

/// Handles `InputMask`'s `on_submit` event with fault-epoch guarding across causal deferral probes.
pub fn dispatch_mask_submit(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    deliver: impl Fn() + Copy + 'static,
    cb: Callback<String>,
    text: String,
) {
    let Some(start_epoch) = enter_mask_operation(validation) else {
        return;
    };
    defer_after_deliver(validation, pending, start_epoch, deliver, move || {
        let _ = cb.try_call(text);
    });
}
