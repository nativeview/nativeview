//! SPA route-level `<meta>` and canonical `<link>` synchronization tests across
//! `RouterProvider`, `Tabs`, modals, guards, and invalid-tag sanitization.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_router::{
    define_routes, guard_fn, use_tab_navigator, EntryState, GuardDecision, HistoryBackend,
    MemoryHistoryBackend, NavDriver, NavigationError, QueryParams, Routable, RouteMeta,
    RouterState, Step, TabRouterState, TabSpec, Tabs, WebHistoryAdapter, WebHistoryNavDriver,
    ROUTE_META_ATTR,
};
use nativeview_view::{ReactiveSurface, Text};

#[derive(Debug, Clone, PartialEq, Eq)]
enum MetaRoute {
    Home,
    HomeMirror,
    Article { slug: String },
    Empty,
    ComposeModal,
    EmptyModal,
    InvalidOnlyModal,
    Forbidden,
    UnsafeCanonical,
}

impl Routable for MetaRoute {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        match path {
            "/" => Some(Self::Home),
            "/mirror" => Some(Self::HomeMirror),
            "/empty" => Some(Self::Empty),
            "/compose" => Some(Self::ComposeModal),
            "/blank-modal" => Some(Self::EmptyModal),
            "/invalid-modal" => Some(Self::InvalidOnlyModal),
            "/forbidden" => Some(Self::Forbidden),
            "/unsafe" => Some(Self::UnsafeCanonical),
            other => other
                .strip_prefix("/articles/")
                .map(|slug| Self::Article { slug: slug.to_owned() }),
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".to_owned(),
            Self::HomeMirror => "/mirror".to_owned(),
            Self::Article { slug } => format!("/articles/{slug}"),
            Self::Empty => "/empty".to_owned(),
            Self::ComposeModal => "/compose".to_owned(),
            Self::EmptyModal => "/blank-modal".to_owned(),
            Self::InvalidOnlyModal => "/invalid-modal".to_owned(),
            Self::Forbidden => "/forbidden".to_owned(),
            Self::UnsafeCanonical => "/unsafe".to_owned(),
        }
    }

    fn document_meta(&self) -> Cow<'static, [RouteMeta]> {
        match self {
            Self::Home | Self::HomeMirror => Cow::Borrowed(&[
                RouteMeta::Name {
                    name: Cow::Borrowed("description"),
                    content: Cow::Borrowed("Home page"),
                },
                RouteMeta::Canonical {
                    href: Cow::Borrowed("https://example.com/"),
                },
            ]),
            Self::Article { slug } => Cow::Owned(vec![
                RouteMeta::description(format!("Reading {slug}")),
                RouteMeta::open_graph("title", format!("Article {slug}")),
                RouteMeta::twitter("card", "summary_large_image"),
                RouteMeta::canonical(format!("https://example.com/articles/{slug}")),
            ]),
            Self::Empty | Self::EmptyModal => Cow::Borrowed(&[]),
            Self::ComposeModal => Cow::Owned(vec![RouteMeta::robots("noindex,nofollow")]),
            Self::InvalidOnlyModal => Cow::Owned(vec![
                RouteMeta::canonical("//evil.example.com/phish"),
                RouteMeta::canonical("https://"),
                RouteMeta::canonical("https://user:pass@example.com/"),
                RouteMeta::canonical("\r\nhttps://example.com/ok"),
                RouteMeta::name("   ", "blank"),
            ]),
            Self::Forbidden => Cow::Owned(vec![RouteMeta::description("Secret metadata")]),
            Self::UnsafeCanonical => Cow::Owned(vec![
                RouteMeta::description("Valid desc"),
                RouteMeta::canonical("javascript:alert(1)"),
                RouteMeta::canonical("//evil.example.com/proto-rel"),
                RouteMeta::canonical("https://"),
                RouteMeta::canonical("https://user:pass@example.com/cred"),
                RouteMeta::canonical("\r\nhttps://example.com/ctrl"),
                RouteMeta::canonical("https://example.com/\u{00A0}nbsp"),
                RouteMeta::name("   ", "ignored"),
                RouteMeta::name("bad\nname", "ctrl"),
                RouteMeta::canonical("/safe/relative"),
            ]),
        }
    }
}

