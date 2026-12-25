//! `wasm32` window-environment source: browser listeners, sampling, and delivery into
//! [`WebAppSession`].

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_abi::FrameId;
use nativeview_backend_web::{web_caps, DomListenerGuard, WebCap, WebCaps};
use nativeview_interop::SafeAreaInsets;
use nativeview_abi::NvLayoutRect;
use nativeview_abi::document_head::viewport_content_with;
use nativeview_abi::keyboard::{KeyboardInsets, KeyboardMode};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::keyboard::{
    document_policy, event_sources, keyboard_tier, BrowserKeyboardTier, EnvEventSource,
    KeyboardTracker, ViewportSample,
};
use super::reveal::reveal_focused_field;
use super::{
    color_scheme_from_dark_match, encode_env_changes, landscape_cutout_edge, parse_css_px, EnvSignals,
    WindowEnv,
};
use crate::session::WebAppSession;
use crate::wasm_wake::AsyncWakeHandle;
use nativeview_interop::traits::PointerKind;

/// Hidden fixed element whose padding resolves `env(safe-area-inset-*)` and whose height resolves
/// `100dvh`, the layout height surfaces are sized by. `innerHeight` is not: iOS Safari 27 shrinks
/// it when the keyboard opens while `100dvh` content keeps its height and the visual viewport pans.
const PROBE_STYLE: &str = "position:fixed;top:0;left:0;width:0;height:100dvh;visibility:hidden;pointer-events:none;\
     padding-top:env(safe-area-inset-top,0px);padding-right:env(safe-area-inset-right,0px);\
     padding-bottom:env(safe-area-inset-bottom,0px);padding-left:env(safe-area-inset-left,0px);";

/// OS/browser dark appearance preference.
const PREFERS_DARK_MEDIA_QUERY: &str = "(prefers-color-scheme: dark)";

/// Matches while the primary pointer is a finger; changes when e.g. a mouse is connected.
const COARSE_POINTER_MEDIA_QUERY: &str = "(pointer: coarse)";

/// OS/browser request for less motion.
const REDUCED_MOTION_MEDIA_QUERY: &str = "(prefers-reduced-motion: reduce)";

/// OS/browser request for higher contrast or forced colors.
const HIGH_CONTRAST_MEDIA_QUERY: &str = "(prefers-contrast: more), (forced-colors: active)";

/// Window events that change only the safe area.
const SAFE_AREA_EVENTS: &[(EnvEventSource, &str)] =
    &[(EnvEventSource::Window, "resize"), (EnvEventSource::Window, "orientationchange")];

struct EnvState {
    window: web_sys::Window,
    caps: WebCaps,
    probe: Option<web_sys::Element>,
    visual_viewport: Option<web_sys::VisualViewport>,
    /// `navigator.virtualKeyboard`.
    virtual_keyboard: Option<web_sys::EventTarget>,
    dark_query: Option<web_sys::MediaQueryList>,
    coarse_query: Option<web_sys::MediaQueryList>,
    reduced_motion_query: Option<web_sys::MediaQueryList>,
    high_contrast_query: Option<web_sys::MediaQueryList>,
    keyboard: RefCell<KeyboardTracker>,
    last: Cell<WindowEnv>,
    /// Signals whose events arrived while the session was borrowed.
    pending: Cell<EnvSignals>,
    /// Signals held back until [`WindowEnvHandle::release_deferred`].
    deferred: Cell<EnvSignals>,
    active: Cell<bool>,
}

/// What a keyboard sample leaves to do after delivery.
#[derive(Clone, Copy)]
struct KeyboardFollowUp {
    layout_height: f32,
    undo_pan: bool,
}

