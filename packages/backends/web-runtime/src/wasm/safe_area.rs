//! Browser `env(safe-area-inset-*)` probe pushing canonical `NV_EVENT_WINDOW_SAFE_AREA_INSETS`
//! payloads into [`WebAppSession`](crate::session::WebAppSession) on mount, resize, and
//! orientation change.

#[cfg(target_arch = "wasm32")]
use std::cell::{Cell, RefCell};
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
use nativeview_abi::FrameId;
use nativeview_abi::{
    NvHostEventBatchBuilder, NV_EVENT_WINDOW_SAFE_AREA_INSETS, SERVICE_WINDOW,
};
use nativeview_interop::SafeAreaInsets;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::closure::Closure;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

#[cfg(target_arch = "wasm32")]
use crate::session::WebAppSession;
#[cfg(target_arch = "wasm32")]
use crate::wasm_wake::AsyncWakeHandle;

/// Parses a CSS pixel value string (e.g. `"59px"`, `"0px"`) into a finite non-negative `f32`.
#[inline]
pub(crate) fn parse_css_px(raw: &str) -> f32 {
    let trimmed = raw.trim();
    let num = trimmed.strip_suffix("px").unwrap_or(trimmed).trim();
    match nativeview_abi::num::parse_f32(num) {
        Some(v) if v.is_finite() && v > 0.0 => v,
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

#[cfg(target_arch = "wasm32")]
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

#[cfg(target_arch = "wasm32")]
fn deliver_safe_area(session: &mut WebAppSession, insets: SafeAreaInsets) {
    let batch = encode_safe_area_batch(insets);
    if session.frame_id() == FrameId::ZERO {
        let _ = session.seed_host_events(&batch);
    } else {
        let _ = session.dispatch_host_events(&batch);
    }
}

/// Cloneable handle for on-demand re-probing (e.g. when resuming a suspended surface) without
/// holding any borrow on `ACTIVE_SHELLS`.
#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
pub(crate) struct SafeAreaProbeHandle {
    window: web_sys::Window,
    probe: web_sys::Element,
    last: Rc<Cell<SafeAreaInsets>>,
    active: Rc<Cell<bool>>,
    pending_reprobe: Rc<Cell<bool>>,
}

#[cfg(target_arch = "wasm32")]
impl SafeAreaProbeHandle {
    /// Re-measures the live CSS safe-area probe and dispatches an update if insets changed.
    pub(crate) fn reprobe(&self, session: &mut WebAppSession) {
        self.pending_reprobe.set(false);
        if !self.active.get() {
            return;
        }
        let next = measure_probe(&self.window, &self.probe);
        if next == self.last.get() {
            return;
        }
        self.last.set(next);
        deliver_safe_area(session, next);
    }

    /// Defers a re-probe to the next microtask pump when `session` is currently borrowed.
    #[inline]
    pub(crate) fn mark_pending_reprobe(&self) {
        if self.active.get() {
            self.pending_reprobe.set(true);
        }
    }

    /// Runs a deferred re-probe if one was queued by [`Self::mark_pending_reprobe`].
    #[inline]
    pub(crate) fn flush_pending_reprobe(&self, session: &mut WebAppSession) {
        if self.pending_reprobe.get() {
            self.reprobe(session);
        }
    }
}

/// Owns a zero-size hidden DOM probe measuring CSS `env(safe-area-inset-{top,right,bottom,left})`
/// and forwarding deduplicated changes to `session` on mount, `resize`, and `orientationchange`.
#[cfg(target_arch = "wasm32")]
pub(crate) struct SafeAreaInsetGuard {
    window: web_sys::Window,
    probe: web_sys::Element,
    last: Rc<Cell<SafeAreaInsets>>,
    active: Rc<Cell<bool>>,
    pending_reprobe: Rc<Cell<bool>>,
    on_resize: Option<Closure<dyn FnMut(web_sys::Event)>>,
    on_orientation: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

#[cfg(target_arch = "wasm32")]
impl SafeAreaInsetGuard {
    #[inline]
    pub(crate) fn handle(&self) -> SafeAreaProbeHandle {
        SafeAreaProbeHandle {
            window: self.window.clone(),
            probe: self.probe.clone(),
            last: Rc::clone(&self.last),
            active: Rc::clone(&self.active),
            pending_reprobe: Rc::clone(&self.pending_reprobe),
        }
    }

    pub(crate) fn install(
        window: &web_sys::Window,
        session: &Rc<RefCell<WebAppSession>>,
        suspended: Rc<Cell<bool>>,
        async_wake: AsyncWakeHandle,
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
        let active = Rc::new(Cell::new(true));
        let pending_reprobe = Rc::new(Cell::new(false));
        let initial = measure_probe(window, &probe);
        if !initial.is_zero() {
            match session.try_borrow_mut() {
                Ok(mut guard) => {
                    last.set(initial);
                    deliver_safe_area(&mut guard, initial);
                }
                Err(_) => {
                    pending_reprobe.set(true);
                    async_wake.wake();
                }
            }
        }

        let make_cb = |win: web_sys::Window,
                       probe_el: web_sys::Element,
                       last_cell: Rc<Cell<SafeAreaInsets>>,
                       weak_sess: std::rc::Weak<RefCell<WebAppSession>>,
                       susp: Rc<Cell<bool>>,
                       act: Rc<Cell<bool>>,
                       pending: Rc<Cell<bool>>,
                       wake: AsyncWakeHandle| {
            Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
                if !act.get() || susp.get() {
                    return;
                }
                let next = measure_probe(&win, &probe_el);
                if next == last_cell.get() {
                    return;
                }
                if let Some(sess) = weak_sess.upgrade() {
                    match sess.try_borrow_mut() {
                        Ok(mut guard) => {
                            pending.set(false);
                            last_cell.set(next);
                            deliver_safe_area(&mut guard, next);
                        }
                        Err(_) => {
                            if act.get() {
                                pending.set(true);
                                wake.wake();
                            }
                        }
                    }
                }
            })
        };

        let cb_resize = make_cb(
            window.clone(),
            probe.clone(),
            Rc::clone(&last),
            Rc::downgrade(session),
            Rc::clone(&suspended),
            Rc::clone(&active),
            Rc::clone(&pending_reprobe),
            async_wake.clone(),
        );
        let on_resize = window
            .add_event_listener_with_callback("resize", cb_resize.as_ref().unchecked_ref())
            .is_ok()
            .then_some(cb_resize);

        let cb_orient = make_cb(
            window.clone(),
            probe.clone(),
            Rc::clone(&last),
            Rc::downgrade(session),
            suspended,
            Rc::clone(&active),
            Rc::clone(&pending_reprobe),
            async_wake,
        );
        let on_orientation = window
            .add_event_listener_with_callback(
                "orientationchange",
                cb_orient.as_ref().unchecked_ref(),
            )
            .is_ok()
            .then_some(cb_orient);

        Some(Self {
            window: window.clone(),
            probe,
            last,
            active,
            pending_reprobe,
            on_resize,
            on_orientation,
        })
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for SafeAreaInsetGuard {
    fn drop(&mut self) {
        self.active.set(false);
        self.pending_reprobe.set(false);
        if let Some(cb) = self.on_resize.take() {
            let _ = self
                .window
                .remove_event_listener_with_callback("resize", cb.as_ref().unchecked_ref());
        }
        if let Some(cb) = self.on_orientation.take() {
            let _ = self.window.remove_event_listener_with_callback(
                "orientationchange",
                cb.as_ref().unchecked_ref(),
            );
        }
        self.probe.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_css_px_handles_valid_edge_and_malformed_values() {
        assert_eq!(parse_css_px("59px"), 59.0);
        assert_eq!(parse_css_px("12.5px"), 12.5);
        assert_eq!(parse_css_px("  24.25 px "), 24.25);
        assert_eq!(parse_css_px("0").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("0px").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("-0px").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("-4px").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("NaN").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("inf").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("-inf").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("infinity").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("infpx").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("   ").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("auto").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("1rem").to_bits(), 0.0f32.to_bits());
        assert_eq!(parse_css_px("10%").to_bits(), 0.0f32.to_bits());
    }

    #[test]
    fn encode_safe_area_batch_emits_sanitized_canonical_nvhb() {
        use nativeview_abi::{HostServiceId, NvHostEventBatchRef, NvHostEventKind};

        let bytes = encode_safe_area_batch(SafeAreaInsets::new(59.0, -4.0, 34.0, f32::NAN));
        let reader = NvHostEventBatchRef::parse(&bytes).expect("valid NVHB batch");
        let items: Vec<_> = reader.iter().collect();
        assert_eq!(items.len(), 1);
        let item = items[0];
        assert_eq!(item.kind, NvHostEventKind::Push);
        assert_eq!(item.service_id, HostServiceId(SERVICE_WINDOW));
        assert_eq!(
            item.method_or_event_or_channel,
            NV_EVENT_WINDOW_SAFE_AREA_INSETS
        );
        assert_eq!(item.payload.len(), 16);
        let read_f32 = |off: usize| f32::from_le_bytes(item.payload[off..off + 4].try_into().unwrap());
        assert_eq!(read_f32(0), 59.0);
        assert_eq!(read_f32(4), 0.0);
        assert_eq!(read_f32(8), 34.0);
        assert_eq!(read_f32(12), 0.0);
    }
}
