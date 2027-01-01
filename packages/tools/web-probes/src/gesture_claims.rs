//! Live Chrome CDP probe (`dev-probes`): one drag does one thing in an app that the real web runtime drives.
//! `hosts/web-shell/e2e/platform/gestures.mjs` drags it with a trusted mouse and a trusted finger.
//!
//! ```text
//! #nv-gesture-claims 400×300 (fixed at 0,0)   follows contacts as a pager does, and records "pager". It has the first say
//! │                                           in the 20 px at its left, as a navigator does
//! └─ gc-row (0,100) 400×100                   horizontal pan, records "row"
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NvGestureSettings, SurfaceId};
use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{
    MountMode, SurfaceRuntimeHooks, WebAppSession, remove_active_shell, start_surface_app_with_mode,
};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_gestures_web::WebGestureSystem;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Position, TouchAction};
use nativeview_view::{ContactFollower, Node, PointerContact, ReactiveSurface};
use wasm_bindgen::prelude::*;

const EDGE: f32 = 20.0;
const HOST_ID: &str = "nv-gesture-claims";
const SURFACE: SurfaceId = SurfaceId::new(7, 0);

thread_local! {
    static HAPPENED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn record(what: &'static str) {
    HAPPENED.with_borrow_mut(|happened| happened.push(what));
}

/// Whether it drags, while it follows a contact, and where one began that it has the first say about.
#[derive(Clone, Default)]
struct Pager(Rc<Cell<Option<bool>>>, Rc<Cell<Option<f32>>>);

impl ContactFollower for Pager {
    fn dragging(&self) -> Option<bool> {
        self.0.get()
    }

    fn cancel_contact(&self) {
        self.0.set(None);
    }
}

fn page() -> Node {
    let pager = Pager::default();
    let contact = PointerContact::new(pager.clone());
    let (pressed, moved, lifted) = (pager.clone(), pager.clone(), pager);
    let (press, motion, lift) = (contact.clone(), contact.clone(), contact.clone());
    let page = Node::new()
        .style(|| {
            TypedStyle::new().position(Position::Relative).width_px(400.0).height_px(300.0).touch_action(TouchAction::PAN_Y)
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if press.accepts(cx) {
                let (x, slop) = (cx.event().x(), NvGestureSettings::DEFAULT.touch_slop_dp);
                pressed.0.set(Some(false));
                pressed.1.set((x <= EDGE).then_some(x));
                if x <= EDGE {
                    press.follow_first(cx, slop);
                } else {
                    press.follow(cx, slop);
                }
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if !motion.accepts_move(cx) {
                return;
            }
            if moved.0.get() == Some(false) && moved.1.get().is_some_and(|start| cx.event().x() < start) {
                motion.give_up(cx);
            } else if moved.0.replace(Some(true)) == Some(false) {
                cx.set_pointer_capture(cx.current_target());
                record("pager");
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            if lift.owns(cx) {
                lifted.cancel_contact();
            }
        });
    let row = Node::new()
        .test_id("gc-row")
        .style(|| {
            TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(100.0)
                .inset_left_px(0.0)
                .width_px(400.0)
                .height_px(100.0)
        })
        .gesture(Gesture::pan_horizontal().on_start(|_| record("row")));
    contact.watch(page).child(row)
}

/// Mounts the app.
#[wasm_bindgen]
pub fn nv_probe_gesture_claims_mount() -> Result<(), JsValue> {
    let doc = web_sys::window().and_then(|window| window.document()).ok_or("missing document")?;
    let host = doc.create_element("div")?;
    host.set_id(HOST_ID);
    host.set_attribute(
        "style",
        "position:fixed;left:0;top:0;width:400px;height:300px;z-index:2147483647;background:#eee;",
    )?;
    doc.body().ok_or("missing body")?.append_child(&host)?;
    start_surface_app_with_mode(
        "gesture-claims",
        SURFACE,
        HOST_ID,
        None,
        false,
        MountMode::Embedded { snapshot_key: None, reset: true },
        |surface, backend, viewport| {
            // The session gets another backend once it is mounted, and registers again.
            let register = |registry: &mut WebTableRegistry| {
                registry.register(WebGestureSystem::new());
            };
            WebAppSession::new_reactive_surface(surface, ReactiveSurface::new(surface, page), register, backend, viewport)
        },
        SurfaceRuntimeHooks::default(),
    )
    .map(|_| ())
}

/// What happened since the last call, comma-separated.
#[wasm_bindgen]
pub fn nv_probe_gesture_claims_take() -> String {
    HAPPENED.with_borrow_mut(std::mem::take).join(",")
}

/// Unmounts the app and removes its element.
#[wasm_bindgen]
pub fn nv_probe_gesture_claims_unmount() {
    remove_active_shell(SURFACE);
    if let Some(host) = web_sys::window().and_then(|w| w.document()).and_then(|doc| doc.get_element_by_id(HOST_ID)) {
        host.remove();
    }
}
