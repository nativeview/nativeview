//! Integration tests for embeddable `DocsBranding` / `DocsShellOptions`, optional custom MDX
//! component fallback, and async entity search loading / error / debounce states.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::{
    AsyncSearchProvider, CustomMdxRegistry, DocsAppState, DocsBranding, DocsHostServices,
    DocsRoute, DocsSearchContext, DocsSearchEntity, DocsShellConfig, DocsShellOptions,
    DocsSiteConfig, DocsStateHandle, DocsViewport, EmbeddedDocsView, PlaygroundRegistry,
    create_docs_surface_with_state,
};
use nativeview_mdx::{CompileOptions, SiteSource, compile_site};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_ui::{
    FocusScopeProvider, Polarity, PresentationPolicy, PresentationPolicyProvider, ShortcutProvider,
    Skin, Theme, ThemeProvider,
};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

fn all_text(store: &nativeview_store::NodeStore) -> String {
    let mut out = String::new();
    for id in store.live_nodes() {
        if let Some(tc) = store.try_row::<TextContent>(id) {
            out.push_str(tc.text());
            out.push('\n');
        }
    }
    out
}

#[test]
fn embedded_branding_removes_companion_chrome_and_honors_custom_home_route() {
    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Welcome\n---\n\n# Welcome\n\nHome.");
    src.insert("help.mdx", "---\ntitle: Help Center\n---\n\n# Help Center\n\nEmbedded home.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let handle = DocsStateHandle::new();

    let branding = DocsBranding::embedded().with_home_route(DocsRoute::new("/help"));
    let config = DocsSiteConfig::new("Acme Help")
        .with_site_url("https://help.acme.test")
        .with_branding(branding)
        .with_state_handle(handle.clone());
    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );

    let opts: DocsShellConfig = DocsShellOptions::embedded()
        .with_sidebar(false)
        .with_toc(false);
    assert!(opts.is_embedded());
    assert!(!opts.show_workbench);

    let host_theme = Theme::preset(Polarity::Light, Skin::Precision);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        FocusScopeProvider::new().children(
            PresentationPolicyProvider::builder()
                .policy(PresentationPolicy::ADAPTIVE)
                .children(
                    ThemeProvider::new().theme(host_theme).children(
                        ShortcutProvider::new().children(
                            EmbeddedDocsView::new(initial).options(opts),
                        ),
                    ),
                )
                .build(),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // Embedded shell hides workbench, mobile theme toggle, sidebar, and ToC when configured.
    assert!(surface.store().find_by_test_id("docs-navbar").is_some());
    assert!(surface.store().find_by_test_id("docs-workbench-toggle").is_none());
    assert!(surface.store().find_by_test_id("docs-theme-toggle").is_none());
    assert!(surface.store().find_by_test_id("docs-sidebar-desktop").is_none());

    // Clicking the brand link navigates to the configured embedded home route (`/help`).
    let brand = surface.store().find_by_test_id("docs-brand-link").expect("brand link");
    let mut press = EventBatchBuf::with_capacity(1, 0);
    press.push_press(SurfaceId::ROOT, brand, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(press.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(
        handle.active_route().as_ref().map(DocsRoute::as_str),
        Some("/help")
    );
}

#[test]
fn custom_branding_replaces_companion_name_and_hides_companion_when_disabled() {
    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Overview\n---\n\nBody.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    // 1. Companion disabled -> workbench omits Companion section even with `site_url`.
    let no_comp_cfg = DocsSiteConfig::new("Acme")
        .with_site_url("https://docs.acme.test")
        .with_companion_handoff(false);
    let mut surface = create_docs_surface_with_state(
        SurfaceId::ROOT,
        DocsAppState::new(
            no_comp_cfg,
            Arc::clone(&site),
            Arc::new(PlaygroundRegistry::new()),
            DocsHostServices::new(),
            DocsRoute::root(),
            DocsViewport::desktop_default(),
        ),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let toggle = surface.store().find_by_test_id("docs-workbench-toggle").expect("toggle");
    let mut press = EventBatchBuf::with_capacity(1, 0);
    press.push_press(SurfaceId::ROOT, toggle, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(press.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(surface.store().find_by_test_id("docs-workbench-companion").is_none());

    // 2. Custom companion app name replaces `"Native View"`.
    let branded_cfg = DocsSiteConfig::new("Acme")
        .with_site_url("https://docs.acme.test")
        .with_branding(DocsBranding::standalone().with_companion_app_name("Acme Studio"));
    let mut surface2 = create_docs_surface_with_state(
        SurfaceId::ROOT,
        DocsAppState::new(
            branded_cfg,
            site,
            Arc::new(PlaygroundRegistry::new()),
            DocsHostServices::new(),
            DocsRoute::root(),
            DocsViewport::desktop_default(),
        ),
    );
    surface2.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let toggle2 = surface2.store().find_by_test_id("docs-workbench-toggle").expect("toggle");
    let mut press2 = EventBatchBuf::with_capacity(1, 0);
    press2.push_press(SurfaceId::ROOT, toggle2, TimestampUs::ZERO, 2.0, 2.0);
    surface2.dispatch_events(press2.as_validated());
    surface2.commit_to(FrameId(2), &mut backend).expect("frame 2");
    let text = all_text(surface2.store());
    assert!(text.contains("Open in Acme Studio"), "{text}");
    assert!(!text.contains("Open in Native View"), "{text}");
}

#[test]
fn custom_mdx_registry_forwards_typed_props_and_supports_optional_fallback() {
    let mut reg = CustomMdxRegistry::new();
    reg.register_optional("MetricBadge", |ctx| {
        if ctx.prop_bool("fallback") == Some(true) {
            return None;
        }
        let score = ctx.prop_float("score").unwrap_or(0.0);
        let prop_count = ctx.props().len();
        Some(AnyView::new(
            Node::new()
                .test_id("custom-metric-badge")
                .child(Text(format!("score={score:.1} props={prop_count}"))),
        ))
    });

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: Metrics\n---\n\n<MetricBadge score={9.5} />\n\n<MetricBadge fallback={true}>\nFallback child text.\n</MetricBadge>\n",
    );
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let config = DocsSiteConfig::new("Metrics").with_custom_components(Arc::new(reg));
    let mut surface = create_docs_surface_with_state(
        SurfaceId::ROOT,
        DocsAppState::new(
            config,
            site,
            Arc::new(PlaygroundRegistry::new()),
            DocsHostServices::new(),
            DocsRoute::root(),
            DocsViewport::desktop_default(),
        ),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    assert!(surface.store().find_by_test_id("custom-metric-badge").is_some());
    let text = all_text(surface.store());
    assert!(text.contains("score=9.5 props=1"), "{text}");
    assert!(text.contains("Fallback child text."), "{text}");
}

struct FailingAsyncProvider {
    calls: Arc<AtomicUsize>,
}

impl AsyncSearchProvider for FailingAsyncProvider {
    fn name(&self) -> &str {
        "failing-remote"
    }

    fn search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        Box::pin(async { Vec::new() })
    }

    fn try_search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<DocsSearchEntity>, String>> + Send>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err("Remote search offline".to_owned()) })
    }
}

struct PendingAsyncProvider;

impl AsyncSearchProvider for PendingAsyncProvider {
    fn name(&self) -> &str {
        "pending-remote"
    }

    fn search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        Box::pin(std::future::pending())
    }
}

#[test]
fn search_modal_renders_loading_and_error_states_without_hiding_local_hits() {
    thread_local! {
        static CAPTURED: std::cell::Cell<Option<nativeview_docs::DocsState>> =
            const { std::cell::Cell::new(None) };
    }

    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Billing\n---\n\n# Billing\n\nManage invoices.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    // 1. Loading state: pending remote provider with zero local hits shows `docs-search-loading`
    //    instead of `docs-search-empty`.
    CAPTURED.with(|c| c.set(None));
    let mut custom = nativeview_docs::CustomPageRegistry::new();
    custom.register("/probe", || {
        CAPTURED.with(|c| c.set(Some(nativeview_docs::use_docs_state())));
        Node::new()
    });
    let loading_cfg = DocsSiteConfig::new("Search")
        .with_search_provider(Arc::new(PendingAsyncProvider));
    let mut surface = create_docs_surface_with_state(
        SurfaceId::ROOT,
        DocsAppState::new_with_pages(
            loading_cfg,
            Arc::clone(&site),
            Arc::new(PlaygroundRegistry::new()),
            Arc::new(custom),
            DocsHostServices::new(),
            DocsRoute::new("/probe"),
            DocsViewport::desktop_default(),
        ),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let ds = CAPTURED.with(std::cell::Cell::get).expect("captured DocsState");

    surface.runtime().run(|| {
        ds.open_search();
        ds.set_search_query("zzzz-no-local-hit".to_owned());
        ds.trigger_async_entity_search(5);
    });
    surface.runtime().poll_work(std::task::Waker::noop());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(surface.store().find_by_test_id("docs-search-loading").is_some());
    assert!(surface.store().find_by_test_id("docs-search-empty").is_none());

    // 2. Failing provider: renders `docs-search-error` banner while keeping local `"Billing"` hit.
    let fail_calls = Arc::new(AtomicUsize::new(0));
    CAPTURED.with(|c| c.set(None));
    let mut custom2 = nativeview_docs::CustomPageRegistry::new();
    custom2.register("/probe", || {
        CAPTURED.with(|c| c.set(Some(nativeview_docs::use_docs_state())));
        Node::new()
    });
    let err_cfg = DocsSiteConfig::new("Search").with_search_provider(Arc::new(
        FailingAsyncProvider {
            calls: Arc::clone(&fail_calls),
        },
    ));
    let mut surface2 = create_docs_surface_with_state(
        SurfaceId::ROOT,
        DocsAppState::new_with_pages(
            err_cfg,
            site,
            Arc::new(PlaygroundRegistry::new()),
            Arc::new(custom2),
            DocsHostServices::new(),
            DocsRoute::new("/probe"),
            DocsViewport::desktop_default(),
        ),
    );
    surface2.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let ds2 = CAPTURED.with(std::cell::Cell::get).expect("captured DocsState 2");
    surface2.runtime().run(|| {
        ds2.open_search();
        ds2.set_search_query("Billing".to_owned());
        ds2.trigger_async_entity_search(5);
    });
    surface2.runtime().poll_work(std::task::Waker::noop());
    surface2.commit_to(FrameId(2), &mut backend).expect("frame 2");

    assert_eq!(fail_calls.load(Ordering::Relaxed), 1);
    assert!(surface2.store().find_by_test_id("docs-search-error").is_some());
    assert!(surface2.store().find_by_test_id("docs-search-hit-0").is_some());
    let text = all_text(surface2.store());
    assert!(text.contains("Remote search offline"), "{text}");
    assert!(text.contains("Billing"), "{text}");
}

struct CountingSyncProvider {
    sync_calls: Arc<AtomicUsize>,
}

impl AsyncSearchProvider for CountingSyncProvider {
    fn name(&self) -> &str {
        "counting-sync"
    }

    fn search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        Box::pin(async { Vec::new() })
    }

    fn search_sync(&self, _ctx: &DocsSearchContext) -> Option<Vec<DocsSearchEntity>> {
        self.sync_calls.fetch_add(1, Ordering::Relaxed);
        Some(vec![
            DocsSearchEntity::new("z-first", "Pinned", "Zebra").with_score(10.0),
            DocsSearchEntity::new("a-second", "Pinned", "Alpha").with_score(10.0),
            DocsSearchEntity::new("nan-last", "Pinned", "Broken").with_score(f32::NAN),
        ])
    }

    fn supports_async(&self) -> bool {
        false
    }
}

struct BlankErrorProvider;

impl AsyncSearchProvider for BlankErrorProvider {
    fn name(&self) -> &str {
        "catalog"
    }

    fn search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        Box::pin(async { Vec::new() })
    }

    fn try_search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<DocsSearchEntity>, String>> + Send>> {
        Box::pin(async { Err("   \t\n ".to_owned()) })
    }
}

