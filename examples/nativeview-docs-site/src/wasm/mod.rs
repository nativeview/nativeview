//! Browser `wasm32` zero-flicker SSR hydration entrypoint for `nativeview-docs-site`.
//!
//! Hydrates SSR-rendered HTML in-place via `WebBackend::hydrate_into`, wires real browser host
//! services (`WebClipboard`, `WebSystemEnv` and its live theme events via `HostServiceRegistry`),
//! integrates client-side SPA routing, mounts against the same `api.nv-api` SSR rendered with
//! (fetched by the bootstrap script before hydration), asynchronously fetches binary
//! `search.nv-idx`, feeds DOM
//! heading geometry into `nativeview-docs`'s cross-platform Rust scroll-spy, and drives
//! `ReactiveSurface::poll_work` for cross-platform `nativeview-timer` tasks.

mod chrome;
mod direct;
mod events;
pub(crate) mod inspector;
mod pump;
mod search_index;
mod toc_scroll;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::task::Waker;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{HydrationReport, WebBackend};
use nativeview_docs::{DemoManifest, DocsLanguage, DocsRoute, DocsViewport, SearchIndexSource};
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_mdx::ApiIndex;
use nativeview_interop::traits::reactive::use_trait_store;
use nativeview_interop::traits::TextScale;
use nativeview_router::web::{BrowserHistoryBackend, HistoryBackend, WebHistoryAdapter};
use nativeview_tables::TestIdExt;
use nativeview_ui::ThemeMode;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
use wasm_bindgen::prelude::*;

use crate::host::DocsHost;
use crate::site::embedded_compiled_site;
use direct::DocsDirectHost;
use pump::{DocsSessionWaker, REPAINT_SESSION, schedule_session_repaint, schedule_session_retry, wake_live_session};
use chrome::{
    device_pixel_ratio, install_panic_hook, measure_browser_viewport, persist_language,
    persist_theme_mode, remove_ssr_appearance_overrides, stored_language, stored_theme_mode,
    sync_document_theme, sync_document_title,
};
use search_index::{
    fetch_and_install_api_index, fetch_and_install_search_index, fetch_and_merge_api_crate_shard,
};
use toc_scroll::{initial_url_hash, measure_dom_scroll_spy_metrics, sync_url_hash};