impl EnvState {
    /// Chooses the keyboard tier for `mode` and configures the document for it.
    fn apply_keyboard_mode(&self, mode: KeyboardMode) {
        let tier = keyboard_tier(self.caps, mode);
        let policy = document_policy(self.caps, tier, mode);
        if let (Some(vk), Some(overlays)) = (self.virtual_keyboard.as_ref(), policy.overlays_content) {
            let _ = js_sys::Reflect::set(vk, &JsValue::from_str("overlaysContent"), &JsValue::from_bool(overlays));
        }
        if let Some(meta) = self.window.document().and_then(|d| d.query_selector("meta[name=viewport]").ok().flatten()) {
            let current = meta.get_attribute("content").unwrap_or_default();
            let mut next = current.clone();
            if let Some(widget) = policy.interactive_widget {
                next = viewport_content_with(&next, "interactive-widget", Some(widget.value()));
            }
            if policy.suppress_focus_zoom {
                next = viewport_content_with(&next, "maximum-scale", Some("1"));
            }
            if next != current {
                let _ = meta.set_attribute("content", &next);
            }
        }
        self.keyboard.borrow_mut().set_tier(tier);
    }

    fn keyboard_rect(&self) -> NvLayoutRect {
        let Some(rect) = self
            .virtual_keyboard
            .as_ref()
            .and_then(|vk| js_sys::Reflect::get(vk, &JsValue::from_str("boundingRect")).ok())
            .filter(|r| r.is_object())
        else {
            return NvLayoutRect::default();
        };
        let num = |key: &str| js_sys::Reflect::get(&rect, &JsValue::from_str(key)).ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        NvLayoutRect { x: num("x"), y: num("y"), width: num("width"), height: num("height") }
    }

    fn measure_safe_area(&self) -> SafeAreaInsets {
        let Some(probe) = self.probe.as_ref() else { return SafeAreaInsets::ZERO };
        let Ok(Some(style)) = self.window.get_computed_style(probe) else {
            return SafeAreaInsets::ZERO;
        };
        let read = |prop: &str| style.get_property_value(prop).map_or(0.0, |s| parse_css_px(&s));
        SafeAreaInsets::new(read("padding-top"), read("padding-right"), read("padding-bottom"), read("padding-left"))
            .sanitized()
    }

    fn viewport_sample(&self) -> ViewportSample {
        let px = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let layout_width = px(self.window.inner_width());
        let layout_height = self
            .probe
            .as_ref()
            .and_then(|p| self.window.get_computed_style(p).ok().flatten())
            .and_then(|style| style.get_property_value("height").ok())
            .map(|h| parse_css_px(&h))
            .filter(|h| *h > 0.0)
            .unwrap_or_else(|| px(self.window.inner_height()));
        let (visual_height, visual_offset_top, visual_scale) = self
            .visual_viewport
            .as_ref()
            .map_or((layout_height, 0.0, 1.0), |vv| (vv.height() as f32, vv.offset_top() as f32, vv.scale() as f32));
        let doc = self.window.document();
        let page_scrolls = doc
            .as_ref()
            .and_then(web_sys::Document::document_element)
            .is_some_and(|root| root.scroll_height() as f32 > layout_height + 1.0);
        let keyboard_rect = match self.keyboard.borrow().tier() {
            BrowserKeyboardTier::VirtualKeyboard => self.keyboard_rect(),
            BrowserKeyboardTier::VisualViewport => NvLayoutRect::default(),
        };
        ViewportSample {
            layout_width,
            layout_height,
            visual_height,
            visual_offset_top,
            visual_scale,
            editable_focus: doc.and_then(|d| d.active_element()).is_some_and(|el| accepts_text(&el)),
            page_scrolls,
            screen_extent: self.window.screen().ok().map_or(0.0, |sc| {
                let (w, h) = (sc.width().unwrap_or(0), sc.height().unwrap_or(0));
                w.max(h) as f32
            }),
            keyboard_rect,
        }
    }

