//! `wasm32` window-environment source: browser listeners, sampling, and delivery into
//! [`WebAppSession`].

use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};
use nativeview_abi::{document_head::viewport_content_with, keyboard::{KeyboardInsets, KeyboardMode}, DisplayCutout, FrameId, NvLayoutRect};
use nativeview_backend_web::{web_caps, DomListenerGuard, WebCap, WebCaps};
use nativeview_interop::{traits::PointerKind, SafeAreaInsets};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use super::keyboard::{document_policy, event_sources, keyboard_tier, BrowserKeyboardTier, EnvEventSource, KeyboardTracker, ViewportSample};
use super::reveal::reveal_focused_field;
use super::safari_probe::{computed_height, install_probes, screen_orientation, BrowserAlignmentProbe, ViewportProbes};
use super::{color_scheme_from_dark_match, encode_env_changes, landscape_cutout_edge, parse_css_px, resolve_browser_display_corners, EnvSignals, WindowEnv};
use crate::{session::WebAppSession, wasm_wake::AsyncWakeHandle};

const REDUCED_MOTION_MEDIA_QUERY: &str = "(prefers-reduced-motion: reduce)";
const MEDIA_QUERIES: [(&str, EnvSignals); 4] = [
    ("(prefers-color-scheme: dark)", EnvSignals::COLOR_SCHEME), ("(pointer: coarse)", EnvSignals::POINTER),
    (REDUCED_MOTION_MEDIA_QUERY, EnvSignals::REDUCED_MOTION), ("(prefers-contrast: more), (forced-colors: active)", EnvSignals::HIGH_CONTRAST),
];

pub(crate) struct EnvState {
    window: web_sys::Window, caps: WebCaps, browser_probe: BrowserAlignmentProbe, probes: Option<ViewportProbes>,
    visual_viewport: Option<web_sys::VisualViewport>, virtual_keyboard: Option<web_sys::EventTarget>,
    queries: [Option<web_sys::MediaQueryList>; 4], keyboard: RefCell<KeyboardTracker>,
    last: Cell<WindowEnv>, pending: Cell<EnvSignals>, deferred: Cell<EnvSignals>, active: Cell<bool>,
    retry_scheduled: Cell<bool>,
}

#[derive(Clone, Copy)] struct KeyboardFollowUp { layout_height: f32, undo_pan: bool }

impl EnvState {
    fn apply_keyboard_mode(&self, mode: KeyboardMode) {
        let tier = keyboard_tier(self.caps, mode);
        let policy = document_policy(self.caps, tier, mode);
        if let (Some(vk), Some(overlays)) = (self.virtual_keyboard.as_ref(), policy.overlays_content) {
            let _ = js_sys::Reflect::set(vk, &JsValue::from_str("overlaysContent"), &JsValue::from_bool(overlays));
        }
        if let Some(meta) = self.window.document().and_then(|d| d.query_selector("meta[name=viewport]").ok().flatten()) {
            let current = meta.get_attribute("content").unwrap_or_default();
            let mut next = current.clone();
            if let Some(w) = policy.interactive_widget { next = viewport_content_with(&next, "interactive-widget", Some(w.value())); }
            if policy.suppress_focus_zoom { next = viewport_content_with(&next, "maximum-scale", Some("1")); }
            if next != current { let _ = meta.set_attribute("content", &next); }
        }
        self.keyboard.borrow_mut().set_tier(tier);
    }

    fn keyboard_rect(&self) -> NvLayoutRect {
        let Some(r) = self.virtual_keyboard.as_ref().and_then(|vk| js_sys::Reflect::get(vk, &JsValue::from_str("boundingRect")).ok()).filter(JsValue::is_object) else { return NvLayoutRect::default() };
        let n = |k: &str| js_sys::Reflect::get(&r, &JsValue::from_str(k)).ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        NvLayoutRect { x: n("x"), y: n("y"), width: n("width"), height: n("height") }
    }

    fn measure_safe_area(&self) -> SafeAreaInsets {
        let Some(p) = self.probes.as_ref() else { return SafeAreaInsets::ZERO };
        let Ok(Some(s)) = self.window.get_computed_style(&p.safe_area) else { return SafeAreaInsets::ZERO };
        let r = |k: &str| s.get_property_value(k).map_or(0.0, |v| parse_css_px(&v));
        SafeAreaInsets::new(r("padding-top"), r("padding-right"), r("padding-bottom"), r("padding-left")).sanitized()
    }