const DOCS_SURFACE_ID: SurfaceId = SurfaceId::ROOT;
const MAX_ASYNC_POLL_STEPS: usize = 16;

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
    search_fetch_unavailable: Rc<Cell<bool>>,
    api_fetch_in_flight: Rc<Cell<bool>>,
    api_fetch_unavailable: Rc<Cell<bool>>,
    api_shards_in_flight: Rc<RefCell<HashSet<String>>>,
    api_shards_loaded: Rc<RefCell<HashSet<String>>>,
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

    /// Delivers Direct-FFI completions/events and polls ready tasks and shared-signal drains,
    /// until neither has more (an answer may start the next request, a task the next answer).
    fn pump_async_work(&mut self) -> bool {
        let mut any_ready = false;
        for _ in 0..MAX_ASYNC_POLL_STEPS {
            let delivered = self.direct.drain(&mut self.app);
            let polled = self.app.poll_work(&self.waker);
            if !delivered && !polled {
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
            if push_history
                && let Some(entry_id) = self.host.state_handle().read_with(|s| s.history_entry())
            {
                let href = self.history.href_for(&parsed);
                self.history
                    .backend_mut()
                    .push_state_with_entry_id(&href, entry_id);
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
            && !self.search_fetch_unavailable.get()
        {
            fetch_and_install_search_index(
                &self.base_path,
                Rc::downgrade(&self.host),
                self.self_weak.clone(),
                Rc::clone(&self.search_fetch_in_flight),
                Rc::clone(&self.search_fetch_unavailable),
            );
        }

        if self.host.api_index().is_none()
            && !self.api_fetch_in_flight.get()
            && !self.api_fetch_unavailable.get()
            && (route_needs_api_index(&self.last_route) || search_open)
        {
            fetch_and_install_api_index(
                &self.base_path,
                Rc::downgrade(&self.host),
                self.self_weak.clone(),
                Rc::clone(&self.api_fetch_in_flight),
                Rc::clone(&self.api_fetch_unavailable),
            );
        }

        if self.host.api_index().is_some()
            && let Some(crate_name) = api_crate_for_route(&self.last_route)
        {
            fetch_and_merge_api_crate_shard(
                &self.base_path,
                crate_name,
                Rc::downgrade(&self.host),
                self.self_weak.clone(),
                Rc::clone(&self.api_shards_in_flight),
                Rc::clone(&self.api_shards_loaded),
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
        let entry = self.history.backend().current_entry_id();
        let key = self.host.state_handle().write_with(|s| {
            s.restore_history_entry(route, entry, anchor);
            s.history_entry()
        });
        if entry.is_none()
            && let Some(key) = key
        {
            let href = self.history.backend().current_href();
            self.history
                .backend_mut()
                .replace_state_with_entry_id(&href, key);
        }
        self.render_next_frame()?;
        let _ = self.pump_async_work();
        self.sync_browser_chrome(false);
        Ok(())
    }
}

struct ActiveDocsApp {
    _session: Rc<RefCell<DocsWebSession>>,
    _listeners: events::DocsListeners,
}

thread_local! {
    static ACTIVE_DOCS_APP: RefCell<Option<ActiveDocsApp>> = const { RefCell::new(None) };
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

/// Decodes the `api.nv-api` bytes the bootstrap fetched; `None` (no file, or a corrupt one)
/// mounts without API links, as SSR did when the build had no index.
fn decode_api_index(bytes: Option<Vec<u8>>) -> Option<Arc<ApiIndex>> {
    match ApiIndex::decode(&bytes?) {
        Ok(index) => Some(Arc::new(index)),
        Err(err) => {
            web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site] api.nv-api: {err}")));
            None
        }
    }
}

fn decode_demo_manifest(raw: Option<String>) -> Option<Arc<DemoManifest>> {
    let json = raw?;
    let trimmed = json.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        return None;
    }
    match DemoManifest::from_json(trimmed) {
        Ok(manifest) if !manifest.is_empty() => Some(Arc::new(manifest)),
        Ok(_) => None,
        Err(err) => {
            web_sys::console::warn_1(&JsValue::from_str(&format!(
                "[nativeview-docs-site] demos manifest: {err}"
            )));
            None
        }
    }
}

/// Progressively hydrate the SSR-rendered `nativeview-docs-site` DOM inside `#<container_id>`.
///
/// `api_index` is the site's slim `api-manifest.nv-api` (`undefined` when it has none): SSR
/// rendered API links from it, so Frame 0 must mount with the same index to adopt them. On
/// `/docs/api/<crate>/**` routes, `api_shard` carries the preloaded `api/<crate>.nv-api` shard
/// merged into `api_index` before Frame 0 so API pages hydrate with zero mismatches.
/// `demos_manifest` is the inline JSON from `window.__NV_DEMOS_MANIFEST__` (when built with
/// `--demos-dir`).
#[wasm_bindgen]
pub fn hydrate_docs_app(
    container_id: &str,
    base_path: &str,
    island_srcs: Option<String>,
    api_index: Option<Vec<u8>>,
    demos_manifest: Option<String>,
    api_shard: Option<Vec<u8>>,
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

    // Frame 0 mounts in the state SSR rendered (System theme mode, default language) so it adopts
    // the server DOM node for node; the reader's stored mode and language are applied right after
    // it, in the same task (no paint in between).
    let persisted_mode = stored_theme_mode();
    let persisted_language = stored_language();
    let mut host = DocsHost::web(ThemeMode::System, true);
    let mut initial_loaded_shards = HashSet::new();
    let decoded_shard = decode_api_index(api_shard);
    if let Some(ref shard) = decoded_shard {
        for krate in &shard.crates {
            initial_loaded_shards.insert(krate.name.clone());
        }
    }
    if let Some(index) = match (decode_api_index(api_index), decoded_shard) {
        (Some(base), Some(shard)) => Some(Arc::new(base.merge_crate_shard(&shard))),
        (Some(base), None) => Some(base),
        (None, Some(shard)) => Some(shard),
        (None, None) => None,
    } {
        host = host.with_api_index(index);
    }
    if let Some(manifest) = decode_demo_manifest(demos_manifest) {
        host = host.with_demo_manifest(manifest);
    }
    let host = Rc::new(host);
    let (app, direct) = mount_app(&host, initial_route.as_str(), base_path, actual_vp);

    let search_fetch_in_flight = Rc::new(Cell::new(false));
    let search_fetch_unavailable = Rc::new(Cell::new(false));
    let api_fetch_in_flight = Rc::new(Cell::new(false));
    let api_fetch_unavailable = Rc::new(Cell::new(false));
    let api_shards_in_flight = Rc::new(RefCell::new(HashSet::new()));
    let api_shards_loaded = Rc::new(RefCell::new(initial_loaded_shards));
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
        search_fetch_in_flight,
        search_fetch_unavailable,
        api_fetch_in_flight,
        api_fetch_unavailable,
        api_shards_in_flight,
        api_shards_loaded,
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
        let restore = host
            .state_handle()
            .write_with(|s| {
                let on_sdk_page = s
                    .config
                    .content_route_for(s.active_route.as_str())
                    .and_then(|r| DocsLanguage::for_sdk_route(&r))
                    .is_some();
                let language = !on_sdk_page && s.language() != persisted_language;
                let mode = s.theme_mode() != persisted_mode;
                if language {
                    s.set_language(persisted_language);
                }
                if mode {
                    s.set_theme_mode(persisted_mode);
                }
                language || mode
            })
            .unwrap_or(false);
        if restore {
            guard.render_next_frame().map_err(|e| JsValue::from_str(&e))?;
        }
        remove_ssr_appearance_overrides();
        guard.sync_browser_chrome(false);
        guard.sync_dom_scroll_spy_metrics().map_err(|e| JsValue::from_str(&e))?;
        guard.pump_events().map_err(|e| JsValue::from_str(&e))?;
        let _ = guard.pump_async_work();
        if let Some(entry_id) = host.state_handle().read_with(|s| s.history_entry()) {
            let href = guard.history.backend().current_href();
            guard
                .history
                .backend_mut()
                .replace_state_with_entry_id(&href, entry_id);
        }
    }

    // Honor any initial `#hash` fragment on deep-linked docs URLs via Rust's scroll-spy state.
    if let Some(hash) = initial_url_hash() {
        let _ = host.state_handle().navigate_to_anchor(hash);
        schedule_session_repaint(Rc::downgrade(&session));
    }

    // Honor `?search=1` (used when clicking Search from standalone island pages) and strip it
    // from the URL so reloads do not re-open the modal.
    if consume_initial_search_query_param(&window) {
        let _ = host.state_handle().write_with(|s| s.open_search());
        schedule_session_repaint(Rc::downgrade(&session));
    }

    let listeners = events::install(&session, &window, &container);
    ACTIVE_DOCS_APP.with(|slot| {
        *slot.borrow_mut() = Some(ActiveDocsApp { _session: Rc::clone(&session), _listeners: listeners });
    });

    Ok(DocsWebController { session })
}

fn consume_initial_search_query_param(window: &web_sys::Window) -> bool {
    let Ok(search) = window.location().search() else {
        return false;
    };
    let mut found = false;
    let mut remaining = Vec::new();
    for pair in search.trim_start_matches('?').split('&').filter(|p| !p.is_empty()) {
        if pair == "search=1" || pair == "search=true" {
            found = true;
        } else {
            remaining.push(pair);
        }
    }
    if !found {
        return false;
    }
    if let (Ok(pathname), Ok(hash), Ok(history)) = (
        window.location().pathname(),
        window.location().hash(),
        window.history(),
    ) {
        let mut clean = pathname;
        if !remaining.is_empty() {
            clean.push('?');
            clean.push_str(&remaining.join("&"));
        }
        clean.push_str(&hash);
        let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&clean));
    }
    true
}

/// Returns `true` for `/docs` and `/docs/**` routes that render API reference pages or inline
/// API symbol links from `api-manifest.nv-api`.
fn route_needs_api_index(route: &str) -> bool {
    let trimmed = route.trim().trim_end_matches('/');
    let prefix = crate::site::DOCS_ROUTE_PREFIX.trim_end_matches('/');
    trimmed == prefix
        || trimmed
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Extracts `<crate>` from `/docs/api/<crate>` or `/docs/api/<crate>/...` routes so the browser
/// can lazily fetch and merge `api/<crate>.nv-api`.
fn api_crate_for_route(route: &str) -> Option<&str> {
    let trimmed = route.trim().trim_end_matches('/');
    let prefix = crate::site::DOCS_ROUTE_PREFIX.trim_end_matches('/');
    let after_docs = trimmed.strip_prefix(prefix)?;
    let after_api = after_docs.strip_prefix("/api/")?;
    let crate_seg = after_api.split('/').next()?;
    (!crate_seg.is_empty()).then_some(crate_seg)
}
