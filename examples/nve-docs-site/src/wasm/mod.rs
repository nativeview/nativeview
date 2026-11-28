//! Browser `wasm32` zero-flicker SSR hydration entrypoint for `nve-docs-site`.
//!
//! Hydrates SSR-rendered HTML in-place via `WebBackend::hydrate_into`, wires real browser host
//! services (`WebClipboard`, `WebSystemEnv`, `WebThemeWatcher` via `HostServiceRegistry`),
//! integrates client-side SPA routing, asynchronously fetches binary `search.nve-idx`, drives
//! deterministic ToC scroll + passive rAF scroll-spy, and resets timed `"✓ Copied"` feedback.

mod chrome;
mod search_index;
mod toc_scroll;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nve_abi::{EventBatchBuf, FrameId, InteractionEvent, NodeId, ROOT_NODE_ID, SurfaceId};
use nve_backend_web::{HydrationReport, WebBackend};
use nve_dioxus::DioxusSurface;
use nve_docs::{DocsRoute, DocsViewport};
use nve_engine::{StoreBackend, Viewport};
use nve_router::web::{BrowserHistoryBackend, WebHistoryAdapter};
use nve_tables::tables::DebugId;
use nve_ui::ThemeMode;
use nve_web_html::{DataAttrList, HtmlDataAttrs};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::host::DocsHost;
use crate::site::embedded_compiled_site;
use chrome::{
    persist_theme_mode, remove_ssr_appearance_overrides, reset_scroll_containers,
    schedule_copy_reset, stored_theme_mode, sync_document_theme, sync_document_title,
};
use search_index::fetch_and_install_search_index;
use toc_scroll::{TocScrollSpy, initial_url_hash, scroll_to_heading_and_sync_hash};

const DOCS_SURFACE_ID: SurfaceId = SurfaceId::ROOT;

pub(super) struct DocsWebSession {
    base_path: String,
    surface: DioxusSurface,
    backend: WebBackend,
    history: WebHistoryAdapter<DocsRoute, BrowserHistoryBackend>,
    frame_id: FrameId,
    viewport: DocsViewport,
    last_route: String,
    last_anchor_seq: u64,
    last_copied_seq: u64,
    persisted_mode: ThemeMode,
    rendered_dark_mode: bool,
    hydration_report: HydrationReport,
    host: Rc<DocsHost>,
    programmatic_scroll_target: Rc<Cell<Option<i32>>>,
    self_weak: Weak<RefCell<DocsWebSession>>,
}

impl DocsWebSession {
    fn render_next_frame(&mut self) -> Result<(), String> {
        self.frame_id = self.frame_id.next();
        self.surface
            .commit_to(self.frame_id, &mut self.backend)
            .map_err(|e| format!("WebBackend commit_to failed: {e}"))?;
        Ok(())
    }

