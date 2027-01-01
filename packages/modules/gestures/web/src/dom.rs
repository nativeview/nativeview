//! `wasm32` DOM side of [`crate::WebGestureSystem`]: lazily attached listeners decode browser
//! events into [`GestureCore`] samples, call `preventDefault()` where the core claims the
//! input, and keep one coalesced timer (`setTimeout` or `requestAnimationFrame`) on the core's
//! next [`TickDemand`].
//!
//! Listeners (all removed when the surface has no gesture rows, no gesture is running and none
//! waits for the click of its contact):
//! `pointerdown` (capture phase, so it runs before the backend's own pointer handling),
//! `wheel` (`passive: false`), `gesturestart` (`passive: false`), `dragstart` and `contextmenu` on the
//! mount root; `pointermove` / `pointerup` / `pointercancel` on the document in the capture phase (a
//! mouse drag that leaves the surface keeps reporting; only contacts that went down on this
//! surface are fed); `gesturechange` / `gestureend` (`passive: false`, capture) and `scroll`
//! (capture) on the document; `visibilitychange` on the document; `blur`, `resize`, and in the
//! capture phase `pointerdown` and `click` (the click of a finished drag) on the window.
//!
//! The driver owns every DOM listener. The backend's listener context keeps the driver alive
//! through one listener on a script-only `EventTarget` (never dispatched to), so a gesture that
//! ends on a timer after the last row left drops every DOM listener without waiting for a commit.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::Ordering;

use nativeview_abi::EventFlags;
use nativeview_backend_web::events::for_each_owned_ancestor;
use nativeview_backend_web::{
    DomListenerGuard, WebRootEventSinks, WebRootEventsCtx, derived_click, drag_owner, now_us, pointer_event_ext,
    target_to_element,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::WebGestureSystem;
use crate::core::{GestureChain, GestureCore};
use crate::trackpad::{Focal, wheel_delta_px};

/// Attaches the listeners while the core wants them, detaches them otherwise. Rows that
/// changed under a running gesture re-attach with an immediate tick, which cancels the
/// recognizers of nodes that left; a driver that released its listeners re-attaches here.
pub(crate) fn sync_root_listeners(system: &WebGestureSystem, ctx: &mut WebRootEventsCtx<'_>) {
    let (wants, stale) = {
        let mut c = system.lock();
        (c.wants_listeners(), c.take_stale())
    };
    let released = system.released.swap(false, Ordering::Relaxed);
    if !wants {
        ctx.detach();
        return;
    }
    if ctx.is_attached() && !stale && !released {
        return;
    }
    ctx.detach();
    let Some(window) = web_sys::window() else {
        return;
    };
    let driver = Driver::new(system.clone(), ctx.root.clone(), ctx.sinks.clone(), window);
    attach(&driver, ctx);
    if stale {
        driver.arm(TickDemand::NextFrame);
    } else {
        driver.reschedule();
    }
}

/// The state every listener of one attachment shares; dropping it (the backend context detached
/// its keep-alive listener) removes the listeners and cancels the timers.
struct Driver {
    core: WebGestureSystem,
    root: web_sys::Element,
    sinks: WebRootEventSinks,
    window: web_sys::Window,
    /// The mount root's client-rect origin, reused by a contact's moves so a drag never forces a
    /// layout per event; a page scroll or resize invalidates it.
    origin: Cell<[f32; 2]>,
    origin_valid: Cell<bool>,
    timeout: Cell<Option<(i32, u64)>>,
    frame: Cell<Option<i32>>,
    release: Cell<Option<i32>>,
    on_timeout: Closure<dyn Fn()>,
    on_frame: Closure<dyn Fn(f64)>,
    on_release: Closure<dyn Fn()>,
    /// Every DOM listener (their callbacks hold the driver weakly).
    own: RefCell<Vec<DomListenerGuard>>,
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.cancel_timers();
        if let Some(id) = self.release.take() {
            self.window.clear_timeout_with_handle(id);
        }
        self.core.commands().set_waker(None);
    }
}

