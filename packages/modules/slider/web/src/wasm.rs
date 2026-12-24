//! `wasm32` live DOM event listeners and fluid pointer/keyboard interaction for `SliderWebSystem`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_abi::num::format_f64_fixed;
use nativeview_backend_web::WebRootEventsCtx;
use nativeview_slider::{Slider, SliderEvent, SliderEventBufExt};
use nativeview_store::{NodeId, SharedNodeSlotTable};
use nativeview_tables::tables::Interaction;
use wasm_bindgen::JsCast;

use crate::fluid::{
    FluidSliderState, fluid_pointer_sample, fluid_step_for_key, format_fluid_track_transform_css,
};
use crate::should_prevent_slider_key;

#[derive(Debug, Clone, Copy)]
struct ActiveFluidDrag {
    node: NodeId,
    pointer_id: i32,
    last_value: f32,
    last_stretch: f32,
}

#[inline]
fn format_px<'a>(buf: &'a mut [u8; 32], px: f32) -> &'a str {
    let mut num = [0u8; 24];
    let s = format_f64_fixed(&mut num, f64::from(px), 2);
    let n = s.len();
    buf[..n].copy_from_slice(s.as_bytes());
    buf[n..n + 2].copy_from_slice(b"px");
    // SAFETY: `format_f64_fixed` and `"px"` are pure ASCII.
    unsafe { core::str::from_utf8_unchecked(&buf[..n + 2]) }
}

fn apply_fluid_live_style(
    el: &web_sys::Element,
    state: FluidSliderState,
    stretch: f32,
    thick: f32,
    rect_len: f32,
) {
    if let Some(html) = el.dyn_ref::<web_sys::HtmlElement>() {
        let style = html.style();
        let mut thick_buf = [0u8; 32];
        let _ = style.set_property("--nv-sf-thick", format_px(&mut thick_buf, thick));
        let mut tf_buf = [0u8; 64];
        let tf = format_fluid_track_transform_css(&mut tf_buf, state, stretch, rect_len);
        if tf.is_empty() {
            let _ = style.remove_property("--nv-sf-transform");
        } else {
            let _ = style.set_property("--nv-sf-transform", tf);
        }
    }
}

pub(crate) fn clear_fluid_live_style(el: &web_sys::Element) {
    let _ = el.remove_attribute("data-nv-slider-active");
    let _ = el.remove_attribute("data-nv-slider-dragging");
    if let Some(html) = el.dyn_ref::<web_sys::HtmlElement>() {
        let style = html.style();
        let _ = style.remove_property("--nv-sf-thick");
        let _ = style.remove_property("--nv-sf-transform");
    }
}

fn emit_slider_event(
    sinks: &nativeview_backend_web::WebRootEventSinks,
    chain: &[(NodeId, web_sys::Element)],
    ev_kind: SliderEvent,
    val: f32,
) {
    if let Some(&(id, _)) = sinks.find(chain, |st, n| st.listens::<Slider>(n, ev_kind)) {
        sinks.emit(|q, sid, ts| match ev_kind {
            SliderEvent::Change => q.push_slider_change(sid, id, ts, val),
            SliderEvent::Commit => q.push_slider_commit(sid, id, ts, val),
            SliderEvent::Stretch => q.push_slider_stretch(sid, id, ts, val),
        });
    }
}