    fn sample(&self, signals: EnvSignals) -> (WindowEnv, Option<KeyboardFollowUp>) {
        let mut next = self.last.get();
        let mut follow_up = None;
        if signals.contains(EnvSignals::SAFE_AREA) {
            next.safe_area = self.measure_safe_area();
            let vw = self.window.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let vh = self.window.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            next.display_cutout = nativeview_abi::DisplayCutout::from_iphone_safe_area(
                vw,
                vh,
                next.safe_area.top,
                next.safe_area.right,
                next.safe_area.left,
                landscape_cutout_edge(self.window.screen().ok().and_then(|s| s.orientation().angle().ok())),
            );
        }
        if signals.contains(EnvSignals::KEYBOARD) {
            let sample = self.viewport_sample();
            let reading = self.keyboard.borrow_mut().read(sample);
            next.keyboard = reading.insets;
            follow_up = Some(KeyboardFollowUp { layout_height: sample.layout_height, undo_pan: reading.undo_pan });
        }
        if signals.contains(EnvSignals::COLOR_SCHEME)
            && let Some(q) = self.dark_query.as_ref()
        {
            next.color_scheme = Some(color_scheme_from_dark_match(q.matches()));
        }
        if signals.contains(EnvSignals::POINTER)
            && let Some(q) = self.coarse_query.as_ref()
        {
            next.pointer_kind = Some(if q.matches() { PointerKind::Coarse } else { PointerKind::Fine });
        }
        next.printing = signals.printing(next.printing);
        if signals.contains(EnvSignals::REDUCED_MOTION)
            && let Some(q) = self.reduced_motion_query.as_ref()
        {
            next.reduced_motion = q.matches();
        }
        if signals.contains(EnvSignals::HIGH_CONTRAST)
            && let Some(q) = self.high_contrast_query.as_ref()
        {
            next.high_contrast = q.matches();
        }
        (next, follow_up)
    }

    /// Re-samples `signals` (minus deferred ones) and delivers what changed.
    fn sync(&self, session: &mut WebAppSession, signals: EnvSignals) {
        self.pending.set(self.pending.get().without(signals));
        if !self.active.get() {
            return;
        }
        let signals = signals.without(self.deferred.get());
        if signals.is_empty() {
            return;
        }
        let prev = self.last.get();
        let (next, follow_up) = self.sample(signals);
        if let Some(f) = follow_up
            && f.undo_pan
        {
            self.window.scroll_to_with_x_and_y(0.0, 0.0);
        }
        if next != prev {
            self.last.set(next);
            deliver(session, &prev, &next);
        }
        // After delivery, so `KeyboardAvoidingView` padding is already laid out.
        if let Some(f) = follow_up {
            reveal_focused_field(&self.window, f.layout_height, next.keyboard);
        }
    }

    /// Syncs `signals` now, or queues them for the next async pump when the session is borrowed.
    fn sync_or_defer(&self, session: &RefCell<WebAppSession>, signals: EnvSignals, wake: &AsyncWakeHandle) {
        match session.try_borrow_mut() {
            Ok(mut guard) => self.sync(&mut guard, signals),
            Err(_) => {
                self.pending.set(self.pending.get().union(signals));
                wake.wake();
            }
        }
    }
}

/// Seeds the changes before Frame 1; afterwards commits them in one frame.
fn deliver(session: &mut WebAppSession, prev: &WindowEnv, next: &WindowEnv) {
    let mut changed = encode_env_changes(prev, next).is_some_and(|batch| session.seed_host_events(&batch));
    if next.color_scheme != prev.color_scheme
        && let Some(scheme) = next.color_scheme
    {
        changed |= session.seed_color_scheme(scheme);
    }
    if next.printing != prev.printing {
        changed |= session.seed_printing(next.printing);
    }
    if next.reduced_motion != prev.reduced_motion {
        changed |= session.seed_reduced_motion(next.reduced_motion);
    }
    if next.high_contrast != prev.high_contrast {
        changed |= session.seed_high_contrast(next.high_contrast);
    }
    if changed
        && session.frame_id() != FrameId::ZERO
        && let Err(err) = session.render_and_submit()
    {
        web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] window environment frame failed: {err}")));
    }
}

/// Whether `el` takes text input and therefore summons the soft keyboard.
pub(super) fn accepts_text(el: &web_sys::Element) -> bool {
    match el.tag_name().as_str() {
        "TEXTAREA" => true,
        "INPUT" => !matches!(
            el.get_attribute("type").map(|t| t.to_ascii_lowercase()).as_deref(),
            Some("button" | "checkbox" | "color" | "file" | "hidden" | "image" | "radio" | "range" | "reset" | "submit")
        ),
        _ => el.dyn_ref::<web_sys::HtmlElement>().is_some_and(web_sys::HtmlElement::is_content_editable),
    }
}