fn now_ms() -> u64 {
    now_us().0 / 1_000
}

fn modifiers(meta: bool, ctrl: bool, shift: bool, alt: bool) -> EventFlags {
    EventFlags(EventFlags::from_modifiers(meta, ctrl, shift, alt, false).0 & EventFlags::MOD_MASK.0)
}

impl Driver {
    fn new(
        core: WebGestureSystem,
        root: web_sys::Element,
        sinks: WebRootEventSinks,
        window: web_sys::Window,
    ) -> Rc<Self> {
        let driver = Rc::new_cyclic(|weak: &Weak<Self>| {
            let (w1, w2, w3) = (weak.clone(), weak.clone(), weak.clone());
            Self {
                core,
                root,
                sinks,
                window,
                origin: Cell::new([0.0; 2]),
                origin_valid: Cell::new(false),
                timeout: Cell::new(None),
                frame: Cell::new(None),
                release: Cell::new(None),
                on_timeout: Closure::new(move || {
                    if let Some(d) = w1.upgrade() {
                        d.timeout.set(None);
                        d.fire();
                    }
                }),
                on_frame: Closure::new(move |_ts: f64| {
                    if let Some(d) = w2.upgrade() {
                        d.frame.set(None);
                        d.fire();
                    }
                }),
                on_release: Closure::new(move || {
                    if let Some(d) = w3.upgrade() {
                        d.release.set(None);
                        d.release_if_idle();
                    }
                }),
                own: RefCell::new(Vec::new()),
            }
        });
        // App commands (a manual gesture's `GestureStateManager`) queued outside a DOM callback
        // still get the frame that applies them.
        let weak = Rc::downgrade(&driver);
        driver.core.commands().set_waker(Some(Rc::new(move || {
            if let Some(d) = weak.upgrade() {
                d.arm(TickDemand::NextFrame);
            }
        })));
        driver
    }

    /// Re-reads the mount root's rect: the origin of surface coordinates and the viewport.
    fn measure(&self) {
        let r = self.root.get_bounding_client_rect();
        self.origin.set([r.left() as f32, r.top() as f32]);
        self.origin_valid.set(true);
        self.core
            .lock()
            .set_viewport(r.width() as f32, r.height() as f32);
    }

    fn focal(&self, client_x: f64, client_y: f64, mods: EventFlags) -> Focal {
        if !self.origin_valid.get() {
            self.measure();
        }
        let [ox, oy] = self.origin.get();
        Focal {
            x: client_x as f32 - ox,
            y: client_y as f32 - oy,
            modifiers: mods,
        }
    }

    /// The gesture nodes over `target` (`None` outside this surface or inside a nested one).
    fn chain(&self, target: Option<web_sys::EventTarget>) -> Option<GestureChain> {
        self.chain_around(&target_to_element(target)?, None)
    }

    /// [`Self::chain`] of a press, which a control under it can keep to itself.
    fn chain_of_press(&self, target: Option<web_sys::EventTarget>, kind: PointerType) -> Option<GestureChain> {
        let target = target_to_element(target)?;
        self.chain_around(&target, drag_owner(&target, kind == PointerType::Mouse).as_ref())
    }

    fn chain_around(&self, target: &web_sys::Element, control: Option<&web_sys::Element>) -> Option<GestureChain> {
        let core = self.core.lock();
        let mut chain = GestureChain::EMPTY;
        let owned = for_each_owned_ancestor(target, &self.root, |id, el| {
            if control.is_some_and(|control| !control.contains(Some(el))) {
                chain.leave_control();
            }
            chain.visit(core.scene(), id);
        });
        owned.then_some(chain)
    }