pub(crate) fn attach_root_listeners(
    ctx: &mut WebRootEventsCtx<'_>,
    committed_values: &SharedNodeSlotTable<String>,
    fluid_states: &SharedNodeSlotTable<FluidSliderState>,
) {
    let has_active = !committed_values.is_empty() || !fluid_states.is_empty();
    if !has_active {
        ctx.detach();
        return;
    }
    if ctx.is_attached() {
        return;
    }

    // 1. Native `<input type="range">` `input` & `change` events.
    let attach_range_event = |ctx: &mut WebRootEventsCtx<'_>,
                              dom_event: &'static str,
                              ev_kind: SliderEvent| {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = committed_values.clone();
        ctx.on_root(dom_event, false, move |ev| {
            let Some((inp, chain)) =
                nativeview_backend_web::node_element_target::<web_sys::HtmlInputElement>(&ev, &r)
            else {
                return;
            };
            let target_id = chain[0].0;
            if committed.lock().get(target_id).is_none() {
                return;
            }
            let snap_to_committed = |inp: &web_sys::HtmlInputElement| {
                if let Some(expected) = committed.lock().get(target_id).cloned()
                    && inp.value() != expected
                {
                    inp.set_value(&expected);
                }
            };
            if inp.disabled() {
                snap_to_committed(&inp);
                return;
            }
            let parsed = inp.value().parse::<f32>().ok().filter(|v| v.is_finite());
            if let Some(val) = parsed {
                emit_slider_event(&sinks, &chain, ev_kind, val);
            }
            // Snap back if Rust rejected, clamped, or quantized the value differently.
            snap_to_committed(&inp);
        });
    };

    attach_range_event(ctx, "input", SliderEvent::Change);
    attach_range_event(ctx, "change", SliderEvent::Commit);

    // 2. Fluid capsule slider pointer drag + rubber-band stretch.
    let active_drag: Rc<RefCell<Option<ActiveFluidDrag>>> = Rc::new(RefCell::new(None));

    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let fluids = fluid_states.clone();
        let drag = active_drag.clone();
        ctx.on_root("pointerdown", false, move |ev| {
            let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else {
                return;
            };
            if pe.button() != 0 {
                return;
            }
            let Some((el, chain)) =
                nativeview_backend_web::node_element_target::<web_sys::Element>(&ev, &r)
            else {
                return;
            };
            let node = chain[0].0;
            let Some(state) = fluids.lock().get(node).copied() else {
                return;
            };
            if state.disabled || state.max <= state.min {
                return;
            }
            ev.prevent_default();
            if let Some(html) = el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html.focus();
            }
            let _ = el.set_pointer_capture(pe.pointer_id());
            let _ = el.set_attribute("data-nv-slider-active", "true");
            let _ = el.set_attribute("data-nv-slider-dragging", "true");

            let rect = el.get_bounding_client_rect();
            let (val, stretch, thick) = fluid_pointer_sample(
                state,
                f64::from(pe.client_x()),
                f64::from(pe.client_y()),
                rect.left(),
                rect.top(),
                rect.width(),
                rect.height(),
            );
            let primary_len = if state.vertical { rect.height() } else { rect.width() } as f32;
            apply_fluid_live_style(&el, state, stretch, thick, primary_len);

            *drag.borrow_mut() = Some(ActiveFluidDrag {
                node,
                pointer_id: pe.pointer_id(),
                last_value: val,
                last_stretch: stretch,
            });
            emit_slider_event(&sinks, &chain, SliderEvent::Change, val);
            if stretch.abs() > 1e-3 {
                emit_slider_event(&sinks, &chain, SliderEvent::Stretch, stretch);
            }
        });
    }

    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let fluids = fluid_states.clone();
        let drag = active_drag.clone();
        ctx.on_root("pointermove", false, move |ev| {
            let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else {
                return;
            };
            let Some(current) = *drag.borrow() else {
                return;
            };
            if pe.pointer_id() != current.pointer_id {
                return;
            }
            let Some((el, chain)) =
                nativeview_backend_web::node_element_target::<web_sys::Element>(&ev, &r)
            else {
                return;
            };
            if chain[0].0 != current.node {
                return;
            }
            let Some(state) = fluids.lock().get(current.node).copied() else {
                return;
            };
            if state.disabled || state.max <= state.min {
                drag.borrow_mut().take();
                let _ = el.release_pointer_capture(current.pointer_id);
                clear_fluid_live_style(&el);
                emit_slider_event(&sinks, &chain, SliderEvent::Stretch, 0.0);
                return;
            }
            let rect = el.get_bounding_client_rect();
            let (val, stretch, thick) = fluid_pointer_sample(
                state,
                f64::from(pe.client_x()),
                f64::from(pe.client_y()),
                rect.left(),
                rect.top(),
                rect.width(),
                rect.height(),
            );
            let primary_len = if state.vertical { rect.height() } else { rect.width() } as f32;
            apply_fluid_live_style(&el, state, stretch, thick, primary_len);

            let val_changed = (val - current.last_value).abs() > 1e-6;
            let stretch_changed = (stretch - current.last_stretch).abs() > 1e-3
                || (stretch == 0.0 && current.last_stretch != 0.0);
            if let Some(d) = drag.borrow_mut().as_mut() {
                d.last_value = val;
                d.last_stretch = stretch;
            }
            if val_changed {
                emit_slider_event(&sinks, &chain, SliderEvent::Change, val);
            }
            if stretch_changed {
                emit_slider_event(&sinks, &chain, SliderEvent::Stretch, stretch);
            }
        });
    }

    let attach_pointer_end = |ctx: &mut WebRootEventsCtx<'_>, dom_event: &'static str, commit: bool| {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let fluids = fluid_states.clone();
        let drag = active_drag.clone();
        ctx.on_root(dom_event, false, move |ev| {
            let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else {
                return;
            };
            let Some((el, chain)) =
                nativeview_backend_web::node_element_target::<web_sys::Element>(&ev, &r)
            else {
                return;
            };
            let taken = {
                let mut g = drag.borrow_mut();
                match *g {
                    Some(d) if d.pointer_id == pe.pointer_id() && chain[0].0 == d.node => g.take(),
                    _ => None,
                }
            };
            let Some(ended) = taken else {
                return;
            };
            let _ = el.release_pointer_capture(ended.pointer_id);
            clear_fluid_live_style(&el);
            // Always reset stretch to 0.0 on release so flanking icons settle back in sync.
            emit_slider_event(&sinks, &chain, SliderEvent::Stretch, 0.0);
            let can_commit = commit
                && fluids
                    .lock()
                    .get(ended.node)
                    .is_some_and(|st| !st.disabled && st.max > st.min);
            if can_commit {
                emit_slider_event(&sinks, &chain, SliderEvent::Commit, ended.last_value);
            }
        });
    };
    attach_pointer_end(ctx, "pointerup", true);
    attach_pointer_end(ctx, "pointercancel", false);
    attach_pointer_end(ctx, "lostpointercapture", false);

    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let drag = active_drag.clone();
        ctx.on_root("blur", true, move |ev| {
            let Some((el, chain)) =
                nativeview_backend_web::node_element_target::<web_sys::Element>(&ev, &r)
            else {
                return;
            };
            let taken = {
                let mut g = drag.borrow_mut();
                match *g {
                    Some(d) if chain[0].0 == d.node => g.take(),
                    _ => None,
                }
            };
            let Some(ended) = taken else {
                return;
            };
            let _ = el.release_pointer_capture(ended.pointer_id);
            clear_fluid_live_style(&el);
            emit_slider_event(&sinks, &chain, SliderEvent::Stretch, 0.0);
        });
    }

    // 3. Keyboard navigation for both native `<input>` and fluid `<div>` sliders.
    let r_key = ctx.root.clone();
    let sinks_key = ctx.sinks.clone();
    let committed_key = committed_values.clone();
    let fluids_key = fluid_states.clone();
    ctx.on_root("keydown", false, move |ev| {
        let Some(ke) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
            return;
        };
        let key = ke.key();
        if !should_prevent_slider_key(
            &key,
            ke.meta_key(),
            ke.ctrl_key(),
            ke.alt_key(),
            ke.is_composing(),
        ) {
            return;
        }
        if let Some((_, chain)) =
            nativeview_backend_web::node_element_target::<web_sys::HtmlInputElement>(&ev, &r_key)
        {
            if committed_key.lock().get(chain[0].0).is_some()
                && sinks_key
                    .find(&chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::KeyDown))
                    .is_some()
            {
                ev.prevent_default();
            }
            return;
        }
        let Some((_, chain)) =
            nativeview_backend_web::node_element_target::<web_sys::Element>(&ev, &r_key)
        else {
            return;
        };
        let node = chain[0].0;
        let Some(state) = fluids_key.lock().get(node).copied() else {
            return;
        };
        if state.disabled {
            return;
        }
        if sinks_key
            .find(&chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::KeyDown))
            .is_some()
        {
            ev.prevent_default();
            return;
        }
        if let Some(next_val) = fluid_step_for_key(state, &key) {
            ev.prevent_default();
            emit_slider_event(&sinks_key, &chain, SliderEvent::Change, next_val);
            emit_slider_event(&sinks_key, &chain, SliderEvent::Commit, next_val);
        }
    });
}
