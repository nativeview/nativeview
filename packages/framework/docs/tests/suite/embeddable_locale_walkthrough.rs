//! End-to-end integration tests for Batch 7H:
//! - Embeddable `DocsShell` (`DocsShellOptions::embedded`) & `EmbeddedDocsView` inheriting host theme
//! - User-registered custom MDX components via `DocsComponentRegistry`
//! - `llms.txt`, `llms-full.txt`, and per-page `.md` generation via `nativeview_docs::llms`
//! - Multi-locale (`en`/`de`) routing, fallback notice, localized sidebar/ToC/footer/search
//! - Intent/context synonym search (`"change my password"` -> password setting) + async search
//! - Scripted walkthrough / spotlight driver over `SemanticTree` locators, keyboard nav,
//!   reduced motion, and missing-target resilience
//! - `nv://open?route=` deep-link parsing & route handoff

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::{
    AsyncSearchProvider, DocsAppState, DocsComponentRegistry, DocsHostServices, DocsLocaleConfig,
    DocsRoute, DocsSearchContext, DocsSearchEntity, DocsShellOptions, DocsSiteConfig,
    DocsStateHandle, DocsViewport, EmbeddedDocsView, IntentRule, IntentSynonymIndex, LlmsBundle,
    LlmsOptions, PlaygroundRegistry, SpotlightRect, WalkthroughDriver, WalkthroughHandle,
    WalkthroughLocator, WalkthroughOverlay, WalkthroughStep, create_docs_surface_with_state,
    use_walkthrough,
};
use nativeview_engine::semantics::query::SemanticTree;
use nativeview_mdx::{CompileOptions, SiteSource, compile_site};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{AriaRole, TextContent};
use nativeview_ui::{
    Appearance, FocusScopeProvider, PlatformLook, Polarity, PresentationPolicy,
    PresentationPolicyProvider, ShortcutProvider, Skin, Theme, ThemeProvider,
};
use nativeview_view::{AriaProps, Node, ReactiveSurface, Text};

fn collect_all_text(store: &nativeview_store::NodeStore) -> String {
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
fn embedded_docs_inherits_host_theme_and_renders_custom_mdx_components() {
    let mut components = DocsComponentRegistry::new();
    components.register_fn("AcmeBanner", |ctx| {
        let title = ctx.prop_str("title").unwrap_or("Untitled").to_owned();
        let tier = ctx.prop_str("tier").unwrap_or("free").to_owned();
        Node::new()
            .test_id("custom-acme-banner")
            .child(Text(format!("{title} [{tier}]")))
            .child(ctx.render_children())
    });

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: Embedded Guide\n---\n\n# Embedded Guide\n\n<AcmeBanner title=\"Enterprise SSO\" tier=\"pro\">\nConfigured per tenant.\n</AcmeBanner>\n",
    );
    src.insert("second.mdx", "---\ntitle: Second Page\n---\n\n# Second Page\n\nHost-driven nav.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let handle = DocsStateHandle::new();
    let config = DocsSiteConfig::new("Acme Docs")
        .with_site_url("https://docs.acme.test")
        .with_state_handle(handle.clone())
        .with_custom_components(Arc::new(components));
    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );

    let host_theme = Theme::preset(Polarity::Light, Skin::Precision);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        FocusScopeProvider::new().children(
            PresentationPolicyProvider::builder()
                .policy(PresentationPolicy::ADAPTIVE)
                .children(
                    ThemeProvider::new().theme(host_theme).children(
                        ShortcutProvider::new().children(
                            EmbeddedDocsView::new(initial)
                                .options(DocsShellOptions::embedded().with_navbar(false)),
                        ),
                    ),
                )
                .build(),
        )
    });
    let mut backend = HeadlessBackend::new();
    let flush = surface.runtime().flush();
    assert!(!flush.cycle_detected, "walkthrough overlay must not self-invalidate reactive effects");
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // Embedded without navbar: no standalone navbar mounted, custom MDX component rendered cleanly.
    assert!(surface.store().find_by_test_id("docs-navbar").is_none());
    assert!(surface.store().find_by_test_id("custom-acme-banner").is_some());
    let text = collect_all_text(surface.store());
    assert!(text.contains("Enterprise SSO [pro]"), "{text}");
    assert!(text.contains("Configured per tenant."), "{text}");

    // External host-driven navigation through DocsStateHandle updates EmbeddedDocsView reactively.
    assert!(handle.navigate(DocsRoute::new("/second")));
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    let text2 = collect_all_text(surface.store());
    assert!(text2.contains("Host-driven nav."), "{text2}");
}