    /// Runs `f` against the core with the surface id and the backend's event queue, then
    /// re-arms the timer.
    fn run(
        &self,
        f: impl FnOnce(&mut GestureCore, nativeview_abi::SurfaceId, &mut nativeview_abi::EventBatchBuf),
    ) {
        let core = &self.core;
        self.sinks.emit(|q, sid, _| f(&mut core.lock(), sid, q));
        self.reschedule();
    }

    fn fire(&self) {
        let now = now_ms();
        self.run(|c, sid, q| c.tick(sid, now, q));
    }

    /// Arms the timer the core needs next; once it needs nothing at all (no row, no gesture),
    /// releases the listeners from a fresh task (never from inside one of their callbacks).
    fn reschedule(&self) {
        let (demand, wants) = {
            let c = self.core.lock();
            (c.demand(now_ms()), c.wants_listeners())
        };
        self.arm(demand);
        if !wants && self.release.get().is_none() && !self.own.borrow().is_empty() {
            let cb = self.on_release.as_ref().unchecked_ref();
            let id = self
                .window
                .set_timeout_with_callback_and_timeout_and_arguments_0(cb, 0);
            self.release.set(id.ok());
        }
    }

    fn release_if_idle(&self) {
        if self.core.lock().wants_listeners() {
            return;
        }
        self.cancel_timers();
        self.own.borrow_mut().clear();
        // The next listener sync attaches a fresh driver when the core wants one again.
        self.core.released.store(true, Ordering::Relaxed);
    }

    fn arm(&self, demand: TickDemand) {
        match demand.normalize() {
            TickDemand::Idle => self.cancel_timers(),
            TickDemand::NextFrame => {
                self.clear_timeout();
                if self.frame.get().is_none() {
                    let cb = self.on_frame.as_ref().unchecked_ref();
                    self.frame.set(self.window.request_animation_frame(cb).ok());
                }
            }
            TickDemand::AfterMs(ms) => {
                self.clear_frame();
                let due = now_ms() + u64::from(ms);
                if self.timeout.get().is_some_and(|(_, at)| at == due) {
                    return;
                }
                self.clear_timeout();
                let cb = self.on_timeout.as_ref().unchecked_ref();
                let ms = i32::try_from(ms).unwrap_or(i32::MAX);
                let id = self
                    .window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(cb, ms);
                self.timeout.set(id.ok().map(|id| (id, due)));
            }
        }
    }

    fn clear_timeout(&self) {
        if let Some((id, _)) = self.timeout.take() {
            self.window.clear_timeout_with_handle(id);
        }
    }

    fn clear_frame(&self) {
        if let Some(id) = self.frame.take() {
            let _ = self.window.cancel_animation_frame(id);
        }
    }

    fn cancel_timers(&self) {
        self.clear_timeout();
        self.clear_frame();
    }

    fn pointer(&self, ev: &web_sys::Event, phase: PointerPhase) {
        let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>() else {
            return;
        };
        let kind = match pe.pointer_type().as_str() {
            "touch" => PointerType::Touch,
            "pen" => PointerType::Pen,
            _ => PointerType::Mouse,
        };
        let key = PointerKey::new(kind, pe.pointer_id().max(0) as u32);
        let chain = if phase == PointerPhase::Down {
            let Some(chain) = self.chain_of_press(ev.target(), kind) else {
                return;
            };
            self.measure();
            chain
        } else {
            if !self.core.lock().follows(key) {
                return;
            }
            GestureChain::EMPTY
        };
        let mods = modifiers(pe.meta_key(), pe.ctrl_key(), pe.shift_key(), pe.alt_key());
        let f = self.focal(pe.client_x().into(), pe.client_y().into(), mods);
        let s = PointerSample {
            key,
            phase,
            button: pe.button().clamp(0, 7) as u8,
            buttons: pe.buttons(),
            x: f.x,
            y: f.y,
            primary: pe.is_primary(),
            modifiers: mods,
            timestamp: now_us(),
            ext: pointer_event_ext(pe, kind as u8),
        };
        self.run(|c, sid, q| c.pointer(sid, &s, &chain, q));
    }