/// Cloneable access to a mounted surface's window environment, held by controllers and the
/// async pump without borrowing the active-shell registry.
#[derive(Clone)]
pub(crate) struct WindowEnvHandle(Rc<EnvState>);

impl WindowEnvHandle {
    /// Re-samples everything (e.g. when a suspended surface resumes).
    pub(crate) fn reprobe(&self, session: &mut WebAppSession) {
        self.0.sync(session, EnvSignals::ALL);
    }

    /// Queues a full re-sample for the next async pump.
    pub(crate) fn mark_pending_reprobe(&self) {
        if self.0.active.get() {
            self.0.pending.set(EnvSignals::ALL);
        }
    }

    /// Runs queued re-samples.
    pub(crate) fn flush_pending(&self, session: &mut WebAppSession) {
        let pending = self.0.pending.get();
        if !pending.is_empty() {
            self.0.sync(session, pending);
        }
    }

    /// Delivers the signals held back at install (the color scheme after SSR hydration).
    pub(crate) fn release_deferred(&self, session: &RefCell<WebAppSession>, wake: &AsyncWakeHandle) {
        let deferred = self.0.deferred.replace(EnvSignals::NONE);
        if !deferred.is_empty() {
            self.0.sync_or_defer(session, deferred, wake);
        }
    }

    /// Applies the app's [`KeyboardMode`] (re-detecting the keyboard tier) and re-samples.
    pub(crate) fn set_keyboard_mode(&self, mode: KeyboardMode, session: &RefCell<WebAppSession>, wake: &AsyncWakeHandle) {
        self.0.apply_keyboard_mode(mode);
        self.0.sync_or_defer(session, EnvSignals::KEYBOARD, wake);
    }

    /// The keyboard tier samples are read with.
    pub(crate) fn keyboard_tier(&self) -> BrowserKeyboardTier {
        self.0.keyboard.borrow().tier()
    }

    /// The keyboard insets last delivered to the session.
    pub(crate) fn keyboard(&self) -> KeyboardInsets {
        self.0.last.get().keyboard
    }
}

/// Owns the window-environment listeners and the safe-area probe of one mounted surface.
pub(crate) struct WindowEnvGuard {
    state: Rc<EnvState>,
    _listeners: Vec<DomListenerGuard>,
}

