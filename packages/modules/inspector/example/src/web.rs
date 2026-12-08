//! Browser `wasm32` mount entrypoint wiring `nativeview-inspector-web` (`DomOverlayLayer` via
//! `ReactiveWebApp::with_backend_setup`, surviving `replace_backend_with_viewport`), live DOM
//! measurement into `InspectorUiBridge`, and bidirectional host <-> UI synchronization.

use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
use nativeview_engine::LayoutRect;
use nativeview_inspector::{InspectorFlags, InspectorNodeSnapshot, LayoutWarningFlags};
use nativeview_inspector_web::{WebBackendInspectorExt, install_inspector_shortcut};
use nativeview_layout::{ResolvedBoxEdges, SceneDirtyKind, StackingReasonFlags, ZOrder};
use nativeview_tables::TestIdExt;
use wasm_bindgen::prelude::*;

use crate::app::{UiSyncCallback, showcase_view};
use crate::state::{InspectorUiBridge, SampleTarget};

fn register_inspector_web_tables(_reg: &mut WebTableRegistry) {}

/// Installs `nativeview-inspector-web`'s [`nativeview_backend_web::DomOverlayLayer`] onto the live
/// [`WebBackend`] honoring `bridge.flags()` whenever `WebSessionApp::register_web_systems` runs
/// (including after `replace_backend_with_viewport`).
fn install_web_inspector(backend: &mut WebBackend, bridge: &InspectorUiBridge) {
    backend.set_inspector_flags(bridge.flags());
}

fn sync_session_flags(session: &Rc<RefCell<WebAppSession>>, flags: InspectorFlags) {
    if let Ok(mut guard) = session.try_borrow_mut()
        && guard.backend().inspector_flags() != flags
    {
        guard.backend_mut().set_inspector_flags(flags);
    }
}