    fn find_node_by_test_id(&self, tid: &str) -> Option<NodeId> {
        let store = self.surface.store();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if id != NodeId::ROOT
                && let Some(dbg) = store.try_row::<DebugId>(id)
                && dbg.test_id() == tid
            {
                return Some(id);
            }
            stack.extend_from_slice(store.children(id));
        }
        None
    }

    fn data_attr_of(&self, id: NodeId, key: &str) -> Option<String> {
        let store = self.surface.store();
        let res = store.try_row::<HtmlDataAttrs>(id)?.entries();
        let list = store.resource::<DataAttrList>(res)?;
        let stripped = key.strip_prefix("data-").unwrap_or(key);
        list.iter()
            .find(|(k, _)| *k == key || *k == stripped)
            .map(|(_, v)| v.to_owned())
    }

    fn current_active_route(&self) -> Option<String> {
        let id = self
            .find_node_by_test_id("docs-root")
            .or_else(|| self.find_node_by_test_id("docs-article"))?;
        self.data_attr_of(id, "data-route")
    }

    pub(super) fn repaint_external(&mut self) {
        if let Err(err) = self.render_next_frame() {
            web_sys::console::error_1(&JsValue::from_str(&format!("[nve-docs-site repaint] {err}")));
        }
        self.sync_browser_chrome(false);
    }

    fn sync_browser_chrome(&mut self, push_history: bool) {
        let mode = self.host.theme_mode();
        if mode != self.persisted_mode {
            persist_theme_mode(mode);
            self.persisted_mode = mode;
        }
        let active_theme = self
            .host
            .state_handle()
            .read_with(|s| s.theme())
            .unwrap_or_else(|| self.host.theme());
        self.rendered_dark_mode = active_theme.is_dark();
        sync_document_theme(mode, &active_theme);

        let anchor_state = self
            .host
            .state_handle()
            .read_with(|s| (s.anchor_nav_seq, s.active_anchor.clone(), s.copied_code_seq));
        let (anchor_seq, active_anchor, copied_seq) =
            anchor_state.unwrap_or((self.last_anchor_seq, None, self.last_copied_seq));
        let anchor_bumped = anchor_seq != self.last_anchor_seq;

        if let Some(route) = self.current_active_route()
            && route != self.last_route
        {
            self.last_route = route.clone();
            let parsed = DocsRoute::new(&route);
            if push_history {
                self.history.sync_push(&parsed);
                if !anchor_bumped {
                    reset_scroll_containers();
                }
            }
            sync_document_title(&route, &self.base_path);
        }

        if anchor_bumped {
            self.last_anchor_seq = anchor_seq;
            if let Some(anchor) = active_anchor {
                scroll_to_heading_and_sync_hash(&anchor, true, &self.programmatic_scroll_target);
            }
        }

        if copied_seq != self.last_copied_seq {
            self.last_copied_seq = copied_seq;
            schedule_copy_reset(self.self_weak.clone(), Rc::clone(&self.host), copied_seq);
        }
    }

    /// Retargets ONLY global `Cmd+K` / `Ctrl+K` on `ROOT_NODE_ID` to `docs-root`.
    /// Real typing inside the open search dialog goes directly to the focused `<input>` via
    /// `Interaction::autofocus` + `dialog.show_modal()`.
    fn retarget_root_keydown(&self, src: &EventBatchBuf, dst: &mut EventBatchBuf) {
        dst.clear();
        let docs_root_id = self.find_node_by_test_id("docs-root");

        for ev in src.as_validated().iter() {
            if ev.node() == ROOT_NODE_ID
                && ev.interaction() == Some(InteractionEvent::KeyDown)
                && ev.has_primary_modifier()
                && ev.key().eq_ignore_ascii_case("k")
                && let Some(target) = docs_root_id
            {
                dst.push_key_down(
                    ev.surface(),
                    target,
                    ev.timestamp(),
                    ev.key(),
                    ev.code(),
                    ev.flags(),
                    ev.key_code(),
                );
                continue;
            }
            dst.push_validated(ev);
        }
    }

    fn pump_events(&mut self) -> Result<(), String> {
        let mut drained = EventBatchBuf::new();
        self.backend.drain_events(&mut drained);
        if drained.is_empty() {
            return Ok(());
        }
        let mut retargeted = EventBatchBuf::with_capacity(drained.len(), drained.bytes().len());
        self.retarget_root_keydown(&drained, &mut retargeted);
        if self.surface.dispatch_events(retargeted.as_validated()) {
            self.render_next_frame()?;
            self.sync_browser_chrome(true);
        }
        Ok(())
    }

    fn rebuild_for_route_and_viewport(
        &mut self,
        route: &str,
        viewport: DocsViewport,
    ) -> Result<(), String> {
        self.viewport = viewport;
        self.last_route = DocsRoute::new(route).as_str().to_string();
        self.backend.reset();
        self.backend.set_viewport(
            DOCS_SURFACE_ID,
            Viewport {
                width: viewport.width,
                height: viewport.height,
                scale_factor: device_pixel_ratio(),
            },
        );
        self.last_anchor_seq = 0;
        self.last_copied_seq = 0;
        self.surface = self.host.mount(
            DOCS_SURFACE_ID,
            embedded_compiled_site(),
            route,
            &self.base_path,
            viewport,
        );
        self.render_next_frame()?;
        let active_theme = self
            .host
            .state_handle()
            .read_with(|s| s.theme())
            .unwrap_or_else(|| self.host.theme());
        self.rendered_dark_mode = active_theme.is_dark();
        sync_document_theme(self.host.theme_mode(), &active_theme);
        sync_document_title(&self.last_route, &self.base_path);
        Ok(())
    }
}

