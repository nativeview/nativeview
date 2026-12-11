//! Browser `wasm32` zero-flicker SSR hydration entrypoint for `nativeview-docs-site`.
//!
//! Hydrates SSR-rendered HTML in-place via `WebBackend::hydrate_into`, wires real browser host
//! services (`WebClipboard`, `WebSystemEnv` and its live theme events via `HostServiceRegistry`),
//! integrates client-side SPA routing, asynchronously fetches binary `search.nv-idx`, feeds DOM
//! heading geometry into `nativeview-docs`'s cross-platform Rust scroll-spy, and drives
//! `ReactiveSurface::poll_work` for cross-platform `nativeview-timer` tasks.

mod chrome;
mod direct;
pub(crate) mod inspector;
mod search_index;
mod toc_scroll;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::task::{Wake, Waker};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{HydrationReport, WebBackend};
use nativeview_docs::{DocsLanguage, DocsRoute, DocsViewport, SearchIndexSource};
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_interop::traits::reactive::use_trait_store;
use nativeview_interop::traits::TextScale;
use nativeview_router::web::{BrowserHistoryBackend, WebHistoryAdapter};
use nativeview_tables::TestIdExt;
use nativeview_ui::ThemeMode;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::host::DocsHost;
use crate::site::embedded_compiled_site;
use direct::DocsDirectHost;
use chrome::{
    device_pixel_ratio, install_panic_hook, measure_browser_viewport, persist_language,
    persist_theme_mode, remove_ssr_appearance_overrides, stored_language, stored_theme_mode,
    sync_document_theme, sync_document_title,
};
use search_index::{fetch_and_install_api_index, fetch_and_install_search_index};
use toc_scroll::{
    adopt_browser_history, history_entry_key, initial_url_hash, measure_dom_scroll_spy_metrics,
    stamp_history_entry, sync_url_hash,
};

const DOCS_SURFACE_ID: SurfaceId = SurfaceId::ROOT;
const MAX_ASYNC_POLL_STEPS: usize = 16;

struct DocsSessionWaker;

impl Wake for DocsSessionWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        REPAINT_SESSION.with(|slot| schedule_session_pump(slot.borrow().clone()));
    }
}

/// Pumps the live session when its Direct-FFI host queues work or a shared signal changes.
fn wake_live_session() {
    REPAINT_SESSION.with(|slot| schedule_session_pump(slot.borrow().clone()));
}