struct DropCounter(Arc<AtomicUsize>);

impl Drop for DropCounter {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

struct PendingFuture {
    _guard: DropCounter,
}

impl Future for PendingFuture {
    type Output = Result<Vec<DocsSearchEntity>, String>;

    fn poll(
        self: Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        std::task::Poll::Pending
    }
}

struct TrackedPendingAsyncProvider {
    started: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
}

impl AsyncSearchProvider for TrackedPendingAsyncProvider {
    fn name(&self) -> &str {
        "pending"
    }

    fn search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        Box::pin(async { Vec::new() })
    }

    fn try_search(
        &self,
        _ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<DocsSearchEntity>, String>> + Send>> {
        self.started.fetch_add(1, Ordering::Relaxed);
        Box::pin(PendingFuture {
            _guard: DropCounter(Arc::clone(&self.dropped)),
        })
    }
}

#[test]
fn unmount_mid_debounce_and_mid_fetch_never_panics_and_close_search_cancels() {
    thread_local! {
        static CAPTURED: std::cell::Cell<Option<nativeview_docs::DocsState>> =
            const { std::cell::Cell::new(None) };
    }
    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Home\n---\n\nBody.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    // 1. Unmount EmbeddedDocsView mid-debounce: scoped timer drops cleanly and polling work
    //    after unmount never panics on disposed StoredValue/Signal handles.
    let mounted_sig = nativeview_reactive::SharedSignal::new(true);
    let mounted_view = mounted_sig.clone();
    let fetch_calls = Arc::new(AtomicUsize::new(0));
    let fetch_calls_provider = Arc::clone(&fetch_calls);

    let mut custom = nativeview_docs::CustomPageRegistry::new();
    custom.register("/", || {
        CAPTURED.with(|c| c.set(Some(nativeview_docs::use_docs_state())));
        Node::new()
    });
    let cfg = DocsSiteConfig::new("Scoped")
        .with_async_search_debounce_ms(40)
        .with_search_provider(Arc::new(FailingAsyncProvider {
            calls: fetch_calls_provider,
        }));
    let initial = DocsAppState::new_with_pages(
        cfg,
        Arc::clone(&site),
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );

    let host_theme = Theme::preset(Polarity::Light, Skin::Precision);
    let host_traits = nativeview_interop::traits::reactive::ReactiveTraitStore::new_root({
        let mut ts = nativeview_interop::traits::TraitStore::for_current_host();
        let _ = ts.set::<nativeview_interop::traits::TextScale>(1.5);
        let _ = ts.set::<nativeview_interop::traits::ReducedMotion>(true);
        ts
    });
    let host_traits_check = host_traits.clone();
    let initial_slot = std::cell::RefCell::new(Some(initial));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        nativeview_interop::traits::reactive::provide_root_trait_store(host_traits.clone());
        let show = mounted_view.subscribe();
        FocusScopeProvider::new().children(
            PresentationPolicyProvider::builder()
                .policy(PresentationPolicy::ADAPTIVE)
                .children(
                    ThemeProvider::new().theme(host_theme).children(
                        ShortcutProvider::new().children(nativeview_view::Show::new(
                            move || show.get(),
                            move || {
                                let st = initial_slot.borrow_mut().take().expect("mount once");
                                EmbeddedDocsView::new(st)
                                    .options(DocsShellOptions::embedded().with_sidebar(false))
                            },
                        )),
                    ),
                )
                .build(),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let ds = CAPTURED.with(std::cell::Cell::get).expect("captured DocsState");

    // P1 #4: Embedded `DocsState::update` must NOT overwrite host `TextScale` / `ReducedMotion`.
    surface.runtime().run(|| {
        ds.set_search_query("hello".to_owned());
    });
    assert!(
        (host_traits_check.peek::<nativeview_interop::traits::TextScale>() - 1.5).abs() < 1e-5,
        "embedded DocsState must not clobber host TextScale"
    );
    assert!(
        host_traits_check.peek::<nativeview_interop::traits::ReducedMotion>(),
        "embedded DocsState must not clobber host ReducedMotion"
    );

    // P1 #5: `close_search` bumps generation and cancels pending debounced search.
    surface.runtime().run(|| {
        ds.open_search();
        ds.set_search_query("cancel-me".to_owned());
        ds.trigger_async_entity_search(5);
        assert!(ds.entity_search_loading());
        ds.close_search();
        assert!(!ds.entity_search_loading());
    });
    surface.runtime().poll_work(std::task::Waker::noop());
    assert_eq!(fetch_calls.load(Ordering::Relaxed), 0);

    // P0 #1 (mid-debounce): Start debounced async search, unmount EmbeddedDocsView immediately,
    // then poll work and invoke `trigger_async_entity_search` on the stale handle -> zero panic!
    surface.runtime().run(|| {
        ds.open_search();
        ds.set_search_query("unmount-me".to_owned());
        ds.trigger_async_entity_search(5);
    });
    mounted_sig.set(false);
    surface.commit_to(FrameId(2), &mut backend).expect("unmount frame");
    surface.runtime().poll_work(std::task::Waker::noop());
    surface.runtime().run(|| {
        ds.trigger_async_entity_search(5);
        assert!(ds.try_with_untracked(|s| s.search_open).is_none());
    });
    assert_eq!(fetch_calls.load(Ordering::Relaxed), 0);

    // 2. P0 #1 (mid-fetch): Unmount EmbeddedDocsView while `provider.try_search` is in-flight
    //    (debounce_ms = 0). Scoped task drops the pending future immediately without panicking.
    CAPTURED.with(|c| c.set(None));
    let mounted_fetch = nativeview_reactive::SharedSignal::new(true);
    let mounted_fetch_view = mounted_fetch.clone();
    let started = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let mut custom2 = nativeview_docs::CustomPageRegistry::new();
    custom2.register("/", || {
        CAPTURED.with(|c| c.set(Some(nativeview_docs::use_docs_state())));
        Node::new()
    });
    let cfg2 = DocsSiteConfig::new("MidFetch").with_search_provider(Arc::new(
        TrackedPendingAsyncProvider {
            started: Arc::clone(&started),
            dropped: Arc::clone(&dropped),
        },
    ));
    let initial2 = DocsAppState::new_with_pages(
        cfg2,
        site,
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom2),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );
    let slot2 = std::cell::RefCell::new(Some(initial2));
    let mut surface2 = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = mounted_fetch_view.subscribe();
        FocusScopeProvider::new().children(
            PresentationPolicyProvider::builder()
                .policy(PresentationPolicy::ADAPTIVE)
                .children(
                    ThemeProvider::new().theme(host_theme).children(
                        ShortcutProvider::new().children(nativeview_view::Show::new(
                            move || show.get(),
                            move || {
                                let st = slot2.borrow_mut().take().expect("mount once");
                                EmbeddedDocsView::new(st)
                                    .options(DocsShellOptions::embedded().with_sidebar(false))
                            },
                        )),
                    ),
                )
                .build(),
        )
    });
    let mut backend2 = HeadlessBackend::new();
    surface2.commit_to(FrameId(1), &mut backend2).expect("frame 1");
    let ds2 = CAPTURED.with(std::cell::Cell::get).expect("captured ds2");
    surface2.runtime().run(|| {
        ds2.open_search();
        ds2.set_search_query("in-flight".to_owned());
        ds2.trigger_async_entity_search(5);
    });
    surface2.runtime().poll_work(std::task::Waker::noop());
    assert_eq!(started.load(Ordering::Relaxed), 1, "fetch should be in-flight");
    assert_eq!(dropped.load(Ordering::Relaxed), 0, "future still pending before unmount");

    mounted_fetch.set(false);
    surface2.commit_to(FrameId(2), &mut backend2).expect("unmount mid-fetch");
    surface2.runtime().poll_work(std::task::Waker::noop());
    assert_eq!(
        dropped.load(Ordering::Relaxed),
        1,
        "scoped unmount must drop the in-flight provider future immediately"
    );
    surface2.runtime().run(|| {
        assert!(ds2.try_update(|s| s.close_search()).is_none());
    });
}