impl WindowEnvGuard {
    /// Installs the source and delivers the current environment. `deferred` signals are sampled
    /// only after [`WindowEnvHandle::release_deferred`].
    pub(crate) fn install(
        window: &web_sys::Window,
        session: &Rc<RefCell<WebAppSession>>,
        suspended: Rc<Cell<bool>>,
        wake: AsyncWakeHandle,
        deferred: EnvSignals,
    ) -> Self {
        let caps = web_caps();
        let virtual_keyboard = caps
            .has(WebCap::VirtualKeyboard)
            .then(|| js_sys::Reflect::get(&window.navigator(), &JsValue::from_str("virtualKeyboard")).ok())
            .flatten()
            .and_then(|vk| vk.dyn_into::<web_sys::EventTarget>().ok());
        let state = Rc::new(EnvState {
            window: window.clone(),
            caps,
            probe: install_safe_area_probe(window),
            visual_viewport: window.visual_viewport(),
            virtual_keyboard,
            dark_query: window.match_media(PREFERS_DARK_MEDIA_QUERY).ok().flatten(),
            coarse_query: window.match_media(COARSE_POINTER_MEDIA_QUERY).ok().flatten(),
            reduced_motion_query: window.match_media(REDUCED_MOTION_MEDIA_QUERY).ok().flatten(),
            high_contrast_query: window.match_media(HIGH_CONTRAST_MEDIA_QUERY).ok().flatten(),
            keyboard: RefCell::new(KeyboardTracker::new(
                keyboard_tier(caps, KeyboardMode::Auto),
                caps.has(WebCap::Touch),
            )),
            last: Cell::new(WindowEnv::INITIAL),
            pending: Cell::new(EnvSignals::NONE),
            deferred: Cell::new(deferred),
            active: Cell::new(true),
        });
        state.apply_keyboard_mode(KeyboardMode::Auto);

        let mut routes: Vec<(web_sys::EventTarget, &'static str, EnvSignals)> = Vec::new();
        let mut route = |target: Option<web_sys::EventTarget>, name: &'static str, signals: EnvSignals| {
            let Some(target) = target else { return };
            match routes.iter_mut().find(|(t, n, _)| *n == name && t == &target) {
                Some((_, _, s)) => *s = s.union(signals),
                None => routes.push((target, name, signals)),
            }
        };
        let target_of = |source: EnvEventSource| -> Option<web_sys::EventTarget> {
            match source {
                EnvEventSource::Window => Some(window.clone().into()),
                EnvEventSource::Document => window.document().map(Into::into),
                EnvEventSource::VisualViewport => state.visual_viewport.clone().map(Into::into),
                EnvEventSource::VirtualKeyboard => state.virtual_keyboard.clone(),
            }
        };
        for &(source, name) in SAFE_AREA_EVENTS {
            route(target_of(source), name, EnvSignals::SAFE_AREA);
        }
        // The frame is committed inside of `beforeprint`: the browser draws the paper right after it.
        route(target_of(EnvEventSource::Window), "beforeprint", EnvSignals::PRINT_BEGIN);
        route(target_of(EnvEventSource::Window), "afterprint", EnvSignals::PRINT_END);
        // Every tier's sources: the app may switch tiers through its keyboard mode.
        for tier in BrowserKeyboardTier::ALL {
            for &(source, name) in event_sources(tier) {
                route(target_of(source), name, EnvSignals::KEYBOARD);
            }
        }
        route(state.dark_query.clone().map(Into::into), "change", EnvSignals::COLOR_SCHEME);
        route(state.coarse_query.clone().map(Into::into), "change", EnvSignals::POINTER);
        route(state.reduced_motion_query.clone().map(Into::into), "change", EnvSignals::REDUCED_MOTION);
        route(state.high_contrast_query.clone().map(Into::into), "change", EnvSignals::HIGH_CONTRAST);

        let listeners = routes
            .into_iter()
            .map(|(target, name, signals)| {
                let cb = listener(Rc::clone(&state), Rc::downgrade(session), Rc::clone(&suspended), wake.clone(), signals);
                DomListenerGuard::attach(target, name, false, cb)
            })
            .collect();

        state.sync_or_defer(session, EnvSignals::ALL, &wake);
        Self { state, _listeners: listeners }
    }

    pub(crate) fn handle(&self) -> WindowEnvHandle {
        WindowEnvHandle(Rc::clone(&self.state))
    }
}

fn listener(
    state: Rc<EnvState>,
    session: Weak<RefCell<WebAppSession>>,
    suspended: Rc<Cell<bool>>,
    wake: AsyncWakeHandle,
    signals: EnvSignals,
) -> Closure<dyn Fn(web_sys::Event)> {
    Closure::new(move |_: web_sys::Event| {
        if !state.active.get() || suspended.get() {
            return;
        }
        if let Some(session) = session.upgrade() {
            state.sync_or_defer(&session, signals, &wake);
        }
    })
}

fn install_safe_area_probe(window: &web_sys::Window) -> Option<web_sys::Element> {
    let doc = window.document()?;
    let probe = doc.create_element("div").ok()?;
    let _ = probe.set_attribute("aria-hidden", "true");
    let _ = probe.set_attribute("data-nv-safe-area-probe", "1");
    let _ = probe.set_attribute("style", PROBE_STYLE);
    let host: web_sys::Node = doc
        .body()
        .map(JsCast::unchecked_into)
        .or_else(|| doc.document_element().map(JsCast::unchecked_into))?;
    host.append_child(&probe).ok()?;
    Some(probe)
}

impl Drop for WindowEnvGuard {
    fn drop(&mut self) {
        self.state.active.set(false);
        self.state.pending.set(EnvSignals::NONE);
        if let Some(probe) = self.state.probe.as_ref() {
            probe.remove();
        }
    }
}
