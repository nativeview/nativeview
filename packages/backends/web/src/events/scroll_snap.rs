//! Non-bubbling DOM `scroll` and `scrollsnapchange` delegation (`wasm32`), including
//! Safari/Firefox `scrollend` + debounced-`scroll` fallback and programmatic `scrollTo` guards.

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;

/// Subpixel comparison epsilon (`px`) for matching programmatic `scrollTo` echo events and
/// settle positions without falsely suppressing fractional HiDPI user scrolls (e.g. `0.5px`).
const SCROLL_COORD_EPS: f64 = 1e-3;

#[inline]
fn scroll_coords_match(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= SCROLL_COORD_EPS && (a.1 - b.1).abs() <= SCROLL_COORD_EPS
}

/// Tracks expected subpixel `(scroll_left, scroll_top)` coordinates written programmatically via
/// `scrollTo` (`requested_scroll_seq` / `maintainVisibleContentPosition`) so echo `scroll` and
/// `scrollsnapchange` / fallback settle events are suppressed once without dropping user scrolls.
#[derive(Debug, Default)]
pub struct ProgrammaticScrollGuard {
    pending: HashMap<NodeId, (f64, f64)>,
}

impl ProgrammaticScrollGuard {
    /// Records the post-`scrollTo` `(scroll_left, scroll_top)` coordinates for `id`.
    #[inline]
    pub fn record(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) {
        self.pending.insert(id, (scroll_left, scroll_top));
    }

    /// Consumes any pending programmatic entry for `id` and returns `true` iff it matched
    /// `(scroll_left, scroll_top)` within subpixel tolerance.
    #[inline]
    pub fn consume_if_matches(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) -> bool {
        self.pending
            .remove(&id)
            .is_some_and(|expected| scroll_coords_match(expected, (scroll_left, scroll_top)))
    }

    /// Returns `true` when `id` has a pending programmatic `scrollTo` echo guard.
    #[inline]
    pub fn has_pending(&self, id: NodeId) -> bool {
        self.pending.contains_key(&id)
    }

    /// Removes any pending guard entry for `id`.
    #[inline]
    pub fn remove(&mut self, id: NodeId) {
        self.pending.remove(&id);
    }

    /// Clears all pending guard entries.
    #[inline]
    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

/// Pure per-node settle-position tracker for Safari/Firefox `scrollend` / debounced-`scroll`
/// `ScrollEvent::Snap` fallback when native `scrollsnapchange` is absent.
#[derive(Debug, Default)]
pub struct ScrollSnapFallbackTracker {
    last_settled: HashMap<NodeId, (f64, f64)>,
}

impl ScrollSnapFallbackTracker {
    /// Updates `id`'s baseline position after a suppressed programmatic scroll without emitting.
    #[inline]
    pub fn sync_programmatic(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) {
        self.last_settled.insert(id, (scroll_left, scroll_top));
    }

    /// Commits a user scroll settle at `(scroll_left, scroll_top)` and returns `true` iff the
    /// container settled onto a different position than its previous baseline (default `(0.0, 0.0)`).
    #[inline]
    pub fn commit_settle(&mut self, id: NodeId, scroll_left: f64, scroll_top: f64) -> bool {
        let prev = self.last_settled.get(&id).copied().unwrap_or((0.0, 0.0));
        if scroll_coords_match(prev, (scroll_left, scroll_top)) {
            return false;
        }
        self.last_settled.insert(id, (scroll_left, scroll_top));
        true
    }