#[test]
fn tie_order_nan_scores_neutral_defaults_unicode_intents_and_blank_error_fallback() {
    // P2 #10: Neutral white-label defaults.
    let default_cfg = DocsSiteConfig::default();
    assert!(default_cfg.brand_mark.is_empty());
    assert!(default_cfg.site_tagline.is_empty());

    // P1 #6 + P2 #12: Provider tie order preserved ("Zebra" before "Alpha"), NaN safely last,
    // and `search_sync` is not invoked twice when `supports_async() == false`.
    let sync_calls = Arc::new(AtomicUsize::new(0));
    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Home\n---\n\nHome.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let cfg = DocsSiteConfig::new("Ties")
        .with_search_provider(Arc::new(CountingSyncProvider {
            sync_calls: Arc::clone(&sync_calls),
        }))
        .with_search_provider(Arc::new(BlankErrorProvider));
    let mut state = DocsAppState::new(
        cfg,
        Arc::clone(&site),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );
    state.set_search_query("test".to_owned());
    let hits = state.entity_search_hits(5);
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["z-first", "a-second", "nan-last"]);
    assert_eq!(sync_calls.load(Ordering::Relaxed), 1);

    // P2 #12: Unicode intent normalization preserves Greek, Cyrillic, CJK, and French accents.
    let intents = nativeview_docs::IntentSynonymIndex::new()
        .with_rule(
            nativeview_docs::IntentRule::new("fr", "Sécurité", "/security")
                .with_intents(["réinitialiser mot de passe"]),
        )
        .with_rule(
            nativeview_docs::IntentRule::new("jp", "設定", "/settings")
                .with_intents(["パスワード変更"]),
        );
    assert_eq!(intents.query("reinitialiser mot de passe", 3)[0].id, "fr");
    assert_eq!(intents.query("パスワード変更", 3)[0].id, "jp");

    // P2 #12: Whitespace-only provider error surfaces non-empty fallback message.
    thread_local! {
        static CAPTURED_ERR: std::cell::Cell<Option<nativeview_docs::DocsState>> =
            const { std::cell::Cell::new(None) };
    }
    let mut custom = nativeview_docs::CustomPageRegistry::new();
    custom.register("/", || {
        CAPTURED_ERR.with(|c| c.set(Some(nativeview_docs::use_docs_state())));
        Node::new()
    });
    let sync_calls2 = Arc::new(AtomicUsize::new(0));
    let err_cfg = DocsSiteConfig::new("ErrFallback")
        .with_search_provider(Arc::new(CountingSyncProvider {
            sync_calls: Arc::clone(&sync_calls2),
        }))
        .with_search_provider(Arc::new(BlankErrorProvider));
    let mut surface = create_docs_surface_with_state(
        SurfaceId::ROOT,
        DocsAppState::new_with_pages(
            err_cfg,
            site,
            Arc::new(PlaygroundRegistry::new()),
            Arc::new(custom),
            DocsHostServices::new(),
            DocsRoute::root(),
            DocsViewport::desktop_default(),
        ),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let ds = CAPTURED_ERR.with(std::cell::Cell::get).expect("captured DocsState");
    surface.runtime().run(|| {
        ds.open_search();
        ds.set_search_query("probe".to_owned());
        ds.trigger_async_entity_search(5);
    });
    surface.runtime().poll_work(std::task::Waker::noop());
    let err_msg = surface.runtime().run(|| ds.entity_search_error());
    assert_eq!(err_msg.as_deref(), Some("catalog search failed"));
    // `CountingSyncProvider::search_sync` was NOT called by `trigger_async_entity_search`.
    assert_eq!(sync_calls2.load(Ordering::Relaxed), 0);
}