/// Mounts the docs app at `route` with a fresh Direct-FFI host bound to it.
fn mount_app(
    host: &DocsHost,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> (ReactiveRuntimeApp, DocsDirectHost) {
    let direct = DocsDirectHost::new(Arc::new(wake_live_session));
    let surface = host.mount(DOCS_SURFACE_ID, embedded_compiled_site(), route, base_path, viewport);
    let mut app = ReactiveRuntimeApp::new(surface);
    app.set_wake_sink(Arc::new(wake_live_session));
    let _ = app.bind_direct_host_sync(Some(direct.env()));
    (app, direct)
}

pub(super) struct DocsWebSession {
    base_path: String,
    /// Declared before `direct`: the app unbinds (cancelling its host slots) before the host that
    /// backs them tears down.
    app: ReactiveRuntimeApp,
    direct: DocsDirectHost,
    backend: WebBackend,
    history: WebHistoryAdapter<DocsRoute, BrowserHistoryBackend>,
    frame_id: FrameId,
    viewport: DocsViewport,
    last_route: String,
    last_anchor_seq: u64,
    search_fetch_in_flight: Rc<Cell<bool>>,
    persisted_mode: ThemeMode,
    persisted_language: DocsLanguage,
    rendered_dark_mode: bool,
    hydration_report: HydrationReport,
    host: Rc<DocsHost>,
    waker: Waker,
    self_weak: Weak<RefCell<DocsWebSession>>,
}

impl DocsWebSession {
    fn render_next_frame(&mut self) -> Result<(), String> {
        self.frame_id = self.frame_id.next();
        self.app
            .commit_to(self.frame_id, &mut self.backend)
            .map_err(|e| format!("WebBackend commit_to failed: {e}"))?;
        Ok(())
    }

    fn data_attr_of(&self, id: NodeId, key: &str) -> Option<String> {
        let store = self.app.surface().store();
        let res = store.try_row::<HtmlDataAttrs>(id)?.entries();
        let list = store.resource::<DataAttrList>(res)?;
        let stripped = key.strip_prefix("data-").unwrap_or(key);
        list.iter()
            .find(|(k, _)| *k == key || *k == stripped)
            .map(|(_, v)| v.to_owned())
    }

    fn current_active_route(&self) -> Option<String> {
        let store = self.app.surface().store();
        let id = store
            .find_by_test_id("docs-root")
            .or_else(|| store.find_by_test_id("docs-article"))?;
        self.data_attr_of(id, "data-route")
    }

    pub(super) fn repaint_external(&mut self) {
        if let Some(scale) = self.host.state_handle().read_with(|s| s.text_scale) {
            self.app.surface().run_in_runtime(|| {
                if let Some(store) = use_trait_store() {
                    let _ = store.set::<TextScale>(scale);
                }
            });
        }
        let _ = self.pump_async_work();
        if let Err(err) = self.render_next_frame() {
            web_sys::console::error_1(&JsValue::from_str(&format!("[nativeview-docs-site repaint] {err}")));
        }
        self.sync_browser_chrome(false);
    }

    /// Delivers Direct-FFI completions/events, then polls ready tasks and shared-signal drains.
    fn pump_async_work(&mut self) -> bool {
        let mut any_ready = self.direct.drain(&mut self.app);
        for _ in 0..MAX_ASYNC_POLL_STEPS {
            if !self.app.poll_work(&self.waker) {
                break;
            }
            any_ready = true;
        }
        any_ready
    }

    fn sync_dom_scroll_spy_metrics(&mut self) -> Result<(), String> {
        if let Some((viewport_h, headings)) = measure_dom_scroll_spy_metrics()
            && self.host.state_handle().set_scroll_spy_layout(viewport_h, headings)
        {
            self.render_next_frame()?;
        }
        Ok(())
    }

    fn sync_browser_chrome(&mut self, push_history: bool) {
        let mode = self.host.theme_mode();
        if mode != self.persisted_mode {
            persist_theme_mode(mode);
            self.persisted_mode = mode;
        }
        let language = self.host.language();
        if language != self.persisted_language {
            persist_language(language);
            self.persisted_language = language;
        }
        let active_theme = self
            .host
            .state_handle()
            .read_with(|s| s.theme())
            .unwrap_or_else(|| self.host.theme());
        self.rendered_dark_mode = active_theme.is_dark();
        sync_document_theme(mode, &active_theme);

        let snap_state = self.host.state_handle().read_with(|s| {
            (
                s.anchor_nav_seq,
                s.active_anchor.clone(),
                s.search_open,
                s.search_index_source(),
            )
        });
        let (anchor_seq, active_anchor, search_open, search_source) = snap_state.unwrap_or((
            self.last_anchor_seq,
            None,
            false,
            SearchIndexSource::Embedded,
        ));
        let anchor_bumped = anchor_seq != self.last_anchor_seq;

        let mut route_changed = false;
        if let Some(route) = self.current_active_route()
            && route != self.last_route
        {
            route_changed = true;
            self.last_route = route.clone();
            let parsed = DocsRoute::new(&route);
            if push_history && self.history.sync_push(&parsed)
                && let Some(key) = self.host.state_handle().read_with(|s| s.history_entry())
            {
                stamp_history_entry(key);
            }
            sync_document_title(&route, &self.base_path);
        }

        if route_changed {
            let _ = self.sync_dom_scroll_spy_metrics();
        }

        if anchor_bumped {
            self.last_anchor_seq = anchor_seq;
            if let Some(anchor) = active_anchor {
                sync_url_hash(&anchor);
            }
        }

        if search_open
            && search_source != SearchIndexSource::BinaryFetched
            && !self.search_fetch_in_flight.get()
        {
            fetch_and_install_search_index(
                &self.base_path,
                Rc::downgrade(&self.host),
                self.self_weak.clone(),
                Rc::clone(&self.search_fetch_in_flight),
            );
        }
    }

    fn pump_events(&mut self) -> Result<(), String> {
        let mut drained = EventBatchBuf::new();
        self.backend.drain_events(&mut drained);
        if drained.is_empty() {
            return Ok(());
        }
        let changed = self.app.dispatch_events(drained.as_validated());
        self.backend.report_key_outcome(self.app.take_key_outcome());
        let async_ready = self.pump_async_work();
        if changed || async_ready {
            self.render_next_frame()?;
            self.sync_browser_chrome(true);
            if self.pump_async_work() {
                self.render_next_frame()?;
                self.sync_browser_chrome(false);
            }
        }
        Ok(())
    }

    /// Browser Back / Forward: shows the entry's route in the mounted surface and restores the
    /// scroll offset it was left at (`DocsAppState::restore_history_entry`), without pushing.
    fn restore_history_entry(&mut self) -> Result<(), String> {
        let Some((route, anchor)) = self.history.initial_route_with_anchor() else {
            return Ok(());
        };
        let entry = history_entry_key();
        let key = self.host.state_handle().write_with(|s| {
            s.restore_history_entry(route, entry, anchor);
            s.history_entry()
        });
        // An entry the docs never stamped (native `#fragment` navigation) got a fresh key.
        if entry.is_none()
            && let Some(key) = key
        {
            stamp_history_entry(key);
        }
        self.render_next_frame()?;
        let _ = self.pump_async_work();
        self.sync_browser_chrome(false);
        Ok(())
    }
}

fn schedule_session_retry(session: Weak<RefCell<DocsWebSession>>, f: fn(Weak<RefCell<DocsWebSession>>)) {
    if let Some(window) = web_sys::window() {
        let retry = Closure::once_into_js(move || f(session));
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(retry.unchecked_ref(), 0);
    }
}

/// Polls ready async tasks (such as `nativeview-timer` copy-reset timers) and repaints if dirty.
fn schedule_session_pump(session: Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    if let Ok(mut guard) = strong.try_borrow_mut() {
        if guard.pump_async_work() {
            if let Err(err) = guard.render_next_frame() {
                web_sys::console::error_1(&JsValue::from_str(&format!("[nativeview-docs-site async pump] {err}")));
            }
            guard.sync_browser_chrome(false);
        }
        return;
    }
    schedule_session_retry(session, schedule_session_pump);
}

/// Repaints `session` immediately when free, or schedules a 0ms retry if it is currently borrowed.
pub(super) fn schedule_session_repaint(session: Weak<RefCell<DocsWebSession>>) {
    let Some(strong) = session.upgrade() else { return };
    if let Ok(mut guard) = strong.try_borrow_mut() {
        guard.repaint_external();
        return;
    }
    schedule_session_retry(session, schedule_session_repaint);
}

struct ActiveDocsApp {
    _session: Rc<RefCell<DocsWebSession>>,
    container: web_sys::Element,
    link_interceptor: Closure<dyn FnMut(web_sys::MouseEvent)>,
    resize_listener: Closure<dyn FnMut(web_sys::Event)>,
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
        self.session.borrow().app.surface().store().stats().live_nodes
    }
}