    fn viewport_sample(&self) -> ViewportSample {
        let px = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let layout_width = px(self.window.inner_width());
        let layout_height = self.probes.as_ref().map(|p| computed_height(&self.window, &p.safe_area)).filter(|h| *h > 0.0).unwrap_or_else(|| px(self.window.inner_height()));
        let (visual_height, visual_offset_top, visual_scale) = self.visual_viewport.as_ref().map_or((layout_height, 0.0, 1.0), |v| (v.height() as f32, v.offset_top() as f32, v.scale() as f32));
        let doc = self.window.document();
        let page_scrolls = doc.as_ref().and_then(web_sys::Document::document_element).is_some_and(|r| r.scroll_height() as f32 > layout_height + 1.0);
        let keyboard_rect = match self.keyboard.borrow().tier() { BrowserKeyboardTier::VirtualKeyboard => self.keyboard_rect(), BrowserKeyboardTier::VisualViewport => NvLayoutRect::default() };
        ViewportSample {
            layout_width, layout_height, visual_height, visual_offset_top, visual_scale,
            editable_focus: doc.and_then(|d| d.active_element()).is_some_and(|el| accepts_text(&el)), page_scrolls,
            screen_extent: self.window.screen().ok().map_or(0.0, |s| s.width().unwrap_or(0).max(s.height().unwrap_or(0)) as f32), keyboard_rect,
        }
    }

    fn sample(&self, signals: EnvSignals) -> (WindowEnv, Option<KeyboardFollowUp>) {
        let (mut next, mut follow_up) = (self.last.get(), None);
        let (refresh_sa, refresh_kb) = (signals.contains(EnvSignals::SAFE_AREA), signals.contains(EnvSignals::KEYBOARD));
        if refresh_sa { next.safe_area = self.measure_safe_area(); }
        if refresh_sa || refresh_kb {
            let vw = self.window.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let vh = self.window.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            if refresh_sa {
                next.display_cutout = DisplayCutout::from_iphone_safe_area(vw, vh, next.safe_area.top, next.safe_area.right, next.safe_area.left, landscape_cutout_edge(screen_orientation(&self.window).and_then(|o| o.angle().ok())));
            }
            let notch = next.safe_area.top.max(next.safe_area.left.max(next.safe_area.right));
            let (al, sw, sh, dpr) = self.browser_probe.sample(&self.window, self.probes.as_ref(), self.visual_viewport.as_ref(), vw, vh, notch);
            next.browser_alignment = al;
            next.display_corners = resolve_browser_display_corners(al, if sw > 0.0 { sw } else { vw }, if sh > 0.0 { sh } else { vh }, dpr, next.safe_area, self.browser_probe.is_standalone_fullscreen());
        }
        if refresh_kb {
            let sample = self.viewport_sample();
            let reading = self.keyboard.borrow_mut().read(sample);
            next.keyboard = reading.insets;
            follow_up = Some(KeyboardFollowUp { layout_height: sample.layout_height, undo_pan: reading.undo_pan });
        }
        if signals.contains(EnvSignals::COLOR_SCHEME) && let Some(q) = self.queries[0].as_ref() { next.color_scheme = Some(color_scheme_from_dark_match(q.matches())); }
        if signals.contains(EnvSignals::POINTER) && let Some(q) = self.queries[1].as_ref() { next.pointer_kind = Some(if q.matches() { PointerKind::Coarse } else { PointerKind::Fine }); }
        next.printing = signals.printing(next.printing);
        if signals.contains(EnvSignals::REDUCED_MOTION) && let Some(q) = self.queries[2].as_ref() { next.reduced_motion = q.matches(); }
        if signals.contains(EnvSignals::HIGH_CONTRAST) && let Some(q) = self.queries[3].as_ref() { next.high_contrast = q.matches(); }
        (next, follow_up)
    }

    fn sync_with(&self, signals: EnvSignals, handler: &mut dyn EnvSyncHandler) {
        self.pending.set(self.pending.get().without(signals));
        if !self.active.get() { return; }
        let signals = signals.without(self.deferred.get());
        if signals.is_empty() { return; }
        let prev = self.last.get();
        let (next, follow_up) = self.sample(signals);
        if let Some(f) = follow_up && f.undo_pan { self.window.scroll_to_with_x_and_y(0.0, 0.0); }
        let media_signals = [EnvSignals::COLOR_SCHEME, EnvSignals::POINTER, EnvSignals::REDUCED_MOTION, EnvSignals::HIGH_CONTRAST, EnvSignals::PRINT_BEGIN, EnvSignals::PRINT_END].into_iter().any(|s| signals.contains(s));
        let changed = next != prev;
        if changed || media_signals {
            handler.refresh_media(!changed);
        }
        if changed {
            self.last.set(next);
            handler.deliver_env(&prev, &next);
        }
        if let Some(f) = follow_up { reveal_focused_field(&self.window, f.layout_height, next.keyboard); }
    }

