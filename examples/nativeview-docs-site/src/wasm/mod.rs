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
mod controller;
mod direct;
mod events;
pub(crate) mod inspector;
mod pump;
mod remote;
mod search_index;
mod toc_scroll;

pub use controller::DocsWebController;
pub(crate) use pump::schedule_in_session_and_repaint;

/// Attaches `on_ok` and `on_err` callbacks to a JS `Promise` via `Reflect::get("then")`.
pub(super) fn promise_then2(promise: &js_sys::Promise, on_ok: &JsValue, on_err: &JsValue) {
    if let Ok(then_val) = js_sys::Reflect::get(promise, &JsValue::from_str("then"))
        && let Ok(then_fn) = then_val.dyn_into::<js_sys::Function>()
    {
        let _ = then_fn.call2(promise, on_ok, on_err);
    }
}

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::task::Waker;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::events::AppAnswer;
use nativeview_backend_web::{HydrationReport, WebBackend};
use nativeview_docs::{DocsLanguage, DocsRoute, DocsViewport, SearchIndexSource};
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_mdx::{ApiIndex, CompiledPage, CompiledSite, NavManifest};
use nativeview_interop::traits::reactive::use_trait_store;
use nativeview_interop::traits::TextScale;
use nativeview_router::HistoryMode;
use nativeview_router::web::{BrowserHistoryBackend, HistoryBackend, WebHistoryAdapter};
use nativeview_tables::TestIdExt;
use nativeview_ui::ThemeMode;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
use wasm_bindgen::prelude::*;

use crate::host::DocsHost;
use crate::site::remote_compiled_site;
use direct::DocsDirectHost;
use pump::{
    DocsSessionWaker, REPAINT_SESSION, now_ms, schedule_frame_tick, schedule_session_repaint,
    schedule_session_retry, wake_live_session,
};
use remote::{DataAssetPaths, parse_data_srcs, sync_remote_assets};
use chrome::{
    device_pixel_ratio, install_panic_hook, measure_browser_viewport, persist_language,
    persist_theme_mode, remove_ssr_appearance_overrides, stored_language, stored_theme_mode,
    sync_document_theme, sync_document_title,
};
use search_index::{
    api_crate_for_route, consume_initial_search_query_param, fetch_and_install_api_index,
    fetch_and_install_search_index, fetch_and_merge_api_crate_shard, route_needs_api_index,
};
use toc_scroll::{initial_url_hash, measure_dom_scroll_spy_metrics, sync_url_hash};

const DOCS_SURFACE_ID: SurfaceId = SurfaceId::ROOT;
const MAX_ASYNC_POLL_STEPS: usize = 16;