#[test]
fn spa_route_meta_syncs_deduplicates_sanitizes_and_falls_back_from_invalid_modal() {
    assert_eq!(ROUTE_META_ATTR, "data-nv-route-meta");

    let mut router = RouterState::new(MetaRoute::Home);
    router.add_guard(guard_fn(|ctx| {
        if *ctx.to == MetaRoute::Forbidden {
            GuardDecision::Forbidden
        } else {
            GuardDecision::Allow
        }
    }));
    let mut adapter = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/"));
    adapter.apply_initial_route(&mut router);

    assert_eq!(adapter.backend().current_meta().len(), 2);
    assert_eq!(adapter.backend().meta_history().len(), 1);

    let mut driver = WebHistoryNavDriver::new(router, adapter);

    // Identical meta slice on HomeMirror must deduplicate with zero backend sync_meta calls.
    driver.step(Step::Push(MetaRoute::HomeMirror)).unwrap();
    assert_eq!(driver.adapter().backend().meta_history().len(), 1);

    // Guard-denied Forbidden route must not overwrite active metadata.
    assert_eq!(
        driver.step(Step::Push(MetaRoute::Forbidden)),
        Err(NavigationError::Forbidden)
    );
    assert_eq!(driver.adapter().backend().meta_history().len(), 1);

    // Dynamic article meta (description + og:title + twitter:card + canonical).
    driver
        .step(Step::Push(MetaRoute::Article { slug: "rust-ffi".into() }))
        .unwrap();
    assert_eq!(
        driver.adapter().backend().current_meta(),
        &[
            RouteMeta::description("Reading rust-ffi"),
            RouteMeta::open_graph("title", "Article rust-ffi"),
            RouteMeta::twitter("card", "summary_large_image"),
            RouteMeta::canonical("https://example.com/articles/rust-ffi"),
        ]
    );
    assert_eq!(driver.adapter().backend().meta_history().len(), 2);

    // Modal whose tags are ALL invalid must fall through to the underlying route's valid meta!
    driver.step(Step::OpenModal(MetaRoute::InvalidOnlyModal)).unwrap();
    assert_eq!(
        driver.adapter().backend().current_meta().len(),
        4,
        "modal with only invalid tags must fall back to underlying route meta"
    );
    assert_eq!(driver.adapter().backend().meta_history().len(), 2);
    driver.step(Step::DismissModal).unwrap();

    // Open modal with valid meta -> overrides active head meta.
    driver.step(Step::OpenModal(MetaRoute::ComposeModal)).unwrap();
    assert_eq!(
        driver.adapter().backend().current_meta(),
        &[RouteMeta::robots("noindex,nofollow")]
    );

    // Open empty modal on top -> topmost non-empty valid modal still wins (no churn).
    driver.step(Step::OpenModal(MetaRoute::EmptyModal)).unwrap();
    assert_eq!(
        driver.adapter().backend().current_meta(),
        &[RouteMeta::robots("noindex,nofollow")]
    );
    assert_eq!(driver.adapter().backend().meta_history().len(), 3);

    // Dismiss both modals -> restores article meta.
    driver.step(Step::DismissModal).unwrap();
    driver.step(Step::DismissModal).unwrap();
    assert_eq!(driver.adapter().backend().current_meta().len(), 4);

    // Navigating to an empty-meta route clears stale router-managed tags.
    driver.step(Step::Push(MetaRoute::Empty)).unwrap();
    assert!(driver.adapter().backend().current_meta().is_empty());

    // Unsafe canonicals (javascript:, //evil, https://, credentials, \r\n, \u{00A0}) and
    // invalid names are stripped before reaching the backend and cached filtered.
    driver.step(Step::Push(MetaRoute::UnsafeCanonical)).unwrap();
    assert_eq!(
        driver.adapter().backend().current_meta(),
        &[
            RouteMeta::description("Valid desc"),
            RouteMeta::canonical("/safe/relative"),
        ]
    );

    // Browser Back via popstate restores previous route's metadata.
    driver.adapter_mut().backend_mut().go_back();
    let plan = driver.plan_arrival().unwrap().unwrap();
    driver.commit(plan);
    assert!(driver.adapter().backend().current_meta().is_empty());

    // Zero-alloc default on routes that don't override document_meta().
    define_routes! {
        enum PlainRoute {
            #[route("/")]
            Root,
        }
    }
    let (meta, allocs) = nativeview_test_support::count_allocs(|| PlainRoute::Root.document_meta());
    assert!(meta.is_empty());
    assert_eq!(allocs, 0);
}

