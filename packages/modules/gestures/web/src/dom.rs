//! `wasm32` DOM side of [`crate::WebGestureSystem`]: lazily attached listeners decode browser
//! events into [`GestureCore`] samples, call `preventDefault()` where the core claims the
//! input, and keep one coalesced timer (`setTimeout` or `requestAnimationFrame`) on the core's
//! next [`TickDemand`].
//!
//! Listeners (all removed when the surface has no gesture rows and no gesture is running):
//! `pointerdown`, `wheel` (`passive: false`), `gesturestart` / `gesturechange` / `gestureend`
//! (`passive: false`) and `contextmenu` on the mount root; `pointermove` / `pointerup` /
//! `pointercancel` on the document in the capture phase (a mouse drag that leaves the surface
//! keeps reporting; only contacts that went down on this surface are fed); `visibilitychange`
//! on the document; `blur` on the window.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_abi::EventFlags;
use nativeview_backend_web::events::for_each_owned_ancestor;
use nativeview_backend_web::{
    DomListenerGuard, WebRootEventSinks, WebRootEventsCtx, now_us, target_to_element,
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
/// recognizers of nodes that left.
pub(crate) fn sync_root_listeners(system: &WebGestureSystem, ctx: &mut WebRootEventsCtx<'_>) {
    let (wants, stale) = {
        let mut c = system.lock();
        (c.wants_listeners(), c.take_stale())
    };
    if !wants {
        ctx.detach();
        return;
    }
    if ctx.is_attached() && !stale {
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

/// The state every listener of one attachment shares; dropping it (the last listener
/// detached) cancels the pending timer.
struct Driver {
    core: WebGestureSystem,
    root: web_sys::Element,
    sinks: WebRootEventSinks,
    window: web_sys::Window,
    /// The mount root's client-rect origin at the last `pointerdown`, reused by that contact's
    /// moves so a drag never forces a layout per event.
    origin: Cell<[f32; 2]>,
    timeout: Cell<Option<(i32, u64)>>,
    frame: Cell<Option<i32>>,
    on_timeout: Closure<dyn Fn()>,
    on_frame: Closure<dyn Fn(f64)>,
    /// The listeners the root context cannot add: `passive: false` ones and the window's
    /// (their callbacks hold the driver weakly, so dropping it removes them).
    own: RefCell<Vec<DomListenerGuard>>,
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.cancel_timers();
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
        Rc::new_cyclic(|weak: &Weak<Self>| {
            let (w1, w2) = (weak.clone(), weak.clone());
            Self {
                core,
                root,
                sinks,
                window,
                origin: Cell::new([0.0; 2]),
                timeout: Cell::new(None),
                frame: Cell::new(None),
                on_timeout: Closure::new(move || {
                    if let Some(d) = w1.upgrade() {
                        d.timeout.set(None);
                        d.fire();
                    }
                }),
                own: RefCell::new(Vec::new()),
                on_frame: Closure::new(move |_ts: f64| {
                    if let Some(d) = w2.upgrade() {
                        d.frame.set(None);
                        d.fire();
                    }
                }),
            }
        })
    }

    /// Re-reads the mount root's rect: the origin of surface coordinates and the viewport.
    fn measure(&self) {
        let r = self.root.get_bounding_client_rect();
        self.origin.set([r.left() as f32, r.top() as f32]);
        self.core
            .lock()
            .set_viewport(r.width() as f32, r.height() as f32);
    }

    fn focal(&self, client_x: f64, client_y: f64, mods: EventFlags) -> Focal {
        let [ox, oy] = self.origin.get();
        Focal {
            x: client_x as f32 - ox,
            y: client_y as f32 - oy,
            modifiers: mods,
        }
    }

    /// The gesture nodes over `target` (`None` outside this surface or inside a nested one).
    fn chain(&self, target: Option<web_sys::EventTarget>) -> Option<GestureChain> {
        let target = target_to_element(target)?;
        let core = self.core.lock();
        let mut chain = GestureChain::EMPTY;
        let owned = for_each_owned_ancestor(&target, &self.root, |id, _| {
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

    fn reschedule(&self) {
        let demand = self.core.lock().demand(now_ms());
        self.arm(demand);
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
            let Some(chain) = self.chain(ev.target()) else {
                return;
            };
            self.measure();
            chain
        } else {
            if !self.core.lock().is_tracking(key) {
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
            ext: None,
        };
        self.run(|c, sid, q| c.pointer(sid, &s, &chain, q));
    }

    fn wheel(&self, ev: &web_sys::Event) {
        let Some(we) = ev.dyn_ref::<web_sys::WheelEvent>() else {
            return;
        };
        if !we.ctrl_key() {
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SafariKind {
    Start,
    Change,
    End,
}

/// Adds a listener the driver owns (`active`: `passive: false`); its callback holds the
/// driver weakly.
fn own(
    driver: &Rc<Driver>,
    target: web_sys::EventTarget,
    name: &'static str,
    active: bool,
    f: impl Fn(&Driver, &web_sys::Event) + 'static,
) {
    let weak = Rc::downgrade(driver);
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        if let Some(d) = weak.upgrade() {
            f(&d, &ev);
        }
    });
    let guard = if active {
        DomListenerGuard::attach_active(target, name, cb)
    } else {
        DomListenerGuard::attach(target, name, false, cb)
    };
    driver.own.borrow_mut().push(guard);
}

fn attach(driver: &Rc<Driver>, ctx: &mut WebRootEventsCtx<'_>) {
    let d = Rc::clone(driver);
    ctx.on_root("pointerdown", false, move |ev| {
        d.pointer(&ev, PointerPhase::Down)
    });
    for (name, phase) in [
        ("pointermove", PointerPhase::Move),
        ("pointerup", PointerPhase::Up),
        ("pointercancel", PointerPhase::Cancel),
    ] {
        let d = Rc::clone(driver);
        ctx.on_document(name, true, move |ev| d.pointer(&ev, phase));
    }
    let d = Rc::clone(driver);
    ctx.on_root("contextmenu", false, move |ev| {
        if d.core.lock().blocks_context_menu() {
            ev.prevent_default();
        }
    });
    let d = Rc::clone(driver);
    ctx.on_document("visibilitychange", false, move |_| {
        if d.root.owner_document().is_some_and(|doc| doc.hidden()) {
            d.blur();
        }
    });
    let root: web_sys::EventTarget = driver.root.clone().into();
    own(driver, root.clone(), "wheel", true, Driver::wheel);
    for (name, kind) in [
        ("gesturestart", SafariKind::Start),
        ("gesturechange", SafariKind::Change),
        ("gestureend", SafariKind::End),
    ] {
        own(driver, root.clone(), name, true, move |d, ev| {
            d.safari(ev, kind)
        });
    }
    own(
        driver,
        driver.window.clone().into(),
        "blur",
        false,
        |d, _| d.blur(),
    );
}