fn parse_px(cs: &web_sys::CssStyleDeclaration, prop: &str) -> f32 {
    cs.get_property_value(prop)
        .ok()
        .and_then(|s| {
            s.trim()
                .strip_suffix("px")
                .unwrap_or(s.trim())
                .parse::<f32>()
                .ok()
        })
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

fn is_clipped_overflow(val: &str) -> bool {
    matches!(val.trim(), "hidden" | "clip")
}

fn parent_is_flex_or_grid(win: &web_sys::Window, el: &web_sys::Element) -> bool {
    let Some(parent) = el.parent_element() else {
        return false;
    };
    let Ok(Some(pcs)) = win.get_computed_style(&parent) else {
        return false;
    };
    matches!(
        pcs.get_property_value("display").unwrap_or_default().as_str(),
        "flex" | "inline-flex" | "grid" | "inline-grid"
    )
}

/// Measures a live DOM + `nativeview-inspector-web` [`InspectorNodeSnapshot`] for `target`.
///
/// Returns `None` whenever `nativeview-inspector-web` is disabled or `target` is not mounted.
fn measure_live_web_snapshot(
    session: &WebAppSession,
    target: SampleTarget,
) -> Option<InspectorNodeSnapshot> {
    let insp = session.backend().inspector_state()?;
    if !insp.flags().is_enabled() {
        return None;
    }
    let mount_root = session.backend().mount_root()?.clone();
    let doc = mount_root.owner_document()?;
    let win = doc.default_view()?;
    let selector = format!("[data-testid='{}']", target.test_id());
    let el = mount_root.query_selector(&selector).ok().flatten()?;
    let r = el.get_bounding_client_rect();
    let cs = win.get_computed_style(&el).ok().flatten()?;

    let margin = [
        parse_px(&cs, "margin-top"),
        parse_px(&cs, "margin-right"),
        parse_px(&cs, "margin-bottom"),
        parse_px(&cs, "margin-left"),
    ];
    let border = [
        parse_px(&cs, "border-top-width").max(0.0),
        parse_px(&cs, "border-right-width").max(0.0),
        parse_px(&cs, "border-bottom-width").max(0.0),
        parse_px(&cs, "border-left-width").max(0.0),
    ];
    let padding = [
        parse_px(&cs, "padding-top").max(0.0),
        parse_px(&cs, "padding-right").max(0.0),
        parse_px(&cs, "padding-bottom").max(0.0),
        parse_px(&cs, "padding-left").max(0.0),
    ];

    let scroll_w = el.scroll_width();
    let client_w = el.client_width();
    let scroll_h = el.scroll_height();
    let client_h = el.client_height();
    let ov_x = cs.get_property_value("overflow-x").unwrap_or_default();
    let ov_y = cs.get_property_value("overflow-y").unwrap_or_default();

    let mut warnings = LayoutWarningFlags::NONE;
    if (is_clipped_overflow(&ov_x) && scroll_w > client_w)
        || (is_clipped_overflow(&ov_y) && scroll_h > client_h)
    {
        warnings = warnings.with(LayoutWarningFlags::OVERFLOW_CLIP);
    }
    if r.width() <= 0.0 || r.height() <= 0.0 {
        warnings = warnings.with(LayoutWarningFlags::ZERO_SIZE_COLLAPSE);
    }

    let pos = cs.get_property_value("position").unwrap_or_default();
    let z_raw = cs.get_property_value("z-index").unwrap_or_default();
    let z_parsed = (!z_raw.is_empty()
        && z_raw != "auto"
        && (pos != "static" || parent_is_flex_or_grid(&win, &el)))
        .then(|| z_raw.trim().parse::<i32>().ok())
        .flatten();
    let opacity = cs
        .get_property_value("opacity")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(1.0);
    let transform = cs.get_property_value("transform").unwrap_or_default();
    let isolation = cs.get_property_value("isolation").unwrap_or_default();

    let mut sc_reason = StackingReasonFlags::NONE;
    if z_parsed.is_some() {
        sc_reason = sc_reason.with(StackingReasonFlags::Z_INDEX);
    }
    if opacity < 0.999 {
        sc_reason = sc_reason.with(StackingReasonFlags::OPACITY);
    }
    if !transform.is_empty() && transform != "none" {
        sc_reason = sc_reason.with(StackingReasonFlags::TRANSFORM);
    }
    if isolation == "isolate" {
        sc_reason = sc_reason.with(StackingReasonFlags::ISOLATION);
    }
    let is_real_sc = sc_reason != StackingReasonFlags::NONE;

    let node_id = session
        .store()
        .find_by_test_id(target.test_id())
        .unwrap_or_else(|| target.heat_node_id());
    let nh = insp.heat.heat_of(node_id).unwrap_or_default();

    Some(InspectorNodeSnapshot {
        node_id,
        border_box: LayoutRect {
            x: r.left() as f32,
            y: r.top() as f32,
            width: r.width() as f32,
            height: r.height() as f32,
        },
        edges: ResolvedBoxEdges {
            margin,
            border,
            padding,
            content_w: scroll_w.max(0) as f32,
            content_h: scroll_h.max(0) as f32,
        },
        is_real_sc,
        z_index: z_parsed.map(ZOrder),
        sc_reason,
        warnings,
        paint_count: nh.paint_reemits,
        layout_count: nh.layout_commits,
        recompose_count: nh.dirty_commits,
        last_dirty_kind: if nh.last_kind == 0 {
            SceneDirtyKind::None as u8
        } else {
            nh.last_kind
        },
    })
}

fn sync_live_snapshot(session: &WebAppSession, bridge: &InspectorUiBridge, target: SampleTarget) {
    match measure_live_web_snapshot(session, target) {
        Some(snap) => bridge.set_live_snapshot(target, snap),
        None => bridge.clear_live_snapshot(),
    }
}

const MAX_TEARDOWN_ATTEMPTS: u8 = 16;

/// Allocates a monotonic odd `owner_key` (`(n << 1) | 1`) for showcase-owned microtasks.
///
/// Odd integers never alias aligned `Rc` heap pointers used by `web-runtime`
/// (`defer_session_unbind_host`) and never suffer ABA reuse across deferred teardowns.
fn next_inspector_owner_key() -> usize {
    thread_local! {
        static NEXT: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
    }
    NEXT.with(|cell| {
        let id = cell.get();
        cell.set(id.wrapping_add(1).max(1));
        (id << 1) | 1
    })
}

fn teardown_inspector_hooks(session: &Rc<RefCell<WebAppSession>>, owner_key: usize) {
    nativeview_backend_web::microtask::cancel_owner_microtasks(owner_key);
    teardown_inspector_hooks_attempt(session, owner_key, 0);
}

fn teardown_inspector_hooks_attempt(
    session: &Rc<RefCell<WebAppSession>>,
    owner_key: usize,
    attempt: u8,
) {
    let cleared = if let Ok(mut guard) = session.try_borrow_mut() {
        guard.backend_mut().set_inspector_on_close(None);
        guard.backend_mut().set_inspector_on_flags_change(None);
        guard
            .backend_mut()
            .set_inspector_flags(InspectorFlags::NONE);
        true
    } else {
        false
    };
    if cleared {
        // Drop `guard` before cancelling so evicted closures never drop under a mutable borrow.
        nativeview_backend_web::microtask::cancel_owner_microtasks(owner_key);
        return;
    }
    if attempt >= MAX_TEARDOWN_ATTEMPTS {
        return;
    }
    let weak = Rc::downgrade(session);
    let task = move || {
        if let Some(s) = weak.upgrade() {
            teardown_inspector_hooks_attempt(&s, owner_key, attempt.saturating_add(1));
        }
    };
    if attempt < 4 {
        nativeview_backend_web::microtask::enqueue_microtask(owner_key, task);
    } else {
        nativeview_backend_web::microtask::enqueue_macrotask(owner_key, task);
    }
}

/// Live handle keeping the mounted browser inspector showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebInspectorShowcaseHandle {
    controller: WebSurfaceController,
    bridge: InspectorUiBridge,
    owner_key: usize,
}

