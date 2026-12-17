//! `wasm32` window-environment source: browser listeners, sampling, and delivery into
//! [`WebAppSession`].

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_abi::FrameId;
use nativeview_backend_web::{web_caps, DomListenerGuard, WebCap};
use nativeview_interop::SafeAreaInsets;
use nativeview_tables::keyboard::KeyboardInsets;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::keyboard::{EnvEventSource, KeyboardTier, KeyboardTracker, ViewportSample};
use super::{
    color_scheme_from_dark_match, encode_inset_changes, parse_css_px, EnvSignals, WindowEnv,
};
use crate::session::WebAppSession;
use crate::wasm_wake::AsyncWakeHandle;

/// Hidden fixed element whose padding resolves `env(safe-area-inset-*)` and whose height resolves
/// `100dvh`, the layout height surfaces are sized by. `innerHeight` is not: iOS Safari 27 shrinks
/// it when the keyboard opens while `100dvh` content keeps its height and the visual viewport pans.
const PROBE_STYLE: &str = "position:fixed;top:0;left:0;width:0;height:100dvh;visibility:hidden;pointer-events:none;\
     padding-top:env(safe-area-inset-top,0px);padding-right:env(safe-area-inset-right,0px);\
     padding-bottom:env(safe-area-inset-bottom,0px);padding-left:env(safe-area-inset-left,0px);";

/// OS/browser dark appearance preference.
const PREFERS_DARK_MEDIA_QUERY: &str = "(prefers-color-scheme: dark)";

/// Window events that change only the safe area.
const SAFE_AREA_EVENTS: &[(EnvEventSource, &str)] =
    &[(EnvEventSource::Window, "resize"), (EnvEventSource::Window, "orientationchange")];

struct EnvState {
    window: web_sys::Window,
    probe: Option<web_sys::Element>,
    visual_viewport: Option<web_sys::VisualViewport>,
    dark_query: Option<web_sys::MediaQueryList>,
    keyboard: RefCell<KeyboardTracker>,
    last: Cell<WindowEnv>,
    /// Signals whose events arrived while the session was borrowed.
    pending: Cell<EnvSignals>,
    /// Signals held back until [`WindowEnvHandle::release_deferred`].
    deferred: Cell<EnvSignals>,
    active: Cell<bool>,
}

impl EnvState {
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
        ViewportSample {
            layout_width,
            layout_height,
            visual_height,
            visual_offset_top,
            visual_scale,
            editable_focus: self.window.document().and_then(|d| d.active_element()).is_some_and(|el| accepts_text(&el)),
        }
    }

    fn sample(&self, signals: EnvSignals) -> WindowEnv {
        let mut next = self.last.get();
        if signals.contains(EnvSignals::SAFE_AREA) {
            next.safe_area = self.measure_safe_area();
        }
        if signals.contains(EnvSignals::KEYBOARD) {
            next.keyboard = self.keyboard.borrow_mut().insets(self.viewport_sample());
        }
        if signals.contains(EnvSignals::COLOR_SCHEME)
            && let Some(q) = self.dark_query.as_ref()
        {
            next.color_scheme = Some(color_scheme_from_dark_match(q.matches()));
        }
        next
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
        let next = self.sample(signals);
        if next == prev {
            return;
        }
        self.last.set(next);
        deliver(session, &prev, &next);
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
    let mut changed = encode_inset_changes(prev, next).is_some_and(|batch| session.seed_host_events(&batch));
    if next.color_scheme != prev.color_scheme
        && let Some(scheme) = next.color_scheme
    {
        changed |= session.seed_color_scheme(scheme);
    }
    if changed
        && session.frame_id() != FrameId::ZERO
        && let Err(err) = session.render_and_submit()
    {
        web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] window environment frame failed: {err}")));
    }
}

/// Whether `el` takes text input and therefore summons the soft keyboard.
fn accepts_text(el: &web_sys::Element) -> bool {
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
        let tier = KeyboardTier::detect(caps);
        let state = Rc::new(EnvState {
            window: window.clone(),
            probe: install_safe_area_probe(window),
            visual_viewport: window.visual_viewport(),
            dark_query: window.match_media(PREFERS_DARK_MEDIA_QUERY).ok().flatten(),
            keyboard: RefCell::new(KeyboardTracker::new(tier, caps.has(WebCap::Touch))),
            last: Cell::new(WindowEnv::INITIAL),
            pending: Cell::new(EnvSignals::NONE),
            deferred: Cell::new(deferred),
            active: Cell::new(true),
        });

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
                EnvEventSource::VisualViewport => state.visual_viewport.clone().map(Into::into),
            }
        };
        for &(source, name) in SAFE_AREA_EVENTS {
            route(target_of(source), name, EnvSignals::SAFE_AREA);
        }
        for &(source, name) in tier.event_sources() {
            route(target_of(source), name, EnvSignals::KEYBOARD);
        }
        route(state.dark_query.clone().map(Into::into), "change", EnvSignals::COLOR_SCHEME);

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