    fn sync(&self, session: &mut WebAppSession, signals: EnvSignals) {
        let mut handler = AppSessionSyncHandler { window: &self.window, session };
        self.sync_with(signals, &mut handler);
    }

    fn sync_or_defer_target(self: &Rc<Self>, target: &Rc<dyn WindowEnvTarget>, signals: EnvSignals) {
        if !self.active.get() || target.is_suspended() { return; }
        let synced = target.try_sync(&mut |handler| {
            self.sync_with(signals, handler);
        });
        if !synced {
            self.pending.set(self.pending.get().union(signals));
            target.schedule_retry(self, target);
        }
    }

    #[cfg(feature = "dev")]
    fn flush_pending_target(self: &Rc<Self>, target: &Rc<dyn WindowEnvTarget>) {
        let pending = self.pending.get();
        if !pending.is_empty() {
            self.sync_or_defer_target(target, pending);
        }
    }

    fn sync_or_defer(&self, session: &RefCell<WebAppSession>, signals: EnvSignals, wake: &AsyncWakeHandle) {
        if let Ok(mut guard) = session.try_borrow_mut() { self.sync(&mut guard, signals); } else { self.pending.set(self.pending.get().union(signals)); wake.wake(); }
    }
}

fn refresh_session_media_env(window: &web_sys::Window, session: &mut WebAppSession, pump_if_changed: bool) {
    if session.backend_mut().sync_browser_media_env(window)
        && pump_if_changed
        && session.frame_id() != FrameId::ZERO
        && let Err(e) = session.refresh_visibility_and_pump()
    {
        web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] media env visibility refresh failed: {e}")));
    }
}

/// Per-sync delivery sink receiving live `MediaEnv` refreshes and changed [`WindowEnv`] samples.
pub(crate) trait EnvSyncHandler {
    fn refresh_media(&mut self, pump_if_changed: bool);
    fn deliver_env(&mut self, prev: &WindowEnv, next: &WindowEnv);
}

struct AppSessionSyncHandler<'a> {
    window: &'a web_sys::Window,
    session: &'a mut WebAppSession,
}

impl EnvSyncHandler for AppSessionSyncHandler<'_> {
    fn refresh_media(&mut self, pump_if_changed: bool) {
        refresh_session_media_env(self.window, self.session, pump_if_changed);
    }
    fn deliver_env(&mut self, prev: &WindowEnv, next: &WindowEnv) {
        deliver(self.session, prev, next);
    }
}

/// Shared delivery target for [`WindowEnvGuard`], allowing both local [`WebAppSession`] surfaces
/// and paired thin-client [`crate::pairing::PairedWebSession`] hosts to share one safe-area probe,
/// one set of DOM listeners, and one sampling pipeline.
pub(crate) trait WindowEnvTarget: 'static {
    fn is_suspended(&self) -> bool { false }
    fn try_sync(&self, run: &mut dyn FnMut(&mut dyn EnvSyncHandler)) -> bool;
    fn schedule_retry(&self, state: &Rc<EnvState>, target: &Rc<dyn WindowEnvTarget>);
}

struct AppSessionEnvTarget {
    window: web_sys::Window,
    session: Weak<RefCell<WebAppSession>>,
    suspended: Rc<Cell<bool>>,
    wake: AsyncWakeHandle,
}

impl WindowEnvTarget for AppSessionEnvTarget {
    fn is_suspended(&self) -> bool { self.suspended.get() }
    fn try_sync(&self, run: &mut dyn FnMut(&mut dyn EnvSyncHandler)) -> bool {
        let Some(session) = self.session.upgrade() else { return true; };
        let Ok(mut guard) = session.try_borrow_mut() else { return false; };
        let mut handler = AppSessionSyncHandler { window: &self.window, session: &mut guard };
        run(&mut handler);
        true
    }
    fn schedule_retry(&self, _state: &Rc<EnvState>, _target: &Rc<dyn WindowEnvTarget>) { self.wake.wake(); }
}

/// Schedules a coalesced one-shot microtask flushing `state`'s queued signals through `target`.
#[cfg(feature = "dev")]
pub(crate) fn schedule_target_microtask_retry(state: &Rc<EnvState>, target: &Rc<dyn WindowEnvTarget>) {
    if state.retry_scheduled.replace(true) {
        return;
    }
    let weak_state = Rc::downgrade(state);
    let target = Rc::clone(target);
    crate::wasm_wake::queue_microtask(move || {
        if let Some(state) = weak_state.upgrade() {
            state.retry_scheduled.set(false);
            state.flush_pending_target(&target);
        }
    });
}