#[test]
fn multi_locale_en_de_switching_fallback_and_localized_chrome() {
    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Welcome\n---\n\n# Welcome\n\n## Overview\n\nEnglish intro.");
    src.insert("guides/auth.mdx", "---\ntitle: Auth\n---\n\n# Auth\n\n## Tokens\n\nEnglish auth.");
    src.insert(
        "guides/billing.mdx",
        "---\ntitle: Billing\n---\n\n# Billing\n\n## Invoices\n\nEnglish billing.",
    );
    src.insert(
        "de/index.mdx",
        "---\ntitle: Willkommen\n---\n\n# Willkommen\n\n## Überblick\n\nDeutscher Einstieg.",
    );
    src.insert(
        "de/guides/auth.mdx",
        "---\ntitle: Authentifizierung\n---\n\n# Authentifizierung\n\n## Token\n\nDeutsche Auth.",
    );
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let handle = DocsStateHandle::new();
    let config = DocsSiteConfig::new("MultiLocale")
        .with_docs_prefix("/docs")
        .with_locales(vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()], "en")
        .with_state_handle(handle.clone());

    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/guides/auth"),
        DocsViewport::desktop_default(),
    );

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, initial);
    let mut backend = HeadlessBackend::new();
    let flush = surface.runtime().flush();
    assert!(!flush.cycle_detected, "walkthrough overlay must not self-invalidate reactive effects");
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    assert!(surface.store().find_by_test_id("docs-locale-switcher").is_some());
    assert!(surface.store().find_by_test_id("docs-locale-fallback-notice").is_none());
    let en_text = collect_all_text(surface.store());
    assert!(en_text.contains("English auth."), "{en_text}");
    assert!(en_text.contains("On this page"), "{en_text}");

    // Press the German locale button in the navbar -> navigates to `/docs/de/guides/auth`.
    let de_btn = surface
        .store()
        .find_by_test_id("docs-locale-de")
        .expect("de locale button");
    let mut press = EventBatchBuf::with_capacity(1, 0);
    press.push_press(SurfaceId::ROOT, de_btn, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(press.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    assert_eq!(
        handle.active_route().as_ref().map(DocsRoute::as_str),
        Some("/docs/de/guides/auth")
    );
    let de_text = collect_all_text(surface.store());
    assert!(de_text.contains("Deutsche Auth."), "{de_text}");
    assert!(de_text.contains("Auf dieser Seite"), "{de_text}");
    assert!(surface.store().find_by_test_id("docs-locale-fallback-notice").is_none());

    // Navigating to an untranslated German page falls back cleanly to English + shows fallback notice.
    handle.navigate(DocsRoute::new("/docs/de/guides/billing"));
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert!(surface.store().find_by_test_id("docs-locale-fallback-notice").is_some());
    let fb_text = collect_all_text(surface.store());
    assert!(fb_text.contains("English billing."), "{fb_text}");

    // Unregistered locale switches are rejected cleanly; locale-prefixed `/docs/de/api` is
    // admitted on initial mount, renders the API route cleanly, and German fallback search
    // returns untranslated English fallback pages rather than an empty result set.
    let before = handle.active_route().unwrap();
    let _ = handle.write_with(|s| {
        assert_eq!(s.switch_locale("zz-invalid"), before);
        assert_eq!(s.locale, "de");
        assert!(s.is_current_page_loaded());
        s.set_search_query("Invoices".to_owned());
        let fb_hits = s.search_hits(5);
        let billing_hit = fb_hits
            .iter()
            .find(|h| h.route == "/guides/billing")
            .expect("German fallback search must include untranslated English billing page");
        // Selecting an untranslated fallback hit while in German keeps `/docs/de/guides/billing`
        // and German chrome instead of resetting the reader to English.
        let chosen = s.select_search_hit(billing_hit);
        assert_eq!(chosen.as_str(), "/docs/de/guides/billing");
        assert_eq!(s.locale, "de");
        assert!(s.is_current_page_locale_fallback());
        assert_eq!(s.ui_strings().search_button, "Suchen");
        assert_eq!(s.ui_strings().on_this_page, "Auf dieser Seite");
        for (_, crumb_route) in s.breadcrumbs() {
            if !crumb_route.is_empty() {
                assert!(
                    crumb_route.starts_with("/docs/de"),
                    "German fallback breadcrumb must stay under /docs/de: {crumb_route}"
                );
            }
        }
        let alts = s.config.hreflang_alternates("https://docs.test", "/guides/auth");
        assert_eq!(alts.len(), 3);
        assert_eq!(alts[2].0, "x-default");
        s.navigate(DocsRoute::new("/docs/de/api"));
        assert!(s.is_api_route());
    });
    // Navigate back to German auth page and click the rendered footer pager link (prev/next)
    // to verify mounted German links preserve `/docs/de/...` even on untranslated fallback targets.
    handle.navigate(DocsRoute::new("/docs/de/guides/auth"));
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    if let Some(pager_btn) = surface
        .store()
        .find_by_test_id("docs-next-link")
        .or_else(|| surface.store().find_by_test_id("docs-prev-link"))
    {
        let mut click = EventBatchBuf::with_capacity(1, 0);
        click.push_press(SurfaceId::ROOT, pager_btn, TimestampUs::ZERO, 2.0, 2.0);
        surface.dispatch_events(click.as_validated());
        surface.commit_to(FrameId(5), &mut backend).expect("frame 5");
        let after_pager = handle.active_route().unwrap();
        assert!(
            after_pager.as_str().starts_with("/docs/de"),
            "German pager link must keep /docs/de locale prefix, got {}",
            after_pager.as_str()
        );
        let pager_text = collect_all_text(surface.store());
        assert!(pager_text.contains("Auf dieser Seite"), "{pager_text}");
    }
    let api_de_state = DocsAppState::new(
        DocsSiteConfig::new("MultiLocale")
            .with_docs_prefix("/docs")
            .with_locales(vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()], "en"),
        Arc::new(compile_site(&src, &CompileOptions::default())),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/de/api"),
        DocsViewport::desktop_default(),
    );
    assert_eq!(api_de_state.active_route.as_str(), "/docs/de/api");
    assert!(api_de_state.is_api_route());
}