/// Repaints `session` immediately when free, or schedules a 0ms retry if it is currently borrowed.
pub(super) fn schedule_session_repaint(session: Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else {
        return;
    };
    if let Ok(mut guard) = strong.try_borrow_mut() {
        guard.repaint_external();
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let retry = Closure::once_into_js(move || {
        schedule_session_repaint(session);
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(retry.unchecked_ref(), 0);
}

struct ActiveDocsApp {
    _session: Rc<RefCell<DocsWebSession>>,
    container: web_sys::Element,
    link_interceptor: Closure<dyn FnMut(web_sys::MouseEvent)>,
    resize_listener: Closure<dyn FnMut(web_sys::Event)>,
    _scroll_spy: TocScrollSpy,
}

impl Drop for ActiveDocsApp {
    fn drop(&mut self) {
        let _ = self.container.remove_event_listener_with_callback_and_bool(
            "click",
            self.link_interceptor.as_ref().unchecked_ref(),
            true,
        );
        if let Some(window) = web_sys::window() {
            let _ = window.remove_event_listener_with_callback(
                "resize",
                self.resize_listener.as_ref().unchecked_ref(),
            );
        }
    }
}

thread_local! {
    static ACTIVE_DOCS_APP: RefCell<Option<ActiveDocsApp>> = const { RefCell::new(None) };
    static REPAINT_SESSION: RefCell<Weak<RefCell<DocsWebSession>>> = const { RefCell::new(Weak::new()) };
}

/// Handle returned by [`hydrate_docs_app`] for E2E telemetry & programmatic inspection.
#[wasm_bindgen]
pub struct DocsWebController {
    session: Rc<RefCell<DocsWebSession>>,
}

#[wasm_bindgen]
impl DocsWebController {
    #[wasm_bindgen(getter)]
    pub fn hydrated(&self) -> bool {
        self.session.borrow().hydration_report.adopted_nodes > 0
    }

    #[wasm_bindgen(getter)]
    pub fn adopted_nodes(&self) -> usize {
        self.session.borrow().hydration_report.adopted_nodes as usize
    }

    #[wasm_bindgen(getter)]
    pub fn mismatches(&self) -> usize {
        self.session.borrow().hydration_report.mismatches.len()
    }

    #[wasm_bindgen(getter)]
    pub fn replaced_nodes(&self) -> usize {
        self.session.borrow().hydration_report.replaced_nodes as usize
    }

    #[wasm_bindgen(getter)]
    pub fn seeded_rules(&self) -> usize {
        self.session.borrow().hydration_report.reused_css_rules as usize
    }

    #[wasm_bindgen(getter)]
    pub fn replayed_events(&self) -> usize {
        self.session.borrow().hydration_report.replayed_events as usize
    }

    #[wasm_bindgen(getter)]
    pub fn reconciled_dirty_controls(&self) -> usize {
        self.session
            .borrow()
            .hydration_report
            .reconciled_dirty_controls as usize
    }

    #[wasm_bindgen(getter)]
    pub fn current_route(&self) -> String {
        self.session.borrow().last_route.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn dark_mode(&self) -> bool {
        self.session.borrow().rendered_dark_mode
    }

    #[wasm_bindgen(getter)]
    pub fn theme_mode(&self) -> String {
        self.session
            .borrow()
            .host
            .theme_mode()
            .as_str()
            .to_string()
    }

    #[wasm_bindgen(getter)]
    pub fn search_index_source(&self) -> String {
        self.session
            .borrow()
            .host
            .state_handle()
            .read_with(|s| s.search_index_source().as_str().to_owned())
            .unwrap_or_else(|| "embedded".to_owned())
    }

    #[wasm_bindgen(getter)]
    pub fn viewport_mode(&self) -> String {
        self.session.borrow().viewport.mode_label().to_string()
    }

    pub fn node_count(&self) -> usize {
        self.session.borrow().surface.store().stats().live_nodes
    }
}

fn install_panic_hook() {
    use std::sync::Once;
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&JsValue::from_str(&format!(
                "[nve-docs-site panic] {info}"
            )));
        }));
    });
}