fn deliver(session: &mut WebAppSession, prev: &WindowEnv, next: &WindowEnv) {
    let corners = next.display_corners.sanitized();
    if corners != prev.display_corners.sanitized() { session.backend_mut().set_display_corners(corners); }
    let mut changed = encode_env_changes(prev, next).is_some_and(|batch| session.seed_host_events(&batch));
    if next.browser_alignment != prev.browser_alignment { changed |= session.seed_browser_viewport_alignment(next.browser_alignment); }
    if next.color_scheme != prev.color_scheme && let Some(s) = next.color_scheme { changed |= session.seed_color_scheme(s); }
    if next.printing != prev.printing { changed |= session.seed_printing(next.printing); }
    if next.reduced_motion != prev.reduced_motion { changed |= session.seed_reduced_motion(next.reduced_motion); }
    if next.high_contrast != prev.high_contrast { changed |= session.seed_high_contrast(next.high_contrast); }
    if session.frame_id() != FrameId::ZERO {
        let res = if changed { session.render_and_submit().map(|_| ()) } else { session.refresh_visibility_and_pump().map(|_| ()) };
        if let Err(e) = res { web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] window environment update failed: {e}"))); }
    }
}

pub(super) fn accepts_text(el: &web_sys::Element) -> bool {
    match el.tag_name().as_str() {
        "TEXTAREA" => true,
        "INPUT" => !el.get_attribute("type").is_some_and(|t| ["button", "checkbox", "color", "file", "hidden", "image", "radio", "range", "reset", "submit"].iter().any(|kind| t.eq_ignore_ascii_case(kind))),
        _ => el.dyn_ref::<web_sys::HtmlElement>().is_some_and(web_sys::HtmlElement::is_content_editable),
    }
}

#[derive(Clone)] pub(crate) struct WindowEnvHandle(Rc<EnvState>);
impl WindowEnvHandle {
    pub(crate) fn reprobe(&self, session: &mut WebAppSession) { self.0.sync(session, EnvSignals::ALL); }
    pub(crate) fn mark_pending_reprobe(&self) { if self.0.active.get() { self.0.pending.set(EnvSignals::ALL); } }
    pub(crate) fn flush_pending(&self, session: &mut WebAppSession) { let p = self.0.pending.get(); if !p.is_empty() { self.0.sync(session, p); } }
    pub(crate) fn release_deferred(&self, session: &RefCell<WebAppSession>, wake: &AsyncWakeHandle) { let d = self.0.deferred.replace(EnvSignals::NONE); if !d.is_empty() { self.0.sync_or_defer(session, d, wake); } }
    pub(crate) fn set_keyboard_mode(&self, mode: KeyboardMode, session: &RefCell<WebAppSession>, wake: &AsyncWakeHandle) { self.0.apply_keyboard_mode(mode); self.0.sync_or_defer(session, EnvSignals::KEYBOARD, wake); }
    pub(crate) fn keyboard_tier(&self) -> BrowserKeyboardTier { self.0.keyboard.borrow().tier() }
    pub(crate) fn keyboard(&self) -> KeyboardInsets { self.0.last.get().keyboard }
}

pub(crate) struct WindowEnvGuard {
    state: Rc<EnvState>, probe_observer: Option<web_sys::ResizeObserver>,
    _probe_observer_cb: Option<Closure<dyn Fn(JsValue)>>, _listeners: Vec<DomListenerGuard>,
}

impl WindowEnvGuard {
    pub(crate) fn install(window: &web_sys::Window, session: &Rc<RefCell<WebAppSession>>, suspended: Rc<Cell<bool>>, wake: AsyncWakeHandle, deferred: EnvSignals) -> Self {
        let target: Rc<dyn WindowEnvTarget> = Rc::new(AppSessionEnvTarget {
            window: window.clone(),
            session: Rc::downgrade(session),
            suspended,
            wake,
        });
        Self::install_with_target(window, target, deferred)
    }