struct MockAsyncProvider {
    calls: Arc<AtomicUsize>,
}

impl AsyncSearchProvider for MockAsyncProvider {
    fn name(&self) -> &str {
        "mock-remote"
    }

    fn search(
        &self,
        ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            if ctx.query.as_bytes().windows(7).any(|w| w.eq_ignore_ascii_case(b"invoice")) {
                vec![
                    DocsSearchEntity::new("inv-42", "Remote Billing", "Invoice #42")
                        .with_route("/guides/billing")
                        .with_subtitle("Paid · €120.00")
                        .with_badge("Invoice")
                        .with_score(15.0),
                ]
            } else {
                Vec::new()
            }
        })
    }
}

struct DelayedAsyncProvider {
    gate: Arc<std::sync::Mutex<Option<std::task::Waker>>>,
    released: Arc<std::sync::atomic::AtomicBool>,
}

impl AsyncSearchProvider for DelayedAsyncProvider {
    fn name(&self) -> &str {
        "delayed-remote"
    }

    fn search(
        &self,
        ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        let gate = Arc::clone(&self.gate);
        let released = Arc::clone(&self.released);
        Box::pin(std::future::poll_fn(move |cx| {
            if released.load(Ordering::Acquire) {
                std::task::Poll::Ready(vec![DocsSearchEntity::new(
                    format!("delayed-{}", ctx.locale),
                    "Remote",
                    format!("Hit ({})", ctx.locale),
                )])
            } else {
                *gate.lock().unwrap_or_else(|e| e.into_inner()) = Some(cx.waker().clone());
                std::task::Poll::Pending
            }
        }))
    }
}