    /// Clears all tracked settle baselines.
    #[inline]
    pub fn clear(&mut self) {
        self.last_settled.clear();
    }
}

/// Computes a bounded speculative prepare rect `(x, y, width, height)` ahead of a wheel or scroll
/// delta `(delta_x, delta_y)` (positive advances toward larger offset), extending 1–2 viewports
/// along each active axis and clamped to `[0, content]`. Returns `None` for non-finite/degenerate
/// viewports or when the projected rect does not extend past the current viewport.
pub fn compute_scroll_prepare_rect(
    offset_x: f64,
    offset_y: f64,
    viewport_w: f64,
    viewport_h: f64,
    content_w: f64,
    content_h: f64,
    delta_x: f64,
    delta_y: f64,
) -> Option<(f32, f32, f32, f32)> {
    if !viewport_w.is_finite()
        || !viewport_h.is_finite()
        || !(viewport_w > 0.0)
        || !(viewport_h > 0.0)
    {
        return None;
    }
    let cw = if content_w.is_finite() { content_w.max(viewport_w) } else { viewport_w };
    let ch = if content_h.is_finite() { content_h.max(viewport_h) } else { viewport_h };
    let max_x = (cw - viewport_w).max(0.0);
    let max_y = (ch - viewport_h).max(0.0);
    let ox = if offset_x.is_finite() { offset_x.max(0.0).min(max_x) } else { 0.0 };
    let oy = if offset_y.is_finite() { offset_y.max(0.0).min(max_y) } else { 0.0 };
    let dx = if delta_x.is_finite() { delta_x } else { 0.0 };
    let dy = if delta_y.is_finite() { delta_y } else { 0.0 };
    let lx = if dx != 0.0 { (dx.abs() * 3.0).max(viewport_w).min(2.0 * viewport_w) } else { 0.0 };
    let ly = if dy != 0.0 { (dy.abs() * 3.0).max(viewport_h).min(2.0 * viewport_h) } else { 0.0 };
    let rx0 = if dx < 0.0 { (ox - lx).max(0.0) } else { ox };
    let rx1 = if dx > 0.0 { (ox + viewport_w + lx).min(cw) } else { (ox + viewport_w).min(cw) };
    let ry0 = if dy < 0.0 { (oy - ly).max(0.0) } else { oy };
    let ry1 = if dy > 0.0 { (oy + viewport_h + ly).min(ch) } else { (oy + viewport_h).min(ch) };
    let rw = rx1 - rx0;
    let rh = ry1 - ry0;
    if !(rw > 0.0) || !(rh > 0.0) {
        return None;
    }
    let extends = (ox - rx0) > 0.5
        || (rx1 - (ox + viewport_w)) > 0.5
        || (oy - ry0) > 0.5
        || (ry1 - (oy + viewport_h)) > 0.5;
    extends.then_some((rx0 as f32, ry0 as f32, rw as f32, rh as f32))
}

#[cfg(target_arch = "wasm32")]
mod wasm_impl {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::hash::HashMap;
    use nativeview_abi::{NodeId, ScrollEvent};
    use nativeview_tables::tables::Scroll;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};

    use crate::events::{
        collect_ancestors, resolve_scroll_dispatch, resolve_scroll_prepare_dispatch,
        resolve_scroll_snap_dispatch, target_to_element, DomListenerGuard, EventSinks,
    };
    use crate::scroll_dom::read_scroll_xy_f64;

    use super::{compute_scroll_prepare_rect, ProgrammaticScrollGuard, ScrollSnapFallbackTracker};

    const SCROLL_SNAP_DEBOUNCE_MS: i32 = 120;