    /// Keeps the browser from dragging an image or a link away while a gesture follows the mouse.
    /// Nodes the app made draggable stay draggable.
    fn drag_start(&self, ev: &web_sys::Event) {
        let app_drag = target_to_element(ev.target())
            .is_some_and(|el| el.matches("[draggable=true]").unwrap_or(false));
        if !app_drag && self.chain(ev.target()).is_some_and(|chain| GestureCore::claims_mouse_drag(&chain)) {
            ev.prevent_default();
        }
    }

    fn wheel(&self, ev: &web_sys::Event) {
        let Some(we) = ev.dyn_ref::<web_sys::WheelEvent>() else {
            return;
        };
        if !we.ctrl_key() {
            // The modifier was released mid-burst (or the gesture became a scroll): the pinch
            // ends now, and the page scrolls as usual.
            if self.core.lock().wheel_pinch().active() {
                let ts = now_us();
                self.run(|c, sid, q| {
                    c.end_wheel_pinch(sid, ts, q);
                });
            }
            return;
        }
        let Some(chain) = self.chain(ev.target()) else {
            return;
        };
        if !self.core.lock().claims_wheel(&chain) {
            return;
        }
        ev.prevent_default();
        self.measure();
        let mods = modifiers(we.meta_key(), we.ctrl_key(), we.shift_key(), we.alt_key());
        let f = self.focal(we.client_x().into(), we.client_y().into(), mods);
        let delta = wheel_delta_px(we.delta_y(), we.delta_mode());
        let ts = now_us();
        self.run(|c, sid, q| {
            c.wheel(sid, delta, f, ts, &chain, q);
        });
    }

    fn safari(&self, ev: &web_sys::Event, kind: SafariKind) {
        let num = |k: &str| {
            js_sys::Reflect::get(ev, &k.into())
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
        };
        let flag = |k: &str| {
            js_sys::Reflect::get(ev, &k.into())
                .ok()
                .is_some_and(|v| v.is_truthy())
        };
        let mods = modifiers(
            flag("metaKey"),
            flag("ctrlKey"),
            flag("shiftKey"),
            flag("altKey"),
        );
        let ts = now_us();
        if kind == SafariKind::Start {
            let Some(chain) = self.chain(ev.target()) else {
                return;
            };
            if !GestureCore::claims_safari(&chain) {
                return;
            }
            ev.prevent_default();
            self.measure();
            let f = self.focal(num("clientX"), num("clientY"), mods);
            self.run(|c, sid, q| {
                c.safari_start(sid, f, ts, &chain, q);
            });
            return;
        }
        if !self.core.lock().safari_active() {
            return;
        }
        ev.prevent_default();
        if kind == SafariKind::End {
            self.run(|c, sid, q| {
                c.safari_end(sid, ts, q);
            });
            return;
        }
        let f = self.focal(num("clientX"), num("clientY"), mods);
        let (scale, rot) = (num("scale") as f32, num("rotation") as f32);
        self.run(|c, sid, q| {
            c.safari_change(sid, scale, rot, f, ts, q);
        });
    }

    fn blur(&self) {
        let ts = now_us();
        self.run(|c, sid, q| c.blur(sid, ts, q));
    }