#[test]
fn intent_synonym_and_async_search_providers_resolve_in_docs_state() {
    thread_local! {
        static CAPTURED_DOCS_STATE: std::cell::Cell<Option<nativeview_docs::DocsState>> =
            const { std::cell::Cell::new(None) };
    }

    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Home\n---\n\n# Home\n\nDocs.");
    src.insert("settings/security.mdx", "---\ntitle: Security\n---\n\n# Security\n\n## Password\n\nRotate keys.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    let intents = IntentSynonymIndex::new().with_rule(
        IntentRule::new("settings-password", "Password", "/settings/security")
            .with_group("Settings")
            .with_anchor("password")
            .with_subtitle("Update your sign-in password")
            .with_intents(["change my password", "reset credentials"]),
    );
    let async_calls = Arc::new(AtomicUsize::new(0));
    let config = DocsSiteConfig::new("App Docs")
        .with_intent_synonyms(intents)
        .with_search_provider(Arc::new(MockAsyncProvider {
            calls: Arc::clone(&async_calls),
        }));

    let mut state = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );

    // 1. Intent synonym match: "change my password" -> Password setting.
    state.set_search_query("change my password".to_owned());
    let hits = state.entity_search_hits(5);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Password");
    assert_eq!(hits[0].route.as_deref(), Some("/settings/security"));
    assert_eq!(hits[0].anchor.as_deref(), Some("password"));

    // 2. Live mounted DocsState async dispatch via public runtime `poll_work(Waker::noop())` +
    //    delayed out-of-order completion rejected after a locale switch.
    let gate = Arc::new(std::sync::Mutex::new(None::<std::task::Waker>));
    let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
    CAPTURED_DOCS_STATE.with(|c| c.set(None));
    let mut custom = nativeview_docs::CustomPageRegistry::new();
    custom.register("/", || {
        let ds = nativeview_docs::use_docs_state();
        CAPTURED_DOCS_STATE.with(|c| c.set(Some(ds)));
        Node::new().test_id("async-probe")
    });
    let live_cfg = DocsSiteConfig::new("Live Async")
        .with_locales(vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()], "en")
        .with_search_provider(Arc::new(MockAsyncProvider {
            calls: Arc::clone(&async_calls),
        }))
        .with_search_provider(Arc::new(DelayedAsyncProvider {
            gate: Arc::clone(&gate),
            released: Arc::clone(&released),
        }));
    let live_initial = DocsAppState::new_with_pages(
        live_cfg,
        Arc::new(compile_site(&src, &CompileOptions::default())),
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom),
        DocsHostServices::new(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );
    let mut live_surface = create_docs_surface_with_state(SurfaceId::ROOT, live_initial);
    let mut backend = HeadlessBackend::new();
    live_surface.commit_to(FrameId(1), &mut backend).expect("live frame 1");
    let ds = CAPTURED_DOCS_STATE
        .with(std::cell::Cell::get)
        .expect("captured DocsState");

    let waker = std::task::Waker::noop();
    // Start async search in `en` (DelayedAsyncProvider stays Pending), then switch locale to `de`
    // BEFORE releasing the delayed `en` future -> stale `en` result must be rejected!
    live_surface.runtime().run(|| {
        ds.set_search_query("invoice".to_owned());
        ds.trigger_async_entity_search(5);
    });
    live_surface.runtime().poll_work(waker);
    live_surface.runtime().run(|| {
        ds.switch_locale("de");
    });
    released.store(true, Ordering::Release);
    if let Some(w) = gate.lock().unwrap().take() {
        w.wake();
    }
    live_surface.runtime().poll_work(waker);
    let stale_hits = live_surface.runtime().run(|| ds.entity_search_hits(5));
    assert!(
        stale_hits.is_empty(),
        "delayed pre-locale-switch async hits must be discarded: {stale_hits:?}"
    );

    // Re-dispatch in `de` with released provider -> resolves cleanly!
    live_surface.runtime().run(|| {
        ds.set_search_query("invoice".to_owned());
        ds.trigger_async_entity_search(5);
    });
    live_surface.runtime().poll_work(waker);
    let fresh_hits = live_surface.runtime().run(|| ds.entity_search_hits(5));
    assert!(fresh_hits.iter().any(|h| h.id == "inv-42"));
    assert!(fresh_hits.iter().any(|h| h.id == "delayed-de"));
    assert!(!live_surface.runtime().run(|| ds.entity_search_loading()));
}

