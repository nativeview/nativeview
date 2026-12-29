//! `wasm32` backdrop-safe routed `MotionChannel::Opacity` playback for [`super::Driver`],
//! sharing [`crate::backdrop::dom`]'s multiplicative opacity composer with `Declarative` and
//! `WebPresence` fades.

use nativeview_abi::NodeId;
use nativeview_motion::value::{MotionValueArena, MotionValueId};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::backdrop::compose::OpacityCurve;
use crate::backdrop::dom::register_plan_contributions;
use crate::backdrop::BackdropOpacityPlan;
use crate::waapi_dom::{element_animate, element_hold, set};

use super::groups::track_options;
use super::{Driver, Running};
use super::super::{WaapiAnimationPlan, WaapiKeyframePlan};

impl Driver {
    /// Launches backdrop-safe routed opacity tracks & holds via the shared multiplicative target
    /// composer across `plan`'s frontier targets, intermediate passive seeds, solid
    /// `wrapper_colors`, and `[data-nv-glass-layer]` decorations, keeping `plan.wrappers` at
    /// `opacity: 1` so descendant `backdrop-filter` surfaces stay live during `0 < opacity < 1`.
    pub(super) fn apply_opacity_routed(
        &mut self,
        arena: &MotionValueArena,
        node: NodeId,
        root: MotionValueId,
        rest: f32,
        compiled: Option<&(WaapiAnimationPlan, f64)>,
        plan: &BackdropOpacityPlan,
    ) -> Running {
        let mut tracks = Vec::new();
        let mut extra = Vec::new();
        let rest_clamped = if rest.is_finite() { rest.clamp(0.0, 1.0) } else { 1.0 };
        let time_scale = arena.time_scale();
        let rate = f64::from(time_scale.max(1e-4));
        let now_ms = nativeview_backend_web::performance_now_ms();

        // Preserve every track (both pre-loop intro tracks and delayed infinite loop tracks)
        // in `OpacityCurve` so multi-track `MotionValue` plans never drop their intro.
        let target_curve = compiled
            .and_then(|(anim_plan, seek_ms)| {
                OpacityCurve::from_waapi_plan(anim_plan, *seek_ms, now_ms, rate)
            })
            .unwrap_or(OpacityCurve::Static(rest_clamped));

        let sid = self.surface_id;
        let routed_any =
            register_plan_contributions(sid, node, false, plan, |id| self.element(id), &target_curve);

        for &wid in &plan.wrappers {
            if let Some(wel) = self.element(wid) {
                let frame = js_sys::Object::new();
                set(&frame, "opacity", &JsValue::from_str("1"));
                if let Some(a) = element_hold(&wel, &frame) {
                    extra.push(a);
                }
            }
        }

        // Sentinel timing tracks on `node` drive `presentation_elapsed_s` and `onfinish`.
        let mut on_finish = None;
        if let Some((anim_plan, seek_ms)) = compiled
            && let Some(rel) = self.element(node)
        {
            for tr in &anim_plan.tracks {
                let frames = js_sys::Array::new_with_length(2);
                for (i, off) in [0.0, 1.0].into_iter().enumerate() {
                    let obj = js_sys::Object::new();
                    set(&obj, "offset", &JsValue::from_f64(off));
                    set(&obj, "opacity", &JsValue::from_str("1"));
                    frames.set(i as u32, obj.into());
                }
                if let Some(a) = launch_raw_track(&rel, &frames, tr, *seek_ms, time_scale) {
                    tracks.push(a);
                }
            }
            if anim_plan.total_ms.is_finite()
                && let Some(last) = tracks.last()
            {
                let (values, serial) = (self.values, arena.animation_serial(root));
                let cb: Closure<dyn FnMut()> =
                    Closure::new(move || values.with_arena(|a| a.finish_presented(root, serial)));
                last.set_onfinish(Some(cb.as_ref().unchecked_ref()));
                on_finish = Some(cb);
            }
        }
        Running {
            root,
            tracks,
            hold: None,
            extra,
            routed_opacity_owner: routed_any.then_some((sid, node)),
            on_finish,
        }
    }
}

fn launch_raw_track(
    el: &Element,
    frames: &js_sys::Array,
    track: &WaapiKeyframePlan,
    seek_ms: f64,
    time_scale: f32,
) -> Option<Animation> {
    let options = track_options(track.delay_ms, track.duration_ms, track.iterations, track.direction, track.fill);
    let anim = element_animate(el, frames, &options)?;
    if (time_scale - 1.0).abs() > 1e-6 {
        set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(f64::from(time_scale)));
    }
    if seek_ms > 0.0 {
        anim.set_current_time(Some(seek_ms));
    }
    Some(anim)
}