    /// Swallows the `click` the browser derives from a contact that a gesture claimed
    /// (`take_over`).
    fn click(&self, ev: &web_sys::Event) {
        if self.core.lock().take_suppressed_click(derived_click(ev)) {
            ev.prevent_default();
            ev.stop_propagation();
            self.reschedule();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SafariKind {
    Start,
    Change,
    End,
}

/// How a listener is added.
#[derive(Clone, Copy)]
struct Opts {
    capture: bool,
    /// `passive: false`: the callback may call `preventDefault()`.
    active: bool,
}

const BUBBLE: Opts = Opts {
    capture: false,
    active: false,
};
const CAPTURE: Opts = Opts {
    capture: true,
    active: false,
};
const ACTIVE: Opts = Opts {
    capture: false,
    active: true,
};
const ACTIVE_CAPTURE: Opts = Opts {
    capture: true,
    active: true,
};

/// Adds a listener the driver owns; its callback holds the driver weakly.
fn own(
    driver: &Rc<Driver>,
    target: web_sys::EventTarget,
    name: &'static str,
    o: Opts,
    f: impl Fn(&Driver, &web_sys::Event) + 'static,
) {
    let weak = Rc::downgrade(driver);
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        if let Some(d) = weak.upgrade() {
            f(&d, &ev);
        }
    });
    let guard = DomListenerGuard::attach_with(target, name, o.capture, !o.active, cb);
    driver.own.borrow_mut().push(guard);
}

fn attach(driver: &Rc<Driver>, ctx: &mut WebRootEventsCtx<'_>) {
    let root: web_sys::EventTarget = driver.root.clone().into();
    let window: web_sys::EventTarget = driver.window.clone().into();
    let doc: Option<web_sys::EventTarget> = driver.root.owner_document().map(Into::into);
    // Swallow the click the browser derives from a finished gesture before it reaches the
    // backend's bubble-phase `on_press` handler on `root`. Where that click never comes, the next
    // contact anywhere in the window or a deadline after the release ends the wait. Nothing else
    // does: a key pressed or focus lost while the contact is down leaves its click still to come.
    own(driver, window.clone(), "pointerdown", CAPTURE, |d, _| {
        let cleared = d.core.lock().forget_suppressed_click();
        if cleared {
            d.reschedule();
        }
    });
    own(driver, window.clone(), "click", ACTIVE_CAPTURE, Driver::click);
    // Before the backend's own `pointerdown` handling, so the gesture events of a press always
    // precede its pointer events.
    own(driver, root.clone(), "pointerdown", CAPTURE, |d, ev| {
        d.pointer(ev, PointerPhase::Down)
    });
    own(driver, root.clone(), "contextmenu", ACTIVE, |d, ev| {
        if d.core.lock().blocks_context_menu() {
            ev.prevent_default();
        }
    });
    own(driver, root.clone(), "dragstart", ACTIVE, Driver::drag_start);
    own(driver, root.clone(), "wheel", ACTIVE, Driver::wheel);
    own(driver, root, "gesturestart", ACTIVE, |d, ev| {
        d.safari(ev, SafariKind::Start)
    });
    if let Some(doc) = doc {
        for (name, phase) in [
            ("pointermove", PointerPhase::Move),
            ("pointerup", PointerPhase::Up),
            ("pointercancel", PointerPhase::Cancel),
        ] {
            own(driver, doc.clone(), name, CAPTURE, move |d, ev| {
                d.pointer(ev, phase)
            });
        }
        // A sequence that started on the root may end anywhere.
        for (name, kind) in [
            ("gesturechange", SafariKind::Change),
            ("gestureend", SafariKind::End),
        ] {
            own(driver, doc.clone(), name, ACTIVE_CAPTURE, move |d, ev| {
                d.safari(ev, kind)
            });
        }
        own(driver, doc.clone(), "scroll", CAPTURE, |d, _| {
            d.origin_valid.set(false)
        });
        own(driver, doc, "visibilitychange", BUBBLE, |d, _| {
            if d.root.owner_document().is_some_and(|doc| doc.hidden()) {
                d.blur();
            }
        });
    }
    own(driver, window.clone(), "resize", BUBBLE, |d, _| {
        d.origin_valid.set(false)
    });
    own(driver, window, "blur", BUBBLE, |d, _| d.blur());
    // Keeps the driver alive until the backend detaches this plugin: a listener on a
    // script-only target, never dispatched to.
    if let Ok(keep_alive) = web_sys::EventTarget::new() {
        let d = Rc::clone(driver);
        ctx.on_target(keep_alive, "nv-gesture-driver", false, move |_| {
            let _ = &d;
        });
    }
}