#[test]
fn tab_history_syncs_route_meta_across_tabs_and_modals() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tab {
        Home,
        Empty,
    }

    struct RecordingMetaHistory {
        inner: MemoryHistoryBackend,
        metas: Rc<RefCell<Vec<Vec<RouteMeta>>>>,
    }

    impl HistoryBackend for RecordingMetaHistory {
        fn current_href(&self) -> String { self.inner.current_href() }
        fn current_state(&self) -> Option<EntryState> { self.inner.current_state() }
        fn push(&mut self, url: &str, state: &EntryState) -> bool { self.inner.push(url, state) }
        fn replace(&mut self, url: &str, state: &EntryState) { self.inner.replace(url, state) }
        fn go(&mut self, delta: isize) { HistoryBackend::go(&mut self.inner, delta) }
        fn first_entry_id(&self) -> u64 { self.inner.first_entry_id() }
        fn scroll_to_anchor(&mut self, id: &str) -> bool { self.inner.scroll_to_anchor(id) }
        fn scroll_to_top(&mut self) { self.inner.scroll_to_top() }
        fn origin(&self) -> Option<String> { self.inner.origin() }
        fn sync_meta(&mut self, meta: &[RouteMeta]) {
            HistoryBackend::sync_meta(&mut self.inner, meta);
            self.metas.borrow_mut().push(self.inner.current_meta().to_vec());
        }
    }

    let tabs_state = TabRouterState::with_specs(
        vec![
            TabSpec::new(Tab::Home, "home", MetaRoute::Home),
            TabSpec::new(Tab::Empty, "empty", MetaRoute::Empty),
        ],
        Tab::Home,
    )
    .unwrap();
    let recorded = Rc::new(RefCell::new(Vec::new()));
    let adapter = WebHistoryAdapter::new(
        "/",
        RecordingMetaHistory {
            inner: MemoryHistoryBackend::new("/"),
            metas: Rc::clone(&recorded),
        },
    );
    let nav_slot = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&nav_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let capture = Rc::clone(&capture);
        Tabs::with_state(tabs_state, move |route| {
            if capture.borrow().is_none() {
                *capture.borrow_mut() = Some(use_tab_navigator::<Tab, MetaRoute>());
            }
            Text(route.to_path())
        })
        .with_history(adapter, |r| match r {
            MetaRoute::Empty => Tab::Empty,
            _ => Tab::Home,
        })
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).unwrap();

    let tab_nav = nav_slot.borrow().expect("tab nav");
    assert_eq!(recorded.borrow().len(), 1);
    assert_eq!(recorded.borrow()[0].len(), 2);

    surface.run_in_runtime(|| {
        tab_nav.select_tab(Tab::Empty).unwrap();
        assert_eq!(recorded.borrow().last().map(Vec::len), Some(0));

        tab_nav.open_modal(MetaRoute::ComposeModal).unwrap();
        assert_eq!(
            recorded.borrow().last().map(Vec::as_slice),
            Some(&[RouteMeta::robots("noindex,nofollow")][..])
        );

        tab_nav.dismiss_modal().unwrap();
        assert_eq!(recorded.borrow().last().map(Vec::len), Some(0));

        tab_nav.select_tab(Tab::Home).unwrap();
        assert_eq!(recorded.borrow().last().map(Vec::len), Some(2));
    });
}