    pub(crate) fn install_with_target(window: &web_sys::Window, target: Rc<dyn WindowEnvTarget>, deferred: EnvSignals) -> Self {
        let caps = web_caps();
        let virtual_keyboard = caps.has(WebCap::VirtualKeyboard).then(|| js_sys::Reflect::get(&window.navigator(), &JsValue::from_str("virtualKeyboard")).ok()).flatten().and_then(|v| v.dyn_into::<web_sys::EventTarget>().ok());
        let browser_probe = BrowserAlignmentProbe::new(window);
        let probes = install_probes(window, browser_probe.is_potential_iphone_safari());
        let state = Rc::new(EnvState {
            window: window.clone(), caps, browser_probe, probes, visual_viewport: window.visual_viewport(), virtual_keyboard,
            queries: std::array::from_fn(|i| window.match_media(MEDIA_QUERIES[i].0).ok().flatten()),
            keyboard: RefCell::new(KeyboardTracker::new(keyboard_tier(caps, KeyboardMode::Auto), caps.has(WebCap::Touch))),
            last: Cell::new(WindowEnv::INITIAL), pending: Cell::new(EnvSignals::NONE), deferred: Cell::new(deferred), active: Cell::new(true),
            retry_scheduled: Cell::new(false),
        });
        state.apply_keyboard_mode(KeyboardMode::Auto);
        let mut routes: Vec<(web_sys::EventTarget, &'static str, EnvSignals)> = Vec::new();
        let mut route = |target: Option<web_sys::EventTarget>, name: &'static str, sig: EnvSignals| {
            let Some(target) = target else { return };
            match routes.iter_mut().find(|(t, n, _)| *n == name && t == &target) { Some((_, _, s)) => *s = s.union(sig), None => routes.push((target, name, sig)) }
        };
        let target_of = |src: EnvEventSource| -> Option<web_sys::EventTarget> {
            match src { EnvEventSource::Window => Some(window.clone().into()), EnvEventSource::Document => window.document().map(Into::into), EnvEventSource::VisualViewport => state.visual_viewport.clone().map(Into::into), EnvEventSource::VirtualKeyboard => state.virtual_keyboard.clone() }
        };
        for name in ["resize", "orientationchange", "pageshow"] { route(target_of(EnvEventSource::Window), name, EnvSignals::SAFE_AREA); }
        route(screen_orientation(window).map(Into::into), "change", EnvSignals::SAFE_AREA);
        route(target_of(EnvEventSource::Window), "beforeprint", EnvSignals::PRINT_BEGIN);
        route(target_of(EnvEventSource::Window), "afterprint", EnvSignals::PRINT_END);
        for tier in BrowserKeyboardTier::ALL { for &(src, name) in event_sources(tier) { route(target_of(src), name, EnvSignals::KEYBOARD); } }
        for (i, &(_, sig)) in MEDIA_QUERIES.iter().enumerate() { route(state.queries[i].clone().map(Into::into), "change", sig); }
        for q in ["(prefers-contrast: less)", "(prefers-contrast: custom)", "(forced-colors: active)"] { route(window.match_media(q).ok().flatten().map(Into::into), "change", EnvSignals::HIGH_CONTRAST); }
        let listeners = routes.into_iter().map(|(dom_target, name, sig)| {
            let (st, tgt) = (Rc::clone(&state), Rc::clone(&target));
            DomListenerGuard::attach(dom_target, name, false, Closure::<dyn Fn(web_sys::Event)>::new(move |_: web_sys::Event| { st.sync_or_defer_target(&tgt, sig); }))
        }).collect();
        let (probe_observer, _probe_observer_cb) = if let Some((Some(svh), Some(lvh))) = state.probes.as_ref().map(|p| (p.svh.as_ref(), p.lvh.as_ref())) {
            let (st, tgt) = (Rc::clone(&state), Rc::clone(&target));
            let cb = Closure::<dyn Fn(JsValue)>::new(move |_: JsValue| { st.sync_or_defer_target(&tgt, EnvSignals::SAFE_AREA); });
            match web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) { Ok(obs) => { obs.observe(svh); obs.observe(lvh); (Some(obs), Some(cb)) } Err(_) => (None, None) }
        } else { (None, None) };
        state.sync_or_defer_target(&target, EnvSignals::ALL);
        Self { state, probe_observer, _probe_observer_cb, _listeners: listeners }
    }
    pub(crate) fn handle(&self) -> WindowEnvHandle { WindowEnvHandle(Rc::clone(&self.state)) }
}

impl Drop for WindowEnvGuard {
    fn drop(&mut self) {
        self.state.active.set(false); self.state.pending.set(EnvSignals::NONE); self.state.retry_scheduled.set(false);
        if let Some(obs) = self.probe_observer.take() { obs.disconnect(); }
        if let Some(probes) = self.state.probes.as_ref() { probes.safe_area.remove(); }
    }
}
