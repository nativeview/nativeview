//! Browser `env(safe-area-inset-*)` probe pushing canonical `NV_EVENT_WINDOW_SAFE_AREA_INSETS`
//! payloads into [`WebAppSession`] on mount, resize, and orientation change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    NvHostEventBatchBuilder, NV_EVENT_WINDOW_SAFE_AREA_INSETS, SERVICE_WINDOW,
};
use nativeview_interop::SafeAreaInsets;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::session::WebAppSession;

/// Parses a CSS pixel value string (e.g. `"59px"`, `"0px"`) into a finite non-negative `f32`.
#[inline]
pub(crate) fn parse_css_px(raw: &str) -> f32 {
    let trimmed = raw.trim();
    let num = trimmed.strip_suffix("px").unwrap_or(trimmed).trim();
    match num.parse::<f32>() {
        Ok(v) if v.is_finite() && v > 0.0 => v,
        _ => 0.0,
    }
}

/// Encodes [`SafeAreaInsets`] into a canonical `NVHB` v1 `NV_EVENT_WINDOW_SAFE_AREA_INSETS` batch.
fn encode_safe_area_batch(insets: SafeAreaInsets) -> Vec<u8> {
    let s = insets.sanitized();
    let mut payload = [0u8; 16];
    payload[0..4].copy_from_slice(&s.top.to_le_bytes());
    payload[4..8].copy_from_slice(&s.right.to_le_bytes());
    payload[8..12].copy_from_slice(&s.bottom.to_le_bytes());
    payload[12..16].copy_from_slice(&s.left.to_le_bytes());
    let mut builder = NvHostEventBatchBuilder::with_capacity(64);
    let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &payload);
    builder.into_bytes()
}

fn measure_probe(window: &web_sys::Window, probe: &web_sys::Element) -> SafeAreaInsets {
    let Ok(Some(style)) = window.get_computed_style(probe) else {
        return SafeAreaInsets::ZERO;
    };
    let read = |prop: &str| -> f32 {
        style
            .get_property_value(prop)
            .map(|s| parse_css_px(&s))
            .unwrap_or(0.0)
    };
    SafeAreaInsets::new(
        read("padding-top"),
        read("padding-right"),
        read("padding-bottom"),
        read("padding-left"),
    )
    .sanitized()
}

/// Owns a zero-size hidden DOM probe measuring CSS `env(safe-area-inset-{top,right,bottom,left})`
/// and forwarding deduplicated changes to `session` on mount, `resize`, and `orientationchange`.
pub(crate) struct SafeAreaInsetGuard {
    probe: web_sys::Element,
    on_resize: Option<Closure<dyn FnMut(web_sys::Event)>>,
    on_orientation: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

impl SafeAreaInsetGuard {
    pub(crate) fn install(
        window: &web_sys::Window,
        session: &Rc<RefCell<WebAppSession>>,
        suspended: Rc<Cell<bool>>,
    ) -> Option<Self> {
        let doc = window.document()?;
        let probe = doc.create_element("div").ok()?;
        let _ = probe.set_attribute("aria-hidden", "true");
        let _ = probe.set_attribute("data-nv-safe-area-probe", "1");
        let _ = probe.set_attribute(
            "style",
            "position:fixed;inset:0;width:0;height:0;visibility:hidden;pointer-events:none;\
             padding-top:env(safe-area-inset-top,0px);padding-right:env(safe-area-inset-right,0px);\
             padding-bottom:env(safe-area-inset-bottom,0px);padding-left:env(safe-area-inset-left,0px);",
        );
        let host: web_sys::Node = doc
            .body()
            .map(JsCast::unchecked_into)
            .or_else(|| doc.document_element().map(JsCast::unchecked_into))?;
        host.append_child(&probe).ok()?;

        let last = Rc::new(Cell::new(SafeAreaInsets::ZERO));
        let initial = measure_probe(window, &probe);
        if !initial.is_zero()
            && let Ok(mut guard) = session.try_borrow_mut()
        {
            last.set(initial);
            let batch = encode_safe_area_batch(initial);
            let _ = guard.dispatch_host_events(&batch);
        }

        let make_cb = |probe_el: web_sys::Element,
                       last_cell: Rc<Cell<SafeAreaInsets>>,
                       weak_sess: std::rc::Weak<RefCell<WebAppSession>>,
                       susp: Rc<Cell<bool>>| {
            Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
                if susp.get() {
                    return;
                }
                let Some(win) = web_sys::window() else {
                    return;
                };
                let next = measure_probe(&win, &probe_el);
                if next == last_cell.get() {
                    return;
                }
                if let Some(sess) = weak_sess.upgrade()
                    && let Ok(mut guard) = sess.try_borrow_mut()
                {
                    last_cell.set(next);
                    let batch = encode_safe_area_batch(next);
                    let _ = guard.dispatch_host_events(&batch);
                }
            })
        };

        let cb_resize = make_cb(
            probe.clone(),
            Rc::clone(&last),
            Rc::downgrade(session),
            Rc::clone(&suspended),
        );
        let on_resize = window
            .add_event_listener_with_callback("resize", cb_resize.as_ref().unchecked_ref())
            .is_ok()
            .then_some(cb_resize);

        let cb_orient = make_cb(probe.clone(), last, Rc::downgrade(session), suspended);
        let on_orientation = window
            .add_event_listener_with_callback(
                "orientationchange",
                cb_orient.as_ref().unchecked_ref(),
            )
            .is_ok()
            .then_some(cb_orient);

        Some(Self {
            probe,
            on_resize,
            on_orientation,
        })
    }
}

impl Drop for SafeAreaInsetGuard {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            if let Some(cb) = self.on_resize.take() {
                let _ = window
                    .remove_event_listener_with_callback("resize", cb.as_ref().unchecked_ref());
            }
            if let Some(cb) = self.on_orientation.take() {
                let _ = window.remove_event_listener_with_callback(
                    "orientationchange",
                    cb.as_ref().unchecked_ref(),
                );
            }
        }
        self.probe.remove();
    }
}