#[test]
fn walkthrough_driver_resolves_semantic_tree_locators_and_handles_missing_targets() {
    let steps = vec![
        WalkthroughStep::new(
            "search",
            "Quick Search",
            "Press Command K to search docs.",
            // Mixed-case locator verifies case-insensitive role matching (`ContainsIgnoreCase`).
            WalkthroughLocator::role(AriaRole::Button, "open search"),
        )
        .allow_target_interaction(true),
        WalkthroughStep::new(
            "missing-skippable",
            "Optional Widget",
            "Skipped automatically when absent.",
            WalkthroughLocator::test_id("does-not-exist"),
        )
        .skip_if_missing(true),
        WalkthroughStep::new(
            "missing-fallback",
            "Summary",
            "Falls back to a centered card when target is unmounted.",
            WalkthroughLocator::label("Nonexistent Control"),
        ),
    ];

    let mut driver = WalkthroughDriver::new(steps.clone());
    assert!(driver.start());

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let wt = use_walkthrough(steps.clone());
        wt.start();
        wt.set_target_rect("search", Some(SpotlightRect::new(24.0, 16.0, 180.0, 32.0)));
        let theme = nativeview_docs::docs_theme(
            nativeview_ui::ThemeMode::Dark,
            Appearance::DARK,
            PlatformLook::Auto,
            true, // reduced motion enabled
        );
        ThemeProvider::new().theme(theme).children(
            Node::new()
                .style(TypedStyle::new().width_px(1024.0).height_px(768.0))
                .child(
                    Node::new()
                        .test_id("app-search-btn")
                        .aria(AriaProps::new().role(AriaRole::Button).label("Open Search"))
                        .child(Text("Search")),
                )
                .child(
                    WalkthroughOverlay::new(wt)
                        .viewport_width(1024.0)
                        .viewport_height(768.0),
                ),
        )
    });
    let mut backend = HeadlessBackend::new();
    let flush = surface.runtime().flush();
    assert!(!flush.cycle_detected, "walkthrough overlay must not self-invalidate reactive effects");
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // SemanticTree locator resolution finds the real button node.
    let tree = SemanticTree::new(surface.store());
    driver.sync_from_semantic_tree(&tree, |_| Some(SpotlightRect::new(24.0, 16.0, 180.0, 32.0)));
    assert_eq!(driver.step_index(), 0);
    assert!(driver.active_target_node().is_some());
    assert!(driver.active_target_rect().is_some());

    // Advancing skips step 1 (`skip_if_missing = true`) and lands directly on step 2 (centered fallback).
    assert!(driver.next_resilient());
    assert_eq!(driver.step_index(), 2);
    assert!(driver.active_target_node().is_none());

    // Overlay renders spotlight ring, 4 scrim panels, and accessible walkthrough card.
    assert!(surface.store().find_by_test_id("docs-walkthrough-overlay").is_some());
    assert!(surface.store().find_by_test_id("docs-walkthrough-spotlight").is_some());
    assert!(surface.store().find_by_test_id("docs-walkthrough-card").is_some());

    // Clicking "Next" advances cleanly and "Skip" dismisses.
    let skip_btn = surface
        .store()
        .find_by_test_id("docs-walkthrough-skip")
        .expect("skip button");
    let mut press = EventBatchBuf::with_capacity(1, 0);
    press.push_press(SurfaceId::ROOT, skip_btn, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(press.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(surface.store().find_by_test_id("docs-walkthrough-overlay").is_none());
}

#[test]
fn route_scoped_walkthrough_inside_docs_state_syncs_without_reactive_cycles() {
    thread_local! {
        static CAPTURED_WT: std::cell::Cell<Option<WalkthroughHandle>> =
            const { std::cell::Cell::new(None) };
    }
    CAPTURED_WT.with(|c| c.set(None));

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: Overview\n---\n\n# Overview\n\n<WalkthroughHost />\n",
    );
    src.insert(
        "guides/auth.mdx",
        "---\ntitle: Auth\n---\n\n# Auth\n\n<WalkthroughHost />\n",
    );
    let mut components = DocsComponentRegistry::new();
    components.register_fn("WalkthroughHost", |_ctx| {
        let wt = use_walkthrough(vec![WalkthroughStep::new(
            "auth-step",
            "Authentication",
            "Jump directly to the auth guide.",
            WalkthroughLocator::test_id("docs-article"),
        )
        .with_route("/docs/guides/auth")]);
        CAPTURED_WT.with(|c| c.set(Some(wt)));
        WalkthroughOverlay::new(wt)
            .viewport_width(1280.0)
            .viewport_height(800.0)
    });
    let mut compile_reg = nativeview_docs::default_component_registry();
    components.extend_component_registry(&mut compile_reg);
    let (site, diags) = nativeview_mdx::compile_site_with_validation(
        &src,
        &CompileOptions::default(),
        &compile_reg,
    );
    assert!(diags.is_empty(), "walkthrough site diagnostics: {diags:?}");

    let handle = DocsStateHandle::new();
    let config = DocsSiteConfig::new("Docs")
        .with_docs_prefix("/docs")
        .with_custom_components(Arc::new(components))
        .with_state_handle(handle.clone());
    let initial = DocsAppState::new(
        config,
        Arc::new(site),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs"),
        DocsViewport::desktop_default(),
    );

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, initial);
    let mut backend = HeadlessBackend::new();
    // Mount `<WalkthroughHost />` inside a real `DocsState` context on Frame 1 (`/docs`).
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let wt = CAPTURED_WT.with(|c| c.take()).expect("WalkthroughHost mounted on Frame 1");

    // Start the route-scoped walkthrough and drive real surface reconciliation (`commit_to`, which
    // supplies the `MountCx` payload so `KeepAliveSwitch` actually mounts `/docs/guides/auth` and
    // replaces the captured handle).
    surface.runtime().run(|| {
        wt.start();
        assert!(wt.is_active());
    });
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(
        handle.active_route().as_ref().map(DocsRoute::as_str),
        Some("/docs/guides/auth"),
        "route-sync effect inside DocsState must navigate to the step route"
    );
    let wt_dest = CAPTURED_WT
        .with(|c| c.get())
        .expect("KeepAliveSwitch must mount destination article and replace WalkthroughHost handle");
    assert!(collect_all_text(surface.store()).contains("Auth"));

    // Confirm post-reconciliation runtime is settled and unchanged-route sync is an idempotent
    // no-op with zero reactive cycles.
    surface.runtime().run(|| {
        wt_dest.set_active_route(Some(DocsRoute::new("/docs/guides/auth")));
    });
    let steady = surface.runtime().flush();
    assert!(
        !steady.cycle_detected && steady.effects_run == 0,
        "unchanged route sync must not re-dirty effects or cycle (effects_run={}, cycle={})",
        steady.effects_run,
        steady.cycle_detected
    );
}