fn device_pixel_ratio() -> f32 {
    web_sys::window()
        .map(|w| w.device_pixel_ratio() as f32)
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(1.0)
}

fn measure_browser_viewport(
    window: &web_sys::Window,
    container: &web_sys::Element,
) -> DocsViewport {
    let win_w = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1280.0);
    let win_h = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(800.0);
    let rect = container.get_bounding_client_rect();
    let w = if rect.width().is_finite() && rect.width() > 0.0 {
        rect.width().min(win_w) as f32
    } else {
        win_w as f32
    };
    let h = if rect.height().is_finite() && rect.height() > 0.0 {
        rect.height().max(win_h) as f32
    } else {
        win_h as f32
    };
    DocsViewport::new(w, h)
}

/// Progressively hydrate the SSR-rendered `nve-docs-site` DOM inside `#<container_id>`.
#[wasm_bindgen]
pub fn hydrate_docs_app(container_id: &str, base_path: &str) -> Result<DocsWebController, JsValue> {
    install_panic_hook();

    let window = web_sys::window().ok_or_else(|| JsValue::from_str("missing window"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("missing document"))?;
    let container = document
        .get_element_by_id(container_id)
        .ok_or_else(|| JsValue::from_str(&format!("container '#{container_id}' not found")))?;

    let actual_vp = measure_browser_viewport(&window, &container);
    let history_backend = BrowserHistoryBackend::new()
        .map_err(|e| JsValue::from_str(&format!("BrowserHistoryBackend failed: {e}")))?;
    let history =
        WebHistoryAdapter::<DocsRoute, BrowserHistoryBackend>::new(base_path, history_backend);
    let initial_route = history.initial_route().unwrap_or_else(DocsRoute::root);

    let mut backend = WebBackend::hydrate_into(container.clone());
    crate::register_web_systems(backend.table_registry_mut());
    backend.set_viewport(
        DOCS_SURFACE_ID,
        Viewport {
            width: actual_vp.width,
            height: actual_vp.height,
            scale_factor: device_pixel_ratio(),
        },
    );

    let persisted_mode = stored_theme_mode();
    let host = Rc::new(DocsHost::web(persisted_mode, true));
    let surface = host.mount(
        DOCS_SURFACE_ID,
        embedded_compiled_site(),
        initial_route.as_str(),
        base_path,
        actual_vp,
    );

    let programmatic_scroll_target = Rc::new(Cell::new(None));
    let session = Rc::new(RefCell::new(DocsWebSession {
        base_path: base_path.to_string(),
        surface,
        backend,
        history,
        frame_id: FrameId::ZERO,
        viewport: actual_vp,
        last_route: initial_route.as_str().to_string(),
        last_anchor_seq: 0,
        last_copied_seq: 0,
        persisted_mode,
        rendered_dark_mode: host.theme().is_dark(),
        hydration_report: HydrationReport::default(),
        host: Rc::clone(&host),
        programmatic_scroll_target: Rc::clone(&programmatic_scroll_target),
        self_weak: Weak::new(),
    }));
    session.borrow_mut().self_weak = Rc::downgrade(&session);

    // Wire WebThemeWatcher repaint callback through a thread-local Weak session slot (zero unsafe).
    REPAINT_SESSION.with(|slot| *slot.borrow_mut() = Rc::downgrade(&session));
    host.set_on_theme_change(|| {
        REPAINT_SESSION.with(|slot| schedule_session_repaint(slot.borrow().clone()));
    });

    // Wire reactive event callback from WebBackend's RootEventDelegator into DioxusSurface.
    let session_events = Rc::downgrade(&session);
    session
        .borrow_mut()
        .backend
        .set_on_event(move || {
            if let Some(session_events) = session_events.upgrade()
                && let Ok(mut guard) = session_events.try_borrow_mut()
                && let Err(err) = guard.pump_events()
            {
                web_sys::console::error_1(&JsValue::from_str(&format!("[nve-docs-site] {err}")));
            }
        });

    // Frame 0 zero-CLS hydration + pre-hydration event replay.
    {
        let mut guard = session.borrow_mut();
        guard
            .render_next_frame()
            .map_err(|e| JsValue::from_str(&e))?;
        guard.hydration_report = guard.backend.hydration_report().clone();
        remove_ssr_appearance_overrides();
        guard.sync_browser_chrome(false);
        guard.pump_events().map_err(|e| JsValue::from_str(&e))?;
    }

    // Honor any initial `#hash` fragment on deep-linked docs URLs.
    if let Some(hash) = initial_url_hash() {
        let _ = host.state_handle().set_scroll_spy_anchor(Some(hash.clone()));
        scroll_to_heading_and_sync_hash(&hash, false, &programmatic_scroll_target);
        schedule_session_repaint(Rc::downgrade(&session));
    }

    // Fetch binary `search.nve-idx` asynchronously and install it with checksum validation.
    fetch_and_install_search_index(base_path, Rc::clone(&host), Rc::downgrade(&session));

    // Intercept same-origin internal `<a href>` clicks so Dioxus navigates via pushState.
    let session_links = Rc::downgrade(&session);
    let link_interceptor = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(
        move |ev: web_sys::MouseEvent| {
            let Some(session_links) = session_links.upgrade() else {
                return;
            };
            let Some(target_el) = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .or_else(|| {
                    ev.target()
                        .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                        .and_then(|n| n.parent_element())
                })
            else {
                return;
            };
            let Ok(Some(anchor)) = target_el.closest("a[href]") else {
                return;
            };
            let Some(href) = anchor.get_attribute("href") else {
                return;
            };
            if anchor.get_attribute("data-nve-hard-nav").as_deref() == Some("true") {
                return;
            }
            let link_target = anchor.get_attribute("target");
            let intercepted = session_links
                .borrow()
                .history
                .should_intercept_link_click(
                    &href,
                    ev.ctrl_key(),
                    ev.meta_key(),
                    ev.shift_key(),
                    ev.alt_key(),
                    ev.button(),
                    link_target.as_deref(),
                );
            if let Some(route) = intercepted
                && !route.as_str().starts_with("/examples/")
            {
                ev.prevent_default();
            }
        },
    );
    let _ = container.add_event_listener_with_callback_and_bool(
        "click",
        link_interceptor.as_ref().unchecked_ref(),
        true,
    );

    // Register browser Back/Forward `popstate` handler.
    let session_pop = Rc::downgrade(&session);
    {
        let mut guard = session.borrow_mut();
        let _ = guard.history.backend_mut().register_popstate(move || {
            if let Some(session_pop) = session_pop.upgrade()
                && let Ok(mut s) = session_pop.try_borrow_mut()
                && let Some(route) = s.history.initial_route()
                && route.as_str() != s.last_route
            {
                let vp = s.viewport;
                if let Err(err) = s.rebuild_for_route_and_viewport(route.as_str(), vp) {
                    web_sys::console::error_1(&JsValue::from_str(&format!(
                        "[nve-docs-site popstate] {err}"
                    )));
                }
            }
        });
    }

    // Register responsive viewport resize handler (CSS `@media` adapts layout with zero rebuilds).
    let session_resize = Rc::downgrade(&session);
    let container_resize = container.clone();
    let resize_listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        if let Some(win) = web_sys::window()
            && let Some(session_resize) = session_resize.upgrade()
            && let Ok(mut s) = session_resize.try_borrow_mut()
        {
            let next_vp = measure_browser_viewport(&win, &container_resize);
            if next_vp != s.viewport {
                s.viewport = next_vp;
                s.backend.set_viewport(
                    DOCS_SURFACE_ID,
                    Viewport {
                        width: next_vp.width,
                        height: next_vp.height,
                        scale_factor: device_pixel_ratio(),
                    },
                );
            }
        }
    });
    let _ = window.add_event_listener_with_callback(
        "resize",
        resize_listener.as_ref().unchecked_ref(),
    );

    let scroll_spy = TocScrollSpy::install(
        &container,
        Rc::clone(&host),
        Rc::downgrade(&session),
        programmatic_scroll_target,
    );

    ACTIVE_DOCS_APP.with(|slot| {
        *slot.borrow_mut() = Some(ActiveDocsApp {
            _session: Rc::clone(&session),
            container,
            link_interceptor,
            resize_listener,
            _scroll_spy: scroll_spy,
        });
    });

    Ok(DocsWebController { session })
}