    /// Feature-detects a DOM event handler property (`onscrollsnapchange` / `onscrollend`) on
    /// `window` or `Element.prototype`.
    fn supports_dom_event_prop(prop: &str) -> bool {
        let key = JsValue::from_str(prop);
        if let Some(win) = web_sys::window()
            && js_sys::Reflect::has(win.as_ref(), &key).unwrap_or(false)
        {
            return true;
        }
        js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("Element"))
            .ok()
            .and_then(|ctor| js_sys::Reflect::get(&ctor, &JsValue::from_str("prototype")).ok())
            .is_some_and(|proto| js_sys::Reflect::has(&proto, &key).unwrap_or(false))
    }

    struct PendingDebounce {
        handle: i32,
        _cb: Closure<dyn FnMut()>,
    }

    /// Active `ScrollEvent::Snap` listener guard owning the DOM listener and cancelling any
    /// pending debounced fallback timers on detach/unmount.
    pub(crate) struct ScrollSnapListenerGuard {
        _listener: DomListenerGuard,
        timers: Rc<RefCell<HashMap<NodeId, PendingDebounce>>>,
    }

    impl Drop for ScrollSnapListenerGuard {
        fn drop(&mut self) {
            let mut timers = self.timers.borrow_mut();
            if let Some(win) = web_sys::window() {
                for (_, pending) in timers.drain() {
                    win.clear_timeout_with_handle(pending.handle);
                }
            } else {
                timers.clear();
            }
        }
    }

    /// Capture-phase `scroll` listener (non-bubbling in the DOM): attributes ONLY to
    /// `chain.first()` via [`resolve_scroll_dispatch`] and suppresses programmatic `scrollTo`
    /// echoes.
    pub(crate) fn attach_scroll_listener(
        root: &web_sys::Element,
        sinks: &EventSinks,
        prog_scroll: &Rc<RefCell<ProgrammaticScrollGuard>>,
    ) -> DomListenerGuard {
        let r = root.clone();
        let sinks = sinks.clone();
        let prog_scroll = Rc::clone(prog_scroll);
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r);
            let Some(id) = resolve_scroll_dispatch(
                &sinks.state.borrow(),
                chain.iter().map(|&(cid, _)| cid),
                ScrollEvent::Scroll,
            ) else {
                return;
            };
            let t = &chain[0].1;
            let (lx, ly) = read_scroll_xy_f64(t);
            if let Ok(mut guard) = prog_scroll.try_borrow_mut()
                && guard.consume_if_matches(id, lx, ly)
            {
                return;
            }
            let (x, y, w, h) = (
                lx as f32,
                ly as f32,
                t.scroll_width() as f32,
                t.scroll_height() as f32,
            );
            sinks.emit(|q, sid, ts| q.push_scroll(nativeview_abi::ScrollEventInput { surface: sid, node: id, timestamp: ts, x, y, content_width: w, content_height: h }));
        });
        DomListenerGuard::attach(root.clone().into(), "scroll", true, cb)
    }

    /// Capture-phase `ScrollEvent::Snap` listener with automatic cross-browser fallback:
    /// 1. Native `scrollsnapchange` when `onscrollsnapchange` is supported (Chromium 129+).
    /// 2. `scrollend` settle tracking when `onscrollend` is supported (Firefox / Safari 26.2+).
    /// 3. Debounced `scroll` timer (120 ms) when neither native event is present (older Safari).
    pub(crate) fn attach_scroll_snap_listener(
        root: &web_sys::Element,
        sinks: &EventSinks,
        prog_snap: &Rc<RefCell<ProgrammaticScrollGuard>>,
    ) -> ScrollSnapListenerGuard {
        let timers: Rc<RefCell<HashMap<NodeId, PendingDebounce>>> =
            Rc::new(RefCell::new(HashMap::default()));
        if supports_dom_event_prop("onscrollsnapchange") {
            let r = root.clone();
            let sinks = sinks.clone();
            let prog_snap = Rc::clone(prog_snap);
            let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
                let Some(el) = target_to_element(ev.target()) else { return };
                let chain = collect_ancestors(&el, &r);
                let Some(id) = resolve_scroll_snap_dispatch(
                    &sinks.state.borrow(),
                    chain.iter().map(|&(cid, _)| cid),
                ) else {
                    return;
                };
                let t = &chain[0].1;
                let (lx, ly) = read_scroll_xy_f64(t);
                if let Ok(mut guard) = prog_snap.try_borrow_mut()
                    && guard.consume_if_matches(id, lx, ly)
                {
                    return;
                }
                let (x, y, w, h) = (
                    lx as f32,
                    ly as f32,
                    t.scroll_width() as f32,
                    t.scroll_height() as f32,
                );
                sinks.emit(|q, sid, ts| q.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: sid, node: id, timestamp: ts, x, y, content_width: w, content_height: h }));
            });
            let listener =
                DomListenerGuard::attach(root.clone().into(), "scrollsnapchange", true, cb);
            return ScrollSnapListenerGuard {
                _listener: listener,
                timers,
            };
        }

        let fallback = Rc::new(RefCell::new(ScrollSnapFallbackTracker::default()));
        if supports_dom_event_prop("onscrollend") {
            let r = root.clone();
            let sinks = sinks.clone();
            let prog_snap = Rc::clone(prog_snap);
            let fallback = Rc::clone(&fallback);
            let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
                let Some(el) = target_to_element(ev.target()) else { return };
                let chain = collect_ancestors(&el, &r);
                let Some(id) = resolve_scroll_snap_dispatch(
                    &sinks.state.borrow(),
                    chain.iter().map(|&(cid, _)| cid),
                ) else {
                    return;
                };
                let t = &chain[0].1;
                let (lx, ly) = read_scroll_xy_f64(t);
                if let Ok(mut guard) = prog_snap.try_borrow_mut()
                    && guard.consume_if_matches(id, lx, ly)
                {
                    fallback.borrow_mut().sync_programmatic(id, lx, ly);
                    return;
                }
                if !fallback.borrow_mut().commit_settle(id, lx, ly) {
                    return;
                }
                let (x, y, w, h) = (
                    lx as f32,
                    ly as f32,
                    t.scroll_width() as f32,
                    t.scroll_height() as f32,
                );
                sinks.emit(|q, sid, ts| q.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: sid, node: id, timestamp: ts, x, y, content_width: w, content_height: h }));
            });
            let listener = DomListenerGuard::attach(root.clone().into(), "scrollend", true, cb);
            return ScrollSnapListenerGuard {
                _listener: listener,
                timers,
            };
        }

        // Fallback when neither `onscrollsnapchange` nor `onscrollend` exists (older Safari):
        // debounce `scroll` per snap-listening container and emit once position settles.
        let r = root.clone();
        let sinks = sinks.clone();
        let prog_snap = Rc::clone(prog_snap);
        let timers_for_cb = Rc::clone(&timers);
        let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r);
            let Some(id) = resolve_scroll_snap_dispatch(
                &sinks.state.borrow(),
                chain.iter().map(|&(cid, _)| cid),
            ) else {
                return;
            };
            let t = chain[0].1.clone();
            let (lx, ly) = read_scroll_xy_f64(&t);
            if let Some(win) = web_sys::window()
                && let Some(prev) = timers_for_cb.borrow_mut().remove(&id)
            {
                win.clear_timeout_with_handle(prev.handle);
            }
            if let Ok(mut guard) = prog_snap.try_borrow_mut()
                && guard.consume_if_matches(id, lx, ly)
            {
                fallback.borrow_mut().sync_programmatic(id, lx, ly);
                return;
            }
            let Some(win) = web_sys::window() else { return };
            let sinks_t = sinks.clone();
            let prog_t = Rc::clone(&prog_snap);
            let fallback_t = Rc::clone(&fallback);
            let timers_t = Rc::clone(&timers_for_cb);
            let timer_cb = Closure::<dyn FnMut()>::new(move || {
                let _ = timers_t.borrow_mut().remove(&id);
                if !t.is_connected()
                    || !sinks_t.state.borrow().listens::<Scroll>(id, ScrollEvent::Snap)
                {
                    return;
                }
                let (sx, sy) = read_scroll_xy_f64(&t);
                if let Ok(mut guard) = prog_t.try_borrow_mut()
                    && guard.consume_if_matches(id, sx, sy)
                {
                    fallback_t.borrow_mut().sync_programmatic(id, sx, sy);
                    return;
                }
                if !fallback_t.borrow_mut().commit_settle(id, sx, sy) {
                    return;
                }
                let (x, y, w, h) = (
                    sx as f32,
                    sy as f32,
                    t.scroll_width() as f32,
                    t.scroll_height() as f32,
                );
                sinks_t.emit(|q, sid, ts| q.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: sid, node: id, timestamp: ts, x, y, content_width: w, content_height: h }));
            });
            if let Ok(handle) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                timer_cb.as_ref().unchecked_ref(),
                SCROLL_SNAP_DEBOUNCE_MS,
            ) {
                timers_for_cb.borrow_mut().insert(
                    id,
                    PendingDebounce {
                        handle,
                        _cb: timer_cb,
                    },
                );
            }
        });
        let listener = DomListenerGuard::attach(root.clone().into(), "scroll", true, cb);
        ScrollSnapListenerGuard {
            _listener: listener,
            timers,
        }
    }

    /// Passive `wheel` + capture-phase passive `scroll` lookahead listeners for
    /// `ScrollEvent::Prepare`, gated on `want_scroll_prepare_listener()` without altering native
    /// `overflow: auto` scrolling.
    pub(crate) fn attach_scroll_prepare_listener(
        root: &web_sys::Element,
        sinks: &EventSinks,
    ) -> [DomListenerGuard; 2] {
        let r_wheel = root.clone();
        let sinks_wheel = sinks.clone();
        let wheel_cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(we) = ev.dyn_ref::<web_sys::WheelEvent>() else { return };
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r_wheel);
            if chain.is_empty() {
                return;
            }
            let (raw_dx, raw_dy, mode) = (we.delta_x(), we.delta_y(), we.delta_mode());
            if raw_dx == 0.0 && raw_dy == 0.0 {
                return;
            }
            let hit = {
                let st = sinks_wheel.state.borrow();
                let mut found = None;
                for i in 0..chain.len() {
                    let Some(id) = resolve_scroll_prepare_dispatch(
                        &st,
                        chain[i..].iter().map(|&(cid, _)| cid),
                    ) else {
                        continue;
                    };
                    let t = &chain[i].1;
                    let (vw, vh) = (t.client_width() as f64, t.client_height() as f64);
                    let (cw, ch) = (t.scroll_width() as f64, t.scroll_height() as f64);
                    let (dx, dy) = match mode {
                        1 => (raw_dx * 16.0, raw_dy * 16.0),
                        2 => (raw_dx * vw, raw_dy * vh),
                        _ => (raw_dx, raw_dy),
                    };
                    let (ox, oy) = read_scroll_xy_f64(t);
                    if let Some(rect) =
                        compute_scroll_prepare_rect(ox, oy, vw, vh, cw, ch, dx, dy)
                    {
                        found = Some((id, rect));
                        break;
                    }
                }
                found
            };
            if let Some((id, (x, y, width, height))) = hit {
                sinks_wheel.emit(|q, sid, ts| {
                    q.push_scroll_prepare(nativeview_abi::ScrollPrepareEventInput {
                        surface: sid,
                        node: id,
                        timestamp: ts,
                        x,
                        y,
                        width,
                        height,
                    });
                });
            }
        });
        let wheel_guard =
            DomListenerGuard::attach_with(root.clone().into(), "wheel", false, true, wheel_cb);

        let r_scroll = root.clone();
        let sinks_scroll = sinks.clone();
        let last_offsets: Rc<RefCell<HashMap<NodeId, (f64, f64)>>> =
            Rc::new(RefCell::new(HashMap::default()));
        let scroll_cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r_scroll);
            let Some(id) = resolve_scroll_prepare_dispatch(
                &sinks_scroll.state.borrow(),
                chain.iter().map(|&(cid, _)| cid),
            ) else {
                return;
            };
            let t = &chain[0].1;
            let (ox, oy) = read_scroll_xy_f64(t);
            let (dx, dy) = {
                let mut map = last_offsets.borrow_mut();
                let prev = map.insert(id, (ox, oy)).unwrap_or((0.0, 0.0));
                (ox - prev.0, oy - prev.1)
            };
            if let Some((x, y, width, height)) = compute_scroll_prepare_rect(
                ox,
                oy,
                t.client_width() as f64,
                t.client_height() as f64,
                t.scroll_width() as f64,
                t.scroll_height() as f64,
                dx,
                dy,
            ) {
                sinks_scroll.emit(|q, sid, ts| {
                    q.push_scroll_prepare(nativeview_abi::ScrollPrepareEventInput {
                        surface: sid,
                        node: id,
                        timestamp: ts,
                        x,
                        y,
                        width,
                        height,
                    });
                });
            }
        });
        let scroll_guard =
            DomListenerGuard::attach_with(root.clone().into(), "scroll", true, true, scroll_cb);
        [wheel_guard, scroll_guard]
    }

    /// Blurs the active text input (`<input>`, `<textarea>`, or `contentEditable`) when a touch
    /// or pointer scroll begins on a scroll container with `keyboard_dismiss_mode != None`.
    pub(crate) fn attach_keyboard_dismiss_scroll(
        root: &web_sys::Element,
        sinks: &EventSinks,
        prog_scroll: &Rc<RefCell<ProgrammaticScrollGuard>>,
    ) -> [DomListenerGuard; 2] {
        fn blur_active_text_input(root: &web_sys::Element) {
            let Some(active) = crate::root_active_element(root) else { return };
            let tag = active.tag_name();
            let is_text = tag.eq_ignore_ascii_case("INPUT")
                || tag.eq_ignore_ascii_case("TEXTAREA")
                || active.dyn_ref::<web_sys::HtmlElement>().is_some_and(|h| h.is_content_editable());
            if is_text && let Some(html) = active.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html.blur();
            }
        }
        let r_touch = root.clone();
        let state_touch = Rc::clone(&sinks.state);
        let touch_cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r_touch);
            let st = state_touch.borrow();
            if chain.iter().any(|&(id, _)| !st.is_disabled(id) && st.has_keyboard_dismiss_on_drag(id)) {
                drop(st);
                blur_active_text_input(&r_touch);
            }
        });
        let r_scroll = root.clone();
        let state_scroll = Rc::clone(&sinks.state);
        let prog_scroll = Rc::clone(prog_scroll);
        let scroll_cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let Some(el) = target_to_element(ev.target()) else { return };
            let chain = collect_ancestors(&el, &r_scroll);
            let Some(&(id, _)) = chain.first() else { return };
            if prog_scroll.try_borrow().is_ok_and(|g| g.has_pending(id)) {
                return;
            }
            let should_blur = {
                let st = state_scroll.borrow();
                !st.is_disabled(id) && st.has_keyboard_dismiss_on_drag(id)
            };
            if should_blur {
                blur_active_text_input(&r_scroll);
            }
        });
        [
            DomListenerGuard::attach_with(root.clone().into(), "touchmove", true, true, touch_cb),
            DomListenerGuard::attach_with(root.clone().into(), "scroll", true, true, scroll_cb),
        ]
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm_impl::{
    attach_keyboard_dismiss_scroll, attach_scroll_listener, attach_scroll_prepare_listener,
    attach_scroll_snap_listener, ScrollSnapListenerGuard,
};