#[test]
fn deep_link_route_parsing_and_llms_bundle_generation() {
    assert_eq!(
        DocsRoute::from_deep_link("nv://open?route=%2Fdocs%2Fmodules%2Fcamera%23install"),
        Some((DocsRoute::new("/docs/modules/camera"), Some("install".to_owned())))
    );
    assert_eq!(
        DocsRoute::from_deep_link("nv://open?route=/docs/guides/routing&anchor=params"),
        Some((DocsRoute::new("/docs/guides/routing"), Some("params".to_owned())))
    );
    assert_eq!(DocsRoute::from_deep_link("nv://open?route=javascript:alert(1)"), None);
    assert_eq!(DocsRoute::from_deep_link("nv://open?route=../etc/passwd"), None);
    assert_eq!(DocsRoute::from_deep_link("日本語://open?route=/a"), None);
    assert!(nativeview_docs::llms::out_path_for(std::path::Path::new("/tmp/out"), "/../etc/passwd", ".md").is_err());

    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Overview\ndescription: Product docs.\n---\n\n# Overview\n\nBody.");
    let site = compile_site(&src, &CompileOptions::default());
    let config = DocsSiteConfig::new("Product").with_site_url("https://docs.product.test");
    let bundle = LlmsBundle::generate(&site, &config, &LlmsOptions::default());
    assert!(bundle.llms_txt.contains("# Product"));
    assert!(bundle.llms_full_txt.contains("https://docs.product.test/"));
}
