//! Pure scratch-tree `measure_root` implementation for [`crate::YogaLayoutEngine`].
//!
//! Runs dry-run sizing on an isolated scratch Yoga tree so committed `nodes`, `computed_rects`,
//! `layout_dirty`, `last_pass`, clean-frame caching, and `measurer_panicked` on the live engine
//! remain completely untouched.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use nativeview_layout::{SizeConstraints, SurfaceMeasure};
use nativeview_store::{NodeId, NodeStore};

use crate::ffi::{nv_yg_config_set_point_scale_factor, nv_yg_node_measure_layout};
use crate::real::YogaLayoutEngine;

#[inline]
pub(crate) fn measure_root_dry_run(
    engine: &YogaLayoutEngine,
    store: &NodeStore,
    root: NodeId,
    constraints: SizeConstraints,
    ideal: bool,
) -> SurfaceMeasure {
    let empty = SurfaceMeasure {
        width: 0.0,
        height: 0.0,
        first_baseline: f32::NAN,
        last_baseline: f32::NAN,
    };
    if !store.is_live(root) || !constraints.is_finite_valid() {
        return empty;
    }
    let Ok(mut scratch) = YogaLayoutEngine::with_text_measurer(Arc::clone(&engine.text_measurer))
    else {
        return empty;
    };
    scratch.dry_run = true;
    scratch.active_root = root;
    scratch.resp.media_env = engine.resp.media_env;
    let _ = scratch.resp.rebuild_counts(store);
    if scratch.resp.active() {
        scratch.resp.media_signature =
            scratch.resp.media_breakpoints.signature(&scratch.resp.media_env);
        scratch.resp.media_signature_dirty = false;
    }
    for &slot in engine.measure_hooks.order_slots() {
        if let Some(hook) = engine.measure_hooks.get(slot) {
            scratch
                .measure_hooks
                .register(slot, Arc::clone(hook), nativeview_store::TableSet::EMPTY);
        }
    }
    // Hoisted roots stay out of every dry-run child list (`exclude_overlay_from_dom_parent`).
    {
        let env = crate::responsive::display_env_of(&scratch.resp, None);
        let _ = scratch.top_layer.refresh(store, root, &env);
    }
    let scale = engine.last_pass.map_or(1.0, |(_, _, _, s)| s);
    // SAFETY: `scratch.config` is a live owned `YGConfigRef`; initializes scale factor even when
    // `measure_root` runs before the first `compute_layout`.
    unsafe {
        nv_yg_config_set_point_scale_factor(scratch.config, scale);
    }
    scratch.sync_subtree_if_unseen_with_env(store, root);
    scratch.typo_dirty = true;
    scratch.propagate_typography(store, root, None);
    scratch.sync_responsive_paragraphs(store, None);
    let root_avail_w = if ideal || !constraints.max_w.is_finite() { f32::NAN } else { constraints.max_w };
    let _ = scratch.prelayout_placeholder_widgets(store, root_avail_w, scale, false);
    let Some(root_yg) = scratch.nodes.get(&root).map(|e| e.yg_node) else {
        return empty;
    };
    scratch.measurer_panicked.store(false, Ordering::Release);
    let run_measure = |sc: &mut YogaLayoutEngine| {
        let _scope = crate::measure::ActiveYogaMeasureScope::enter(
            store,
            &sc.paragraphs,
            &*sc.text_measurer,
            &sc.measure_hooks,
            &sc.resolved_text,
            &sc.indef_row_leaves,
            &sc.measurer_panicked,
        );
        // SAFETY: `root_yg` and all descendants live inside `sc` for the duration of this call;
        // `_scope` holds shared borrows until after `nv_yg_node_measure_layout` returns.
        unsafe {
            nv_yg_node_measure_layout(
                root_yg,
                constraints.min_w,
                constraints.max_w,
                constraints.min_h,
                constraints.max_h,
                u8::from(ideal),
            )
        }
    };
    let mut raw = run_measure(&mut scratch);
    if scratch.resp.has_container_nodes {
        for _ in 0..crate::responsive::MAX_CONTAINER_PASSES {
            if !scratch.update_container_scopes_after_pass(store, root, None) {
                break;
            }
            let _ = scratch.prelayout_placeholder_widgets(store, root_avail_w, scale, false);
            raw = run_measure(&mut scratch);
        }
    }
    if scratch.prelayout_placeholder_widgets(store, root_avail_w, scale, true) {
        raw = run_measure(&mut scratch);
    }
    let _panicked = scratch.measurer_panicked.swap(false, Ordering::AcqRel);
    let clamp = |v: f32, lo: f32, hi: f32| {
        let f = if v.is_finite() && v >= 0.0 { v } else { 0.0 };
        if ideal {
            f
        } else {
            let capped = if hi.is_finite() { f.min(hi) } else { f };
            capped.max(lo)
        }
    };
    SurfaceMeasure {
        width: clamp(raw.width, constraints.min_w, constraints.max_w),
        height: clamp(raw.height, constraints.min_h, constraints.max_h),
        first_baseline: f32::NAN,
        last_baseline: f32::NAN,
    }
}
