//! `wasm32` `setTimeout` completion fallback for finite `MotionValue` animations with no live
//! WAAPI track driving their completion (unbound values or shorter concurrent channels in a
//! merged transform group).

use nativeview_motion::value::{MotionValueArena, MotionValueId};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use super::{with_driver, Driver};
use super::super::unbound_timeout_delay_ms;

/// `setTimeout` completing an active finite `MotionValue` animation that has no live DOM tracks.
pub(in crate::waapi_value) struct UnboundTimer {
    handle: i32,
    _cb: Closure<dyn FnMut()>,
    pub(super) serial: u32,
    pub(super) total_ms: f64,
    pub(super) started_now_ms: f64,
    pub(super) started_elapsed_ms: f64,
    pub(super) time_scale: f32,
}

impl Drop for UnboundTimer {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(self.handle);
        }
    }
}

impl Driver {
    pub(super) fn cancel_unbound(&mut self, root: MotionValueId) {
        self.unbound_timers.remove(&root);
    }

    pub(super) fn schedule_unbound(
        &mut self,
        root: MotionValueId,
        serial: u32,
        total_ms: f64,
        elapsed_ms: f64,
        time_scale: f32,
        now_ms: f64,
    ) {
        self.cancel_unbound(root);
        let Some(delay_ms) = unbound_timeout_delay_ms(total_ms, elapsed_ms, time_scale) else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let values = self.values;
        let cb: Closure<dyn FnMut()> = Closure::new(move || {
            let fired = with_driver(values, |d| {
                d.unbound_timers
                    .get(&root)
                    .is_some_and(|t| t.serial == serial)
                    .then(|| d.unbound_timers.remove(&root))
                    .flatten()
            })
            .flatten();
            drop(fired);
            values.with_arena(|a| a.finish_presented(root, serial));
        });
        if let Ok(handle) =
            window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.as_ref().unchecked_ref(), delay_ms)
        {
            self.unbound_timers.insert(
                root,
                UnboundTimer {
                    handle,
                    _cb: cb,
                    serial,
                    total_ms,
                    started_now_ms: now_ms,
                    started_elapsed_ms: elapsed_ms,
                    time_scale,
                },
            );
        }
    }

    pub(super) fn sync_unbound(&mut self, arena: &MotionValueArena, root: MotionValueId) {
        let Some(active) = arena.animation(root).filter(|a| !a.is_finished()) else {
            self.cancel_unbound(root);
            return;
        };
        let total_ms = f64::from(active.duration_s()) * 1000.0;
        let has_live_tracks = self.running.values().any(|r| r.root == root && !r.tracks.is_empty())
            || self
                .running_groups
                .values()
                .any(|rg| rg.finish_root == Some(root) && !rg.tracks.is_empty());
        if !total_ms.is_finite() || has_live_tracks {
            self.cancel_unbound(root);
            return;
        }
        let serial = arena.animation_serial(root);
        let elapsed_ms = f64::from(active.elapsed_s()) * 1000.0;
        let time_scale = arena.time_scale();
        let now_ms = nativeview_backend_web::performance_now_ms();
        self.schedule_unbound(root, serial, total_ms, elapsed_ms, time_scale, now_ms);
    }
}