impl Drop for WebInspectorShowcaseHandle {
    fn drop(&mut self) {
        teardown_inspector_hooks(self.controller.session(), self.owner_key);
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebInspectorShowcaseHandle {
    /// Flushes queued DOM events, synchronizes UI/host `InspectorFlags` and live DOM snapshot, and
    /// pumps reactive `SharedSignal` updates into the mounted DOM via the live `WebFrameWaker`.
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
        sync_session_flags(self.controller.session(), self.bridge.flags());
        if let Ok(guard) = self.controller.session().try_borrow() {
            sync_live_snapshot(&guard, &self.bridge, self.bridge.target());
        }
        let _ = self.controller.pump_async_work();
        if let Ok(guard) = self.controller.session().try_borrow() {
            sync_live_snapshot(&guard, &self.bridge, self.bridge.target());
        }
        let _ = self.controller.pump_async_work();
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
        self.bridge.set_flags_from_host(next);
        sync_session_flags(self.controller.session(), next);
        self.flush();
    }
}

/// Mounts [`crate::ShowcaseApp`] into `#<container_id>` with `nativeview-inspector-web`'s
/// `DomOverlayLayer` installed via `ReactiveWebApp::with_backend_setup`.
#[wasm_bindgen]
pub fn start_inspector_showcase(container_id: &str) -> Result<WebInspectorShowcaseHandle, JsValue> {
    let bridge = InspectorUiBridge::new();
    let owner_key = next_inspector_owner_key();
    let session_slot: Rc<RefCell<Option<Weak<RefCell<WebAppSession>>>>> =
        Rc::new(RefCell::new(None));

    let slot_for_ui = Rc::clone(&session_slot);
    let bridge_for_ui_sync = bridge.clone();
    let on_sync: UiSyncCallback = Rc::new(move |next_flags, next_target| {
        let weak_opt = slot_for_ui.borrow().clone();
        if let Some(weak) = weak_opt {
            let bridge_mt = bridge_for_ui_sync.clone();
            nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
                if let Some(session) = weak.upgrade() {
                    sync_session_flags(&session, next_flags);
                    if let Ok(guard) = session.try_borrow() {
                        sync_live_snapshot(&guard, &bridge_mt, next_target);
                    }
                }
            });
        }
    });

    let view_bridge = bridge.clone();
    let bridge_for_setup = bridge.clone();
    let bridge_for_guards = bridge.clone();
    let slot_for_guards = Rc::clone(&session_slot);

    let hooks = SurfaceRuntimeHooks {
        on_attach_guards: Some(Box::new(
            move |window, mount_root, session, suspended, _snapshot| {
                *slot_for_guards.borrow_mut() = Some(Rc::downgrade(session));

                let weak_close = Rc::downgrade(session);
                let bridge_close = bridge_for_guards.clone();
                session
                    .borrow_mut()
                    .backend_mut()
                    .set_inspector_on_close(Some(Rc::new(move || {
                        bridge_close.set_flags_from_host(InspectorFlags::NONE);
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

                let weak_flags = Rc::downgrade(session);
                let bridge_flags = bridge_for_guards.clone();
                session
                    .borrow_mut()
                    .backend_mut()
                    .set_inspector_on_flags_change(Some(Rc::new(move |next| {
                        bridge_flags.set_flags_from_host(next);
                        if next.is_enabled() {
                            let weak = weak_flags.clone();
                            let b = bridge_flags.clone();
                            nativeview_backend_web::microtask::enqueue_microtask(
                                owner_key,
                                move || {
                                    if let Some(s) = weak.upgrade()
                                        && let Ok(g) = s.try_borrow()
                                    {
                                        sync_live_snapshot(&g, &b, b.target());
                                    }
                                },
                            );
                        }
                    })));

                let weak_key = Rc::downgrade(session);
                let bridge_key = bridge_for_guards.clone();
                let mut guards: Vec<Box<dyn Any>> = Vec::new();
                if let Some(shortcut_guard) =
                    install_inspector_shortcut(window, mount_root, suspended, move || {
                        weak_key.upgrade().is_some_and(|s| {
                            s.try_borrow_mut().is_ok_and(|mut g| {
                                let next = g.backend_mut().toggle_inspector();
                                bridge_key.set_flags_from_host(next);
                                sync_live_snapshot(&g, &bridge_key, bridge_key.target());
                                true
                            })
                        })
                    })
                {
                    guards.push(Box::new(shortcut_guard));
                }

                if let Ok(g) = session.try_borrow() {
                    sync_live_snapshot(&g, &bridge_for_guards, bridge_for_guards.target());
                }
                let weak_teardown = Rc::downgrade(session);
                let on_teardown: Box<dyn FnOnce()> = Box::new(move || {
                    if let Some(s) = weak_teardown.upgrade() {
                        teardown_inspector_hooks(&s, owner_key);
                    }
                });
                (guards, Some(on_teardown))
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
            let setup_bridge = bridge_for_setup.clone();
            let app = ReactiveWebApp::from_view(
                sid,
                move || showcase_view(view_bridge, Some(on_sync)),
                register_inspector_web_tables,
            )
            .with_backend_setup(move |b| install_web_inspector(b, &setup_bridge));
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        hooks,
    )?;

    let _ = controller.pump_async_work();
    Ok(WebInspectorShowcaseHandle {
        controller,
        bridge,
        owner_key,
    })
}