/// Progressively hydrate the SSR-rendered `nativeview-docs-site` DOM inside `#<container_id>`.
#[wasm_bindgen]
pub fn hydrate_docs_app(
    container_id: &str,
    base_path: &str,
    island_srcs: Option<String>,
) -> Result<DocsWebController, JsValue> {
    install_panic_hook();
    if let Some(ref srcs) = island_srcs {
        crate::landing::island_page::parse_and_set_island_srcs(srcs);
    }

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
    let _ = nativeview_shortcuts_web::install_shortcuts_web(&mut backend);
    nativeview_motion_web::waapi_value::install_motion_value_driver(
        nativeview_motion::MotionValues::global(),
        Some(container.clone()),
    );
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
    // The SSR markup shows the default language; the stored one is applied after Frame 0
    // hydrates so language-aware snippets adopt the server DOM before switching.
    let persisted_language = stored_language();
    let (app, direct) = mount_app(&host, initial_route.as_str(), base_path, actual_vp);

    let search_fetch_in_flight = Rc::new(Cell::new(false));
    let waker = Waker::from(Arc::new(DocsSessionWaker));
    let session = Rc::new(RefCell::new(DocsWebSession {
        base_path: base_path.to_string(),
        app,
        direct,
        backend,
        history,
        frame_id: FrameId::ZERO,
        viewport: actual_vp,
        last_route: initial_route.as_str().to_string(),
        last_anchor_seq: 0,
        search_fetch_in_flight: Rc::clone(&search_fetch_in_flight),
        persisted_mode,
        persisted_language,
        rendered_dark_mode: host.theme().is_dark(),
        hydration_report: HydrationReport::default(),
        host: Rc::clone(&host),
        waker,
        self_weak: Weak::new(),
    }));
    session.borrow_mut().self_weak = Rc::downgrade(&session);

    // Wire the live-theme repaint callback through a thread-local Weak session slot (zero unsafe).
    REPAINT_SESSION.with(|slot| *slot.borrow_mut() = Rc::downgrade(&session));
    host.set_on_theme_change(|| {
        REPAINT_SESSION.with(|slot| schedule_session_repaint(slot.borrow().clone()));
    });

    inspector::install(&session, &window, &container);

    // Wire reactive event callback from WebBackend's RootEventDelegator into ReactiveSurface.
    let session_events = Rc::downgrade(&session);
    session
        .borrow_mut()
        .backend
        .set_on_event(move || {
            if let Some(session_events) = session_events.upgrade()
                && let Ok(mut guard) = session_events.try_borrow_mut()
                && let Err(err) = guard.pump_events()
            {
                web_sys::console::error_1(&JsValue::from_str(&format!("[nativeview-docs-site] {err}")));
            }
        });

    // Frame 0 zero-CLS hydration + pre-hydration event replay.
    {
        let mut guard = session.borrow_mut();
        guard
            .render_next_frame()
            .map_err(|e| JsValue::from_str(&e))?;
        guard.hydration_report = guard.backend.hydration_report().clone();
        // An `/sdks/<language>` page selected its own language; elsewhere restore the reader's.
        let on_sdk_page = host
            .state_handle()
            .read_with(|s| {
                s.config.content_route_for(s.active_route.as_str()).and_then(|r| DocsLanguage::for_sdk_route(&r))
            })
            .flatten()
            .is_some();
        if !on_sdk_page && persisted_language != host.language() {
            let _ = host.state_handle().write_with(|s| s.set_language(persisted_language));
            schedule_session_repaint(Rc::downgrade(&session));
        }
        remove_ssr_appearance_overrides();
        guard.sync_browser_chrome(false);
        guard.sync_dom_scroll_spy_metrics().map_err(|e| JsValue::from_str(&e))?;
        guard.pump_events().map_err(|e| JsValue::from_str(&e))?;
        let _ = guard.pump_async_work();
    }

    adopt_browser_history(host.state_handle());

    // Honor any initial `#hash` fragment on deep-linked docs URLs via Rust's scroll-spy state.
    if let Some(hash) = initial_url_hash() {
        let _ = host.state_handle().navigate_to_anchor(hash);
        schedule_session_repaint(Rc::downgrade(&session));
    }

    // Fetch binary `search.nv-idx` and optional `api.nv-api` asynchronously.
    fetch_and_install_search_index(
        base_path,
        Rc::downgrade(&host),
        Rc::downgrade(&session),
        search_fetch_in_flight,
    );
    fetch_and_install_api_index(base_path, Rc::downgrade(&host), Rc::downgrade(&session));

    // Intercept same-origin internal `<a href>` clicks so the reactive router navigates via pushState.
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
            if anchor.get_attribute("data-nv-hard-nav").as_deref() == Some("true")
                || anchor.has_attribute("download")
            {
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
            if intercepted.is_some() {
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
                && let Err(err) = s.restore_history_entry()
            {
                web_sys::console::error_1(&JsValue::from_str(&format!(
                    "[nativeview-docs-site popstate] {err}"
                )));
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
                s.host.state_handle().set_viewport(next_vp.width, next_vp.height);
                s.backend.set_viewport(
                    DOCS_SURFACE_ID,
                    Viewport {
                        width: next_vp.width,
                        height: next_vp.height,
                        scale_factor: device_pixel_ratio(),
                    },
                );
                let _ = s.sync_dom_scroll_spy_metrics();
            }
        }
    });
    let _ = window.add_event_listener_with_callback(
        "resize",
        resize_listener.as_ref().unchecked_ref(),
    );

    ACTIVE_DOCS_APP.with(|slot| {
        *slot.borrow_mut() = Some(ActiveDocsApp {
            _session: Rc::clone(&session),
            container,
            link_interceptor,
            resize_listener,
        });
    });

    Ok(DocsWebController { session })
}
