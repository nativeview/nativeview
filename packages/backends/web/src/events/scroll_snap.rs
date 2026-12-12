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
        collect_ancestors, resolve_scroll_dispatch, resolve_scroll_snap_dispatch,
        target_to_element, DomListenerGuard, EventSinks,
    };
    use crate::scroll_dom::read_scroll_xy_f64;

    use super::{ProgrammaticScrollGuard, ScrollSnapFallbackTracker};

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
}

#[cfg(target_arch = "wasm32")]
pub(crate) use wasm_impl::{
    attach_scroll_listener, attach_scroll_snap_listener, ScrollSnapListenerGuard,
};