/// Mounts the docs app at `route` with a fresh Direct-FFI host bound to it and `backend`'s host
/// environment reported before its first frame (controls choose native or drawn at mount).
fn mount_app(
    host: &DocsHost,
    backend: &WebBackend,
    site: Arc<CompiledSite>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> (ReactiveRuntimeApp, DocsDirectHost) {
    let direct = DocsDirectHost::new(Arc::new(wake_live_session));
    let surface = host.mount_eager(DOCS_SURFACE_ID, site, route, base_path, viewport);
    let mut app = ReactiveRuntimeApp::new(surface);
    let _ = app.dispatch_host_events(&crate::web_systems::docs_host_environment_batch(backend));
    app.set_wake_sink(Arc::new(wake_live_session));
    let _ = app.bind_direct_host_sync(Some(direct.env()));
    (app, direct)
}

struct LazyFetchState {
    data_paths: DataAssetPaths,
    search_in_flight: Rc<Cell<bool>>,
    search_unavailable: Rc<Cell<bool>>,
    api_in_flight: Rc<Cell<bool>>,
    api_unavailable: Rc<Cell<bool>>,
    api_shards_in_flight: Rc<RefCell<HashSet<String>>>,
    api_shards_loaded: Rc<RefCell<HashSet<String>>>,
    pages_in_flight: Rc<RefCell<HashSet<String>>>,
    pages_failed: Rc<RefCell<HashSet<String>>>,
    progress_in_flight: Rc<Cell<bool>>,
    progress_unavailable: Rc<Cell<bool>>,
    bench_in_flight: Rc<Cell<bool>>,
    bench_unavailable: Rc<Cell<bool>>,
}

struct DocsWebSession {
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
    fetches: LazyFetchState,
    persisted_mode: ThemeMode,
    persisted_language: DocsLanguage,
    rendered_dark_mode: bool,
    synced_reduced_motion: Option<bool>,
    hydration_report: HydrationReport,
    host: Rc<DocsHost>,
    waker: Waker,
    self_weak: Weak<RefCell<DocsWebSession>>,
}

impl DocsWebSession {
    /// Mirrors the effective `DocsState::reduced_motion` (OS `prefers-reduced-motion` + Workbench
    /// override) into `MotionValues::global()` only when it changes, so unrelated dark-mode flips
    /// or per-stage reduced-motion overrides are never clobbered.
    fn sync_reduced_motion(&mut self) {
        let Some(reduced) = self.host.state_handle().read_with(|s| s.reduced_motion) else {
            return;
        };
        if self.synced_reduced_motion != Some(reduced) {
            self.synced_reduced_motion = Some(reduced);
            nativeview_motion::MotionValues::global().set_preference(
                nativeview_motion::MotionPreference::from_reduced_motion(reduced),
            );
        }
    }

    fn render_next_frame(&mut self) -> Result<(), String> {
        self.sync_reduced_motion();
        self.frame_id = self.frame_id.next();
        self.app
            .commit_to(self.frame_id, &mut self.backend)
            .map_err(|e| format!("WebBackend commit_to failed: {e}"))?;
        self.sync_reduced_motion();
        self.sync_tick_demand();
        Ok(())
    }

    fn sync_tick_demand(&self) {
        let demand = self.app.tick_demand(now_ms());
        schedule_frame_tick(demand);
    }

    pub(super) fn pump_frame_tick(&mut self) {
        if self.app.tick(now_ms()) {
            if let Err(err) = self.render_next_frame() {
                web_sys::console::error_1(&JsValue::from_str(&format!(
                    "[nativeview-docs-site frame tick] {err}"
                )));
            }
            self.sync_browser_chrome(false);
        } else {
            self.sync_tick_demand();
        }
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
                && let Some(entry) = self.host.state_handle().read_with(|s| s.history().current().clone())
            {
                self.history.record(HistoryMode::Push, &parsed, entry.entry_id, &entry.views);
            }
            sync_document_title(&route, &self.base_path, &self.host);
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

        sync_remote_assets(self);

        if search_open
            && search_source != SearchIndexSource::BinaryFetched
            && !self.fetches.search_in_flight.get()
            && !self.fetches.search_unavailable.get()
        {
            fetch_and_install_search_index(
                &self.base_path,
                Rc::downgrade(&self.host),
                self.self_weak.clone(),
                Rc::clone(&self.fetches.search_in_flight),
                Rc::clone(&self.fetches.search_unavailable),
            );
        }

        if self.host.api_index().is_none()
            && !self.fetches.api_in_flight.get()
            && !self.fetches.api_unavailable.get()
            && (route_needs_api_index(&self.last_route) || search_open)
        {
            fetch_and_install_api_index(
                &self.base_path,
                Rc::downgrade(&self.host),
                self.self_weak.clone(),
                Rc::clone(&self.fetches.api_in_flight),
                Rc::clone(&self.fetches.api_unavailable),
            );
        }

        if let Some(api) = self.host.api_index()
            && let Some(crate_name) = api_crate_for_route(&self.last_route)
            && api.crate_by_name(crate_name).is_some_and(|(idx, _)| api.crate_has_language(idx, language))
        {
            fetch_and_merge_api_crate_shard(
                &self.base_path,
                crate_name,
                language,
                Rc::downgrade(&self.host),
                self.self_weak.clone(),
                Rc::clone(&self.fetches.api_shards_in_flight),
                Rc::clone(&self.fetches.api_shards_loaded),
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
        self.backend.report_answer(AppAnswer {
            key: self.app.take_key_outcome(),
            default_prevented: self.app.take_default_prevented(),
        });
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
        let entry = self.history.backend().current_state().map(|s| s.entry_id);
        let reached = self.host.state_handle().write_with(|s| {
            s.restore_history_entry(route, entry, anchor);
            s.history().current().clone()
        });
        if let Some(reached) = reached.filter(|r| entry != Some(r.entry_id)) {
            self.history.identify_current(&reached);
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

/// Progressively hydrate the SSR-rendered `nativeview-docs-site` DOM inside `#<container_id>`.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn hydrate_docs_app(
    container_id: &str,
    base_path: &str,
    island_srcs: Option<String>,
    data_srcs: Option<String>,
    nav_manifest: Option<Vec<u8>>,
    initial_page: Option<Vec<u8>>,
    progress_data: Option<Vec<u8>>,
    benchmarks_data: Option<Vec<u8>>,
    api_index: Option<Vec<u8>>,
    api_shard: Option<Vec<u8>>,
) -> Result<DocsWebController, JsValue> {
    install_panic_hook();
    nativeview_backend_web_runtime::wasm::view_host::install();
    if let Some(ref srcs) = island_srcs {
        crate::landing::island_page::parse_and_set_island_srcs(srcs);
    }
    if let Some(ref bytes) = progress_data
        && let Err(err) = crate::progress::data::install_progress_dataset_bytes(bytes)
    {
        web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site] progress.nv-data: {err}")));
    }
    if let Some(ref bytes) = benchmarks_data
        && let Err(err) = crate::benchmarks::data::install_benchmarks_dataset_bytes(bytes)
    {
        web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site] benchmarks.nv-data: {err}")));
    }
    let decoded_manifest = nav_manifest
        .as_deref()
        .and_then(|b| match NavManifest::decode(b) {
            Ok(m) => Some(m),
            Err(err) => {
                web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site] manifest.nv-nav: {err}")));
                None
            }
        })
        .unwrap_or_default();
    let decoded_page = initial_page
        .as_deref()
        .and_then(|b| match CompiledPage::decode(b) {
            Ok(p) => Some(p),
            Err(err) => {
                web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site] initial.nv-page: {err}")));
                None
            }
        });
    let compiled_site = remote_compiled_site(decoded_manifest, decoded_page.into_iter().collect());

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
    crate::register_shell_web_systems(backend.table_registry_mut());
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
    let persisted_language = stored_language();
    let mut host = DocsHost::web(ThemeMode::System, true);
    let mut initial_loaded_shards = HashSet::new();
    let decoded_shard = decode_api_index(api_shard);
    if let Some(ref shard) = decoded_shard {
        for (crate_idx, lang) in shard.crate_language_shards() {
            initial_loaded_shards.insert(nativeview_mdx::api_crate_shard_path(
                &shard.crates[crate_idx].name,
                lang,
            ));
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
    let host = Rc::new(host);
    let (app, direct) = mount_app(
        &host,
        &backend,
        compiled_site,
        initial_route.as_str(),
        base_path,
        actual_vp,
    );

    let fetches = LazyFetchState {
        data_paths: parse_data_srcs(data_srcs.as_deref()),
        search_in_flight: Rc::new(Cell::new(false)),
        search_unavailable: Rc::new(Cell::new(false)),
        api_in_flight: Rc::new(Cell::new(false)),
        api_unavailable: Rc::new(Cell::new(false)),
        api_shards_in_flight: Rc::new(RefCell::new(HashSet::new())),
        api_shards_loaded: Rc::new(RefCell::new(initial_loaded_shards)),
        pages_in_flight: Rc::new(RefCell::new(HashSet::new())),
        pages_failed: Rc::new(RefCell::new(HashSet::new())),
        progress_in_flight: Rc::new(Cell::new(false)),
        progress_unavailable: Rc::new(Cell::new(false)),
        bench_in_flight: Rc::new(Cell::new(false)),
        bench_unavailable: Rc::new(Cell::new(false)),
    };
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
        fetches,
        persisted_mode,
        persisted_language,
        rendered_dark_mode: host.theme().is_dark(),
        synced_reduced_motion: None,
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
                    .and_then(|r| nativeview_docs::docs_language_for_sdk_route(&r))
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
        let viewport_dirty = guard.sync_viewport_traits(actual_vp);
        if restore || viewport_dirty {
            guard.render_next_frame().map_err(|e| JsValue::from_str(&e))?;
        }
        remove_ssr_appearance_overrides();
        guard.sync_browser_chrome(false);
        guard.sync_dom_scroll_spy_metrics().map_err(|e| JsValue::from_str(&e))?;
        guard.pump_events().map_err(|e| JsValue::from_str(&e))?;
        let _ = guard.pump_async_work();
        let history = &mut guard.history;
        host.state_handle().write_with(|s| {
            history.resume(s.history_mut());
            history.identify_current(s.history().current());
        });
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
