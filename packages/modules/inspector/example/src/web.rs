//! Browser `wasm32` mount entrypoint wiring `nativeview-inspector-web` (`DomOverlayLayer` via
//! `ReactiveWebApp::with_backend_setup`, surviving `replace_backend_with_viewport`) and
//! `install_inspector_shortcut` (`F12` / `Cmd+Shift+I`).

use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
use nativeview_inspector::InspectorFlags;
use nativeview_inspector_web::{WebBackendInspectorExt, install_inspector_shortcut};
use wasm_bindgen::prelude::*;

use crate::app::{UiSyncCallback, showcase_view};
use crate::state::{DEFAULT_INSPECTOR_FLAGS, InspectorUiBridge};

fn register_inspector_web_tables(_reg: &mut WebTableRegistry) {}

/// Installs `nativeview-inspector-web`'s [`nativeview_backend_web::DomOverlayLayer`] onto the live
/// [`WebBackend`] whenever `WebSessionApp::register_web_systems` runs (including after
/// `replace_backend_with_viewport`).
fn install_web_inspector(backend: &mut WebBackend) {
    backend.set_inspector_flags(DEFAULT_INSPECTOR_FLAGS);
}

fn sync_session_flags(session: &Rc<RefCell<WebAppSession>>, flags: InspectorFlags) {
    if let Ok(mut guard) = session.try_borrow_mut()
        && guard.backend().inspector_flags() != flags
    {
        guard.backend_mut().set_inspector_flags(flags);
    }
}

/// Live handle keeping the mounted browser inspector showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebInspectorShowcaseHandle {
    controller: WebSurfaceController,
    bridge: InspectorUiBridge,
}

impl Drop for WebInspectorShowcaseHandle {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.controller.session().try_borrow_mut() {
            guard
                .backend_mut()
                .set_inspector_flags(InspectorFlags::NONE);
        }
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebInspectorShowcaseHandle {
    /// Flushes queued DOM events and immediately synchronizes any pending UI `InspectorFlags`
    /// onto `WebBackend`'s live `DomOverlayLayer`.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
        sync_session_flags(self.controller.session(), self.bridge.flags());
    }

    /// Returns the active [`InspectorFlags`] bitmask currently installed on `WebBackend`.
    #[must_use]
    pub fn inspector_flags_bits(&self) -> u8 {
        self.controller
            .session()
            .borrow()
            .backend()
            .inspector_flags()
            .bits()
    }

    /// Explicitly updates `WebBackend`'s live inspector flags (for interactive console or tests).
    pub fn set_inspector_flags(&self, bits: u8) {
        let next = InspectorFlags::from_bits_truncate(bits);
        self.bridge.set_flags(next);
        sync_session_flags(self.controller.session(), next);
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` with `nativeview-inspector-web`'s
/// `DomOverlayLayer` installed via `ReactiveWebApp::with_backend_setup`.
#[wasm_bindgen]
pub fn start_inspector_showcase(container_id: &str) -> Result<WebInspectorShowcaseHandle, JsValue> {
    let bridge = InspectorUiBridge::new();
    let session_slot: Rc<RefCell<Option<Weak<RefCell<WebAppSession>>>>> =
        Rc::new(RefCell::new(None));

    let slot_for_ui = Rc::clone(&session_slot);
    let on_sync: UiSyncCallback = Rc::new(move |next_flags, _target| {
        let weak_opt = slot_for_ui.borrow().clone();
        if let Some(weak) = weak_opt {
            let owner_key = weak.as_ptr() as usize;
            nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
                if let Some(session) = weak.upgrade() {
                    sync_session_flags(&session, next_flags);
                }
            });
        }
    });

    let view_bridge = bridge.clone();
    let bridge_for_guards = bridge.clone();
    let slot_for_guards = Rc::clone(&session_slot);

    let hooks = SurfaceRuntimeHooks {
        on_attach_guards: Some(Box::new(
            move |window, mount_root, session, suspended, _snapshot| {
                *slot_for_guards.borrow_mut() = Some(Rc::downgrade(session));

                let weak_close = Rc::downgrade(session);
                let bridge_close = bridge_for_guards.clone();
                let owner_key = Rc::as_ptr(session) as usize;
                session
                    .borrow_mut()
                    .backend_mut()
                    .set_inspector_on_close(Some(Rc::new(move || {
                        bridge_close.set_flags(InspectorFlags::NONE);
                        let weak = weak_close.clone();
                        nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
                            if let Some(s) = weak.upgrade()
                                && let Ok(mut g) = s.try_borrow_mut()
                                && g.backend().inspector_flags().is_empty()
                            {
                                g.backend_mut().set_inspector_flags(InspectorFlags::NONE);
                            }
                        });
                    })));

                let weak_key = Rc::downgrade(session);
                let bridge_key = bridge_for_guards;
                let mut guards: Vec<Box<dyn Any>> = Vec::new();
                if let Some(shortcut_guard) =
                    install_inspector_shortcut(window, mount_root, suspended, move || {
                        weak_key.upgrade().is_some_and(|s| {
                            s.try_borrow_mut().is_ok_and(|mut g| {
                                let next = g.backend_mut().toggle_inspector();
                                bridge_key.set_flags(next);
                                true
                            })
                        })
                    })
                {
                    guards.push(Box::new(shortcut_guard));
                }
                (guards, None)
            },
        )),
        ..SurfaceRuntimeHooks::default()
    };

    let controller = start_surface_app_with_mode(
        "inspector-showcase",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveWebApp::from_view(
                sid,
                move || showcase_view(view_bridge, Some(on_sync)),
                register_inspector_web_tables,
            )
            .with_backend_setup(install_web_inspector);
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        hooks,
    )?;

    Ok(WebInspectorShowcaseHandle { controller, bridge })
}
